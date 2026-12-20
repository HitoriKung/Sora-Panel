use crate::{auth::Ctx, db::J, error::*, services::{brand, options, tls, web}, state::S};
use axum::{extract::{Multipart, Path, State}, http::{header, HeaderMap}, response::{IntoResponse, Response}, Json};
use rusqlite::params;
use serde_json::{json, Value};

const LOGO_MAX: usize = 512 * 1024;

/// Whose brand this account edits: resellers their own, administrators that of the server.
fn mine(app: &S, ctx: &Ctx) -> Result<i64, E> {
    ctx.staff()?;
    Ok(if ctx.is_admin() { brand::root(app) } else { ctx.id })
}

/// Shown on the sign in page, so it needs no session.
pub async fn public(State(app): State<S>, h: HeaderMap) -> R {
    let host = h.get(header::HOST).and_then(|v| v.to_str().ok()).map(web::host_only).unwrap_or_default();
    let mut b = brand::of_host(&app, &host);
    // What the sign-in page can offer to somebody who forgot the password.
    b["forgot"] = json!({"mail": crate::services::notify::ready(&app) && options::on(&app, "reset_mail"), "code": options::on(&app, "reset_code")});
    b["passkeys"] = options::on(&app, "passkeys_on").into();
    b["password_min"] = options::PASSWORD_MIN.get().into();
    b["setup"] = json!(app.db.int("SELECT COUNT(*) FROM users", [])? == 0);
    Ok(Json(b))
}
pub async fn logo(State(app): State<S>, Path(id): Path<i64>) -> Result<Response, E> {
    let b = brand::row(&app, id).ok_or_else(|| not_found("No logo"))?;
    let l = b.s("logo");
    let (ext, _) = l.split_once(':').ok_or_else(|| not_found("No logo"))?;
    let data = std::fs::read(brand::logo_file(&app, id, ext)).map_err(|_| not_found("No logo"))?;
    Ok(([(header::CONTENT_TYPE, format!("image/{ext}")), (header::CACHE_CONTROL, "public, max-age=604800".into())], data).into_response())
}

pub async fn get(State(app): State<S>, ctx: Ctx) -> R { Ok(Json(describe(&app, mine(&app, &ctx)?))) }
pub fn describe(app: &S, id: i64) -> Value {
    let mut b = brand::row(app, id).unwrap_or_else(|| json!({"name": "", "color": "", "domain": "", "support": "", "ssl_type": "", "ssl_expires": ""}));
    for k in ["look_user", "look_reseller"] { b[k] = serde_json::from_str(&b.s(k)).unwrap_or_else(|_| json!({})); }
    b["job"] = app.job_json(&format!("brand-{id}"));
    b["logo"] = b["logo"].as_str().and_then(|l| l.split_once(':')).map(|(_, v)| json!(format!("/api/brand/logo/{id}?v={v}"))).unwrap_or(json!(""));
    b
}
pub async fn save(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    let id = mine(&app, &ctx)?;
    let (name, color, domain, support) = (b.s("name"), b.s("color").to_lowercase(), b.s("domain").to_lowercase(), b.s("support"));
    if name.chars().count() > 40 || name.chars().any(|c| c.is_control()) { return Err(bad("The name can have 40 characters")) }
    if !color.is_empty() && !(color.len() == 7 && color.starts_with('#') && color[1..].bytes().all(|c| c.is_ascii_hexdigit())) { return Err(bad("Choose a colour such as #6a3bd1")) }
    if !support.is_empty() && !crate::services::mail::valid_address(&support) { return Err(bad("Enter a full email address for support")) }
    let old = brand::row(&app, id).map(|b| b.s("domain")).unwrap_or_default();
    if !domain.is_empty() && domain != old {
        if app.brands.read().unwrap().contains_key(&domain) { return Err(bad("This address is already used")) }
        // The server's own name is the natural address for the administrator's panel.
        if !(ctx.is_admin() && domain == app.db.setting("hostname")) { super::domains::valid_domain(&app, &domain)? }
        if app.db.int("SELECT COUNT(*) FROM domains WHERE name=?", [&domain])? > 0 { return Err(bad("A website already uses this address. Choose one such as panel.example.com.")) }
        // Nobody may take an address above or below the domain of a stranger.
        let clash = app.db.int(&format!("SELECT COUNT(*) FROM domains WHERE NOT({}) AND (?1 LIKE '%.'||name OR name LIKE '%.'||?1)", ctx.scope("user_id")), [&domain])?;
        if clash > 0 && !ctx.is_admin() { return Err(bad("This address overlaps with a domain of another account")) }
    }
    app.db.exec("INSERT INTO brands(user_id,name,color,domain,support) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(user_id) DO UPDATE SET name=?2,color=?3,domain=?4,support=?5", params![id, name, color, domain, support])?;
    if domain != old {
        tls::remove_named(&app, &format!("brand-{id}"));
        app.db.exec("UPDATE brands SET ssl_type='',ssl_expires='' WHERE user_id=?", [id])?;
        tls::reload(&app);
    }
    brand::reload(&app);
    ctx.log(&app, "brand.update", &domain);
    ok()
}
/// The look that accounts begin with. With `apply` it also replaces what they have chosen themselves.
pub async fn look(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    let id = mine(&app, &ctx)?;
    let resellers = b.s("role") == "reseller";
    if resellers { ctx.admin()? }
    let look = super::session::clean_prefs(&b["look"]).to_string();
    let col = if resellers { "look_reseller" } else { "look_user" };
    app.db.exec(&format!("INSERT INTO brands(user_id,{col}) VALUES(?1,?2) ON CONFLICT(user_id) DO UPDATE SET {col}=?2"), params![id, look])?;
    if b.b("apply") {
        let who = if resellers { "role='reseller'".to_string() } else if !ctx.is_admin() { format!("role='user' AND parent_id={}", ctx.id) } else {
            // Resellers with a look of their own decide for their customers.
            "role='user' AND NOT EXISTS(SELECT 1 FROM brands b JOIN users r ON r.id=b.user_id WHERE r.id=users.parent_id AND r.role='reseller' AND b.look_user<>'{}')".into()
        };
        app.db.exec(&format!("UPDATE users SET prefs='{{}}' WHERE {who}"), [])?;
    }
    ctx.log(&app, "brand.look", "");
    ok()
}
pub async fn set_logo(State(app): State<S>, ctx: Ctx, mut m: Multipart) -> R {
    let id = mine(&app, &ctx)?;
    let f = m.next_field().await.ok().flatten().ok_or_else(|| bad("Choose a picture"))?;
    let data = f.bytes().await.map_err(|_| bad("The picture can have 512 KB"))?;
    if data.len() > LOGO_MAX { return Err(bad("The picture can have 512 KB")) }
    // Judged by content. SVG is left out because it can carry scripts.
    let ext = match &data[..] {
        d if d.starts_with(b"\x89PNG\r\n\x1a\n") => "png",
        d if d.starts_with(b"\xff\xd8\xff") => "jpeg",
        d if d.len() > 12 && d.starts_with(b"RIFF") && &d[8..12] == b"WEBP" => "webp",
        _ => return Err(bad("Use a PNG, JPEG or WebP picture")),
    };
    clear_logo(&app, id);
    let file = brand::logo_file(&app, id, ext);
    std::fs::create_dir_all(file.parent().unwrap())?;
    std::fs::write(&file, &data)?;
    let tag = format!("{ext}:{}", &crate::secret::sha256(&data)[..10]);
    app.db.exec("INSERT INTO brands(user_id,logo) VALUES(?1,?2) ON CONFLICT(user_id) DO UPDATE SET logo=?2", params![id, tag])?;
    ctx.log(&app, "brand.logo", "");
    ok()
}
fn clear_logo(app: &S, id: i64) {
    for e in ["png", "jpeg", "webp"] { let _ = std::fs::remove_file(brand::logo_file(app, id, e)); }
}
pub async fn delete_logo(State(app): State<S>, ctx: Ctx) -> R {
    let id = mine(&app, &ctx)?;
    clear_logo(&app, id);
    app.db.exec("UPDATE brands SET logo='' WHERE user_id=?", [id])?;
    ok()
}
/// Ask Let's Encrypt for a certificate for the panel address.
pub async fn ssl(State(app): State<S>, ctx: Ctx) -> R {
    let id = mine(&app, &ctx)?;
    let d = brand::row(&app, id).map(|b| b.s("domain")).filter(|d| !d.is_empty()).ok_or_else(|| bad("Save an address first"))?;
    if !request(&app, id, d.clone()) { return Err(bad("A certificate request is already running")) }
    ctx.log(&app, "ssl.letsencrypt", &d);
    ok()
}
fn request(app: &S, id: i64, d: String) -> bool {
    let job = format!("brand-{id}");
    if app.job_running(&job) { return false }
    app.job(&job, "running", 0, "Requesting a certificate");
    let a = app.clone();
    tokio::spawn(async move {
        match tls::brand_certificate(&a, id, &d).await {
            Ok(_) => a.job(&job, "done", 100, "Certificate installed"),
            Err(e) => a.job(&job, "failed", 0, format!("{e:#}")),
        }
    });
    true
}
/// The server's name opens the panel, unless the administrator chose another address for it.
/// A name that others on the internet can reach gets its certificate at once.
pub fn follow_hostname(app: &S, old: &str) -> Result<(), E> {
    let (id, new) = (brand::root(app), app.db.setting("hostname").to_lowercase());
    let row = brand::row(app, id);
    let cur = row.as_ref().map(|b| b.s("domain")).unwrap_or_default();
    if id == 0 || !(cur.is_empty() || cur == new || cur == old.to_lowercase()) { return Ok(()) }
    if cur != new {
        let taken = app.brands.read().unwrap().contains_key(&new) || app.db.int("SELECT COUNT(*) FROM domains WHERE name=?", [&new])? > 0;
        if taken { return Ok(()) }
        app.db.exec("INSERT INTO brands(user_id,domain) VALUES(?1,?2) ON CONFLICT(user_id) DO UPDATE SET domain=?2,ssl_type='',ssl_expires=''", params![id, new])?;
        tls::remove_named(app, &format!("brand-{id}"));
        tls::reload(app);
        brand::reload(app);
    }
    let outside = app.cfg.bind.parse::<std::net::IpAddr>().is_ok_and(|i| !i.is_loopback()) && app.cfg.http_port == 80 && public_name(&new);
    if outside && (cur != new || row.map(|b| b.s("ssl_type")).unwrap_or_default().is_empty()) { request(app, id, new); }
    Ok(())
}
fn public_name(n: &str) -> bool {
    n.contains('.') && !["localhost", "test", "local", "lan", "internal", "invalid", "example", "home"].contains(&n.rsplit('.').next().unwrap_or(""))
        && !n.ends_with(".home.arpa") && n.parse::<std::net::IpAddr>().is_err()
}
#[cfg(test)]
#[test]
fn public_names() {
    for n in ["panel.example.com", "sora.example.site"] { assert!(public_name(n)) }
    for n in ["", "server", "srv.test", "a.localhost", "nas.local", "10.0.0.1"] { assert!(!public_name(n), "{n}") }
}
/// Remove everything of a deleted account.
pub fn forget(app: &S, id: i64) {
    clear_logo(app, id);
    tls::remove_named(app, &format!("brand-{id}"));
}
