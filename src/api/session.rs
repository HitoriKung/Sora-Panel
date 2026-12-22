use crate::{auth::{self, Ctx}, db::J, error::*, secret, services::{guard, options}, state::S};
use axum::{extract::{ConnectInfo, Path, State}, http::{header, HeaderMap}, response::{IntoResponse, Response}, Extension, Json};
use rusqlite::params;
use serde_json::{json, Value};
use std::net::SocketAddr;

pub fn set_cookie(app: &S, https: bool, v: &str, age: i64) -> [(header::HeaderName, String); 1] {
    let secure = if https || app.cfg.panel_tls { "; Secure" } else { "" };
    [(header::SET_COOKIE, format!("{}={v}; Path=/; HttpOnly; SameSite=Strict; Max-Age={age}{secure}", if secure.is_empty() { auth::COOKIE } else { auth::SAFE_COOKIE }))]
}

/// `help` is the invitation and the website somebody works on for another account.
pub fn open_session(app: &S, uid: i64, real: Option<i64>, help: Option<(i64, i64)>, ip: &str, agent: &str) -> Result<String, E> {
    let t = secret::random(48);
    let now = chrono::Utc::now().timestamp();
    app.db.exec("DELETE FROM sessions WHERE seen_at<?", [now - 86400])?;
    app.db.exec("INSERT INTO sessions(token,user_id,real_user_id,ip,agent,created_at,seen_at,help_id,help_site) VALUES(?,?,?,?,?,?,?,?,?)", params![secret::sha256(&t), uid, real, ip, agent, now, now, help.map(|h| h.0), help.map(|h| h.1)])?;
    Ok(t)
}

pub async fn login(State(app): State<S>, ConnectInfo(peer): ConnectInfo<SocketAddr>, https: Option<Extension<auth::Https>>, h: HeaderMap, Json(b): Json<Value>) -> Result<Response, E> {
    if !h.contains_key("x-sora") {
        return Err(forbidden("Missing X-Sora header"));
    }
    let ip = peer.ip().to_canonical().to_string();
    let name = b.s("username").to_lowercase();
    let pass = b["password"].as_str().unwrap_or("").to_string();
    let net = guard::net_of(&ip);
    let (k1, k2, all) = (format!("panel:{net}:{name}"), format!("panel:{net}"), format!("panel-name:{name}"));
    // Guesses for one account from many addresses. Its owner still gets in from where they signed in before.
    let many = app.failures_of(&all) >= 40 && !used_before(&app, &name, &ip);
    if many || app.throttled(&k1) || app.throttled(&k2) {
        return Err(E::Http(axum::http::StatusCode::TOO_MANY_REQUESTS, "Too many failed attempts. Try again in 15 minutes.".into()));
    }
    let u = app.db.row("SELECT * FROM users WHERE username=?", [&name])?;
    let hash = u.as_ref().map(|u| u.s("password")).unwrap_or_else(secret::dummy_hash);
    let good = secret::verify_async(pass, hash).await;
    let fail = |m: &str| {
        app.failed(&k1);
        app.failed(&k2);
        app.failed(&all);
        guard::wrong(&app, &ip);
        app.audit(&name.chars().take(40).collect::<String>(), "login.failed", "", &ip);
        E::Http(axum::http::StatusCode::UNAUTHORIZED, m.into())
    };
    let agent = h.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("").chars().take(200).collect::<String>();
    let note = |uid: i64, ok: bool, why: &str| attempt(&app, uid, &ip, &agent, ok, why);
    if let Some(u) = u.as_ref().filter(|_| !good) { note(u.i("id"), false, "password") }
    let Some(u) = u.filter(|_| good) else { return Err(fail("Wrong username or password")) };
    let uid = u.i("id");
    if !app.account_active(uid) {
        return Err(forbidden("This account is suspended"));
    }
    super::safety::gate(&app, &u, &ip, &agent, "")?;
    let mut how = "";
    if u.b("totp_enabled") {
        let code = b.s("code");
        if code.is_empty() {
            return Ok(Json(json!({"need_code": true})).into_response());
        }
        match secret::totp_check(&app.vault.unseal(&u.s("totp_secret")), &code, u.i("totp_last")) {
            Some(step) => app.db.exec("UPDATE users SET totp_last=? WHERE id=?", [step, uid])?,
            None => match super::safety::use_code(&app, &u, &code)? {
                Some(left) => {
                    how = "recovery";
                    super::safety::tell(&app, uid, None, true, ["A recovery code was used", "มีการใช้รหัสกู้คืน"], [
                        format!("Your account was opened with a recovery code from the IP address {ip}. {left} codes are left. If this was not you, change your password at once."),
                        format!("บัญชีของคุณถูกเปิดด้วยรหัสกู้คืนจากที่อยู่ IP {ip} เหลือรหัสอีก {left} ชุด ถ้าไม่ใช่คุณ ให้เปลี่ยนรหัสผ่านทันที")]);
                    1
                }
                None => { note(uid, false, "code"); return Err(fail("That code is not valid")) }
            },
        };
    }
    app.cleared(&k1);
    app.cleared(&k2);
    welcome(&app, &u, &ip, &agent, https.is_some(), how)
}
/// Write an attempt to sign in into the history of the account.
pub fn attempt(app: &S, uid: i64, ip: &str, agent: &str, ok: bool, why: &str) {
    let _ = app.db.exec("INSERT INTO logins(user_id,ip,agent,ok,why,at) VALUES(?,?,?,?,?,?)", params![uid, ip, agent, ok, why, chrono::Utc::now().timestamp()]);
    if !ok { super::safety::failed(app, uid, ip, why) }
}
/// Everything that follows once somebody has shown who they are. `how` is empty for a password.
pub fn welcome(app: &S, u: &Value, ip: &str, agent: &str, https: bool, how: &str) -> Result<Response, E> {
    app.audit(&u.s("username"), "login", how, ip);
    new_device(app, u, ip, agent);
    attempt(app, u.i("id"), ip, agent, true, how);
    if super::safety::of(u).b("one") { app.db.exec("DELETE FROM sessions WHERE user_id=?1 OR real_user_id=?1", [u.i("id")])?; }
    signed_in(app, u.i("id"), ip, agent, https)
}
/// Has this account signed in from this network within half a year?
pub fn used_before(app: &S, name: &str, ip: &str) -> bool {
    app.db.rows("SELECT DISTINCT l.ip FROM logins l JOIN users u ON u.id=l.user_id WHERE u.username=? AND l.ok=1", [name]).unwrap_or_default().iter().any(|r| guard::net_of(&r.s("ip")) == guard::net_of(ip))
}
/// Start a browser session.
pub fn signed_in(app: &S, uid: i64, ip: &str, agent: &str, https: bool) -> Result<Response, E> {
    let t = open_session(app, uid, None, None, ip, agent)?;
    Ok((set_cookie(app, https, &t, 30 * 86400), Json(json!({"ok": true}))).into_response())
}

pub async fn logout(State(app): State<S>, ctx: Ctx) -> Result<Response, E> {
    app.db.exec("DELETE FROM sessions WHERE token=?", [&ctx.session])?;
    Ok((set_cookie(&app, ctx.https, "", 0), Json(json!({"ok": true}))).into_response())
}

pub async fn me(State(app): State<S>, ctx: Ctx) -> R {
    let mut u = app.db.row(
        "SELECT u.id,u.username,u.name,u.email,u.role,u.totp_enabled,u.must_change,u.helper,u.reports,u.created_at,u.prefs,p.name AS plan FROM users u LEFT JOIN plans p ON p.id=u.plan_id WHERE u.id=?",
        [ctx.id],
    )?;
    // "role" is how this request sees the panel, "seat" what the account really is.
    if let Some(u) = u.as_mut() { u["seat"] = u["role"].clone(); u["role"] = ctx.role.clone().into(); }
    // Somebody who was invited sees the panel in the language and look of their own account.
    let mut help = Value::Null;
    if let (Some(h), Some((rid, _)), Some(u)) = (&ctx.help, &ctx.real, u.as_mut()) {
        let own = app.db.row("SELECT prefs FROM users WHERE id=?", [rid])?.unwrap_or_default();
        for (k, v) in [("name", ""), ("email", ""), ("seat", "user"), ("plan", "")] { u[k] = v.into(); }
        u["prefs"] = own["prefs"].clone();
        u["totp_enabled"] = false.into();
        u["must_change"] = false.into();
        help = json!({"site": h.site, "name": h.name, "rights": h.rights, "folder": h.folder});
    }
    let set = |k: &str| app.db.setting(k);
    let c = &app.cfg;
    let mut r = json!({
        "prefs": u.as_ref().and_then(|u| serde_json::from_str::<Value>(&u.s("prefs")).ok()).unwrap_or_default(),
        "look": crate::services::brand::look(&app, ctx.id), "brand": crate::services::brand::of_user(&app, ctx.id), "tickets": super::tickets::unread(&app, &ctx), "api": auth::api_allowed(&app, ctx.id), "ai": auth::ai_allowed(&app, ctx.id), "cloud": crate::services::drive::connected(&app),
        "user": u, "usage": auth::usage_summary(&app, ctx.id)?, "acting_for": ctx.real.as_ref().map(|r| &r.1), "apps_allowed": auth::apps_allowed(&app, ctx.id),
        "php": crate::services::php::versions(&app),
        "server": {"linux": cfg!(unix), "memory": memory(), "ip": set("server_ip"), "ns1": set("ns1"), "ns2": set("ns2"), "http_port": app.cfg.http_port, "https_port": app.cfg.https_port, "ftp_port": app.cfg.ftp_port, "ftp_passive": format!("{}-{}", app.cfg.ftp_passive_from, app.cfg.ftp_passive_to),
            "smtp_port": c.smtp_port, "pop3_port": c.pop3_port, "submission_port": c.submission_port, "smtps_port": c.smtps_port, "pop3s_port": c.pop3s_port, "imap_port": c.imap_port, "imaps_port": c.imaps_port, "hostname": set("hostname"),
            "mysql": crate::services::mysql::address(&app), "mysql_on": crate::services::mysql::running(&app), "smarthost": !set("smarthost").is_empty(), "mail_way": crate::services::outbox::method(&app), "webmail": crate::services::roundcube::installed(&app) && crate::services::running(&app, "webmail"), "webmail_port": c.webmail_port, "panel_tls": c.panel_tls}
    });
    r["help"] = help;
    r["passkeys"] = app.db.int("SELECT COUNT(*) FROM passkeys WHERE user_id=?", [ctx.id])?.into();
    r["shared"] = app.db.int("SELECT COUNT(*) FROM helpers WHERE user_id=?", [ctx.id])?.into();
    r["reports"] = options::on(&app, "monthly_reports").into();
    for (k, v) in [("helpers", "helpers_on"), ("tickets_on", "tickets_on"), ("keys_on", "passkeys_on")] { r[k] = options::on(&app, v).into(); }
    r["password_min"] = options::PASSWORD_MIN.get().into();
    r["need_code"] = (ctx.real.is_none() && !r["user"].b("totp_enabled") && options::needs_code(&app, &r["user"].s("seat"))).into();
    // The page then says which of its requests nobody asked for.
    r["idle"] = (super::safety::load(&app, ctx.real.as_ref().map_or(ctx.id, |r| r.0)).i("idle") > 0).into();
    r["mail"] = crate::services::notify::ready(&app).into();
    Ok(Json(r))
}

pub async fn profile(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    ctx.in_person()?;
    auth::valid_person(&b.s("name"), &b.s("email"))?;
    let old = ctx.user(&app, ctx.id)?.s("email");
    // A forgotten password goes to this address, so it changes only with the password.
    if !old.eq_ignore_ascii_case(&b.s("email")) {
        confirm(&app, &ctx, &b).await?;
        super::helpers::safe_address(&app, ctx.id, &b.s("email"))?;
        app.db.exec("DELETE FROM resets WHERE user_id=?", [ctx.id])?;
        ctx.log(&app, "email.change", "");
        let name = crate::services::brand::name_for(&app, ctx.id);
        crate::services::notify::send(&app, ctx.id, &old, &format!("Your email address in {name} was changed"), &format!("Hello {},\n\nThe email address of your account was just changed, so messages no longer arrive here.\n\nIf this was not you, sign in, change your password and set your address again, or ask your hosting provider for help.\n", ctx.username));
    }
    app.db.exec("UPDATE users SET name=?,email=? WHERE id=?", params![b.s("name"), b.s("email"), ctx.id])?;
    if b.has("reports") { app.db.exec("UPDATE users SET reports=? WHERE id=?", params![b.b("reports"), ctx.id])?; }
    ok()
}

/// Keep only what the appearance page knows.
pub fn clean_prefs(p: &Value) -> Value {
    let mut out = serde_json::Map::new();
    for (k, allowed) in [
        ("lang", &["en", "th"][..]), ("theme", &["auto", "light", "dark"][..]), ("layout", &["sidebar", "rail", "top", "cards", "business", "dev", "friendly", "explorer"][..]),
        ("accent", &["", "violet", "ocean", "emerald", "rose", "amber", "graphite"][..]), ("density", &["comfortable", "compact"][..]), ("sound", &["chime", "pop", "bell", "off"][..]),
    ] {
        if allowed.contains(&p[k].as_str().unwrap_or("?")) { out.insert(k.into(), p[k].clone()); }
    }
    Value::Object(out)
}
pub async fn prefs(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    // Someone who helps a customer must not change how the customer's panel looks.
    if ctx.real.is_none() {
        app.db.exec("UPDATE users SET prefs=? WHERE id=?", params![clean_prefs(&b).to_string(), ctx.id])?;
    }
    ok()
}

pub async fn confirm(app: &S, ctx: &Ctx, b: &Value) -> Result<Value, E> {
    ctx.in_person()?;
    let key = format!("confirm:{}", ctx.id);
    if app.throttled(&key) {
        return Err(forbidden("Too many failed attempts. Try again in 15 minutes."));
    }
    let u = ctx.user(app, ctx.id)?;
    if !secret::verify_async(b["current"].as_str().unwrap_or("").into(), u.s("password")).await {
        app.failed(&key);
        return Err(bad("The current password is wrong"));
    }
    app.cleared(&key);
    Ok(u)
}

pub async fn password(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    confirm(&app, &ctx, &b).await?;
    let new = b["password"].as_str().unwrap_or("");
    auth::valid_password(new)?;
    if b["current"] == b["password"] {
        return Err(bad("Choose a password you are not using now"));
    }
    app.db.exec("UPDATE users SET password=?,must_change=0,pass_at=unixepoch() WHERE id=?", params![secret::hash_password(new), ctx.id])?;
    app.db.exec("DELETE FROM resets WHERE user_id=?", [ctx.id])?;
    app.db.exec("DELETE FROM sessions WHERE (user_id=?1 OR real_user_id=?1) AND token<>?2", params![ctx.id, ctx.session])?;
    if ctx.is_admin() {
        let _ = std::fs::remove_file(app.cfg.data_dir.join("initial-admin-password.txt"));
    }
    ctx.log(&app, "password.change", "");
    ok()
}

pub async fn totp(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    ctx.in_person()?;
    match b.s("action").as_str() {
        "setup" => {
            // A code also opens a forgotten password, so nobody adds one on a screen that was left open.
            if confirm(&app, &ctx, &b).await?.b("totp_enabled") {
                return Err(bad("Two-step sign in is already on"));
            }
            let s = secret::totp_secret();
            app.db.exec("UPDATE users SET totp_secret=? WHERE id=?", params![app.vault.seal(&s), ctx.id])?;
            let name = percent_encoding::utf8_percent_encode(&crate::services::brand::name_for(&app, ctx.id), percent_encoding::NON_ALPHANUMERIC).to_string();
            let uri = format!("otpauth://totp/{name}:{}?secret={s}&issuer={name}", ctx.username);
            Ok(Json(json!({"secret": s, "qr": qr(&uri), "uri": uri})))
        }
        "enable" => {
            let key = format!("confirm:{}", ctx.id);
            if app.throttled(&key) { return Err(forbidden("Too many failed attempts. Try again in 15 minutes.")) }
            let u = ctx.user(&app, ctx.id)?;
            if u.s("totp_secret").is_empty() { return Err(bad("That code is not valid. Check the clock on your phone.")) }
            let step = secret::totp_check(&app.vault.unseal(&u.s("totp_secret")), &b.s("code"), 0).ok_or_else(|| { app.failed(&key); bad("That code is not valid. Check the clock on your phone.") })?;
            app.db.exec("UPDATE users SET totp_enabled=1,totp_last=? WHERE id=?", [step, ctx.id])?;
            ctx.log(&app, "2fa.enable", "");
            Ok(Json(json!({"ok": true, "codes": super::safety::new_codes(&app, ctx.id)?})))
        }
        "disable" => {
            confirm(&app, &ctx, &b).await?;
            app.db.exec("UPDATE users SET totp_enabled=0,totp_secret='',codes='[]' WHERE id=?", [ctx.id])?;
            ctx.log(&app, "2fa.disable", "");
            ok()
        }
        _ => Err(bad("Unknown action")),
    }
}

/// A QR code as the path of an SVG: [modules on a side, path].
fn qr(text: &str) -> Value {
    let Ok(c) = qrcode::QrCode::with_error_correction_level(text, qrcode::EcLevel::M) else { return Value::Null };
    let (w, dots) = (c.width(), c.to_colors());
    let mut path = String::new();
    for y in 0..w {
        let mut x = 0;
        while x < w {
            let from = x;
            while x < w && dots[y * w + x] == qrcode::Color::Dark { x += 1 }
            if x > from { path += &format!("M{from} {y}h{0}v1h-{0}z", x - from) } else { x += 1 }
        }
    }
    json!([w, path])
}

pub async fn sessions(State(app): State<S>, ctx: Ctx) -> R {
    Ok(Json(json!(app.db.rows("SELECT substr(token,1,16) AS id,ip,agent,created_at,seen_at,token=?1 AS current FROM sessions WHERE user_id=?2 AND real_user_id IS NULL ORDER BY seen_at DESC", params![ctx.session, ctx.id])?)))
}
/// Sign out one device.
pub async fn end_session(State(app): State<S>, ctx: Ctx, Path(id): Path<String>) -> R {
    ctx.in_person()?;
    if id.len() != 16 || !id.bytes().all(|b| b.is_ascii_hexdigit()) { return Err(bad("Unknown device")) }
    if ctx.session.starts_with(&id) { return Err(bad("Use Sign out to end this session")) }
    let n = app.db.exec("DELETE FROM sessions WHERE user_id=? AND real_user_id IS NULL AND substr(token,1,16)=?", params![ctx.id, id])?;
    if n == 0 { return Err(not_found("This device is no longer signed in")) }
    ctx.log(&app, "session.end", "");
    ok()
}
/// The last sign ins and failed attempts of this account.
pub async fn logins(State(app): State<S>, ctx: Ctx) -> R {
    Ok(Json(json!(app.db.rows("SELECT ip,agent,ok,why,at FROM logins WHERE user_id=? ORDER BY id DESC LIMIT 50", [ctx.id])?)))
}
/// A sign in from a browser and network this account has not used before gets an email.
pub fn new_device(app: &S, u: &Value, ip: &str, agent: &str) {
    let uid = u.i("id");
    let _ = app.db.exec("DELETE FROM logins WHERE user_id=? AND at<?", params![uid, chrono::Utc::now().timestamp() - 180 * 86400]);
    let before = app.db.int("SELECT COUNT(*) FROM logins WHERE user_id=? AND ok=1", [uid]).unwrap_or(0);
    let net = |ip: &str| ip.rsplitn(2, if ip.contains(':') { ':' } else { '.' }).nth(1).unwrap_or(ip).to_string();
    let known = app.db.rows("SELECT ip,agent FROM logins WHERE user_id=? AND ok=1", [uid]).unwrap_or_default().iter().any(|r| r.s("agent") == agent && net(&r.s("ip")) == net(ip));
    let set = super::safety::of(u);
    if before > 0 && !known && set.b("tell_device") {
        let name = crate::services::brand::name_for(app, uid);
        crate::services::notify::note(app, uid, "warn", &format!("New sign in to {name}"), &format!("{ip} · {agent}"), "profile");
        if !set.b("by_mail") { return }
        if let Ok(Some(e)) = app.db.row("SELECT email FROM users WHERE id=?", [uid]) { crate::services::notify::send(app, uid, &e.s("email"), &format!("New sign in to {name}"), &format!(
            "Hello {},

Your account was just signed in to from a device or network it has not used before.

IP address: {ip}
Browser: {agent}
Time: {} UTC

If this was you, there is nothing to do. If not, change your password at once and sign out the other devices on your profile page.
",
            u.s("username"), chrono::Utc::now().format("%Y-%m-%d %H:%M"))); }
    }
}
pub async fn end_sessions(State(app): State<S>, ctx: Ctx) -> R {
    ctx.in_person()?;
    app.db.exec("DELETE FROM sessions WHERE (user_id=?1 OR real_user_id=?1) AND token<>?2", params![ctx.id, ctx.session])?;
    ctx.log(&app, "sessions.end", "");
    ok()
}

pub async fn tokens(State(app): State<S>, ctx: Ctx) -> R {
    Ok(Json(json!(app.db.rows("SELECT id,name,readonly,expires_at,created_at,used_at FROM api_tokens WHERE user_id=? ORDER BY id DESC", [ctx.id])?)))
}
pub async fn create_token(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    ctx.in_person()?;
    if b.s("name").is_empty() {
        return Err(bad("Give the token a name"));
    }
    if !auth::api_allowed(&app, ctx.id) {
        return Err(forbidden("API access is turned off for this account"));
    }
    if app.db.int("SELECT COUNT(*) FROM api_tokens WHERE user_id=?", [ctx.id])? >= 50 {
        return Err(bad("An account can have 50 API tokens"));
    }
    let until = (b.i("days") > 0).then(|| chrono::Utc::now().timestamp() + b.i("days").min(3650) * 86400);
    let t = format!("sora_{}", secret::random(40));
    app.db.exec("INSERT INTO api_tokens(user_id,name,token,readonly,expires_at) VALUES(?,?,?,?,?)", params![ctx.id, b.s("name"), secret::sha256(&t), b.b("readonly"), until])?;
    ctx.log(&app, "token.create", b.s("name"));
    super::safety::tell(&app, ctx.id, Some("tell_token"), true, ["A new API token was made", "มีการสร้าง API token ใหม่"], [
        format!("The API token \"{}\" was made from the IP address {}. Programs can use it to work with your account. If this was not you, remove it and change your password.", b.s("name"), ctx.ip),
        format!("มีการสร้าง API token ชื่อ \"{}\" จากที่อยู่ IP {} โปรแกรมที่มี token นี้จะใช้งานบัญชีของคุณได้ ถ้าไม่ใช่คุณ ให้ลบออกแล้วเปลี่ยนรหัสผ่าน", b.s("name"), ctx.ip)]);
    Ok(Json(json!({"token": t})))
}
pub async fn delete_token(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    ctx.in_person()?;
    app.db.exec("DELETE FROM api_tokens WHERE id=? AND user_id=?", [id, ctx.id])?;
    ctx.log(&app, "token.delete", "");
    ok()
}

/// Staff open a customer's panel. The session remembers who is really there.
pub async fn login_as(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> Result<Response, E> {
    ctx.staff()?;
    if ctx.session.is_empty() {
        return Err(forbidden("API tokens cannot switch accounts"));
    }
    if ctx.real.is_some() {
        return Err(bad("Return to your own account first"));
    }
    let u = ctx.user(&app, id)?;
    if id == ctx.id || u["role"] == "admin" {
        return Err(bad("You cannot switch to this account"));
    }
    let t = open_session(&app, id, Some(ctx.id), None, &ctx.ip, "")?;
    app.db.exec("DELETE FROM sessions WHERE token=?", [&ctx.session])?;
    ctx.log(&app, "login.as", u.s("username"));
    super::safety::tell(&app, id, Some("tell_staff"), true, ["Your provider opened your account", "ผู้ให้บริการเปิดบัญชีของคุณ"], [
        "Somebody who looks after this server opened the panel as your account, for example to help you. What they change is listed under Activity on your profile page.".into(),
        "ผู้ดูแลเซิร์ฟเวอร์เปิดแผงควบคุมในฐานะบัญชีของคุณ เช่นเพื่อช่วยแก้ปัญหา สิ่งที่แก้ไขจะแสดงในแท็บกิจกรรมของหน้าโปรไฟล์".into()]);
    Ok((set_cookie(&app, ctx.https, &t, 30 * 86400), Json(json!({"ok": true}))).into_response())
}
pub async fn login_back(State(app): State<S>, ctx: Ctx) -> Result<Response, E> {
    let Some((rid, _)) = ctx.real else { return Err(bad("You are already in your own account")) };
    app.db.exec("DELETE FROM sessions WHERE token=?", [&ctx.session])?;
    let t = open_session(&app, rid, None, None, &ctx.ip, "")?;
    Ok((set_cookie(&app, ctx.https, &t, 30 * 86400), Json(json!({"ok": true}))).into_response())
}
/// The memory of this server in bytes.
fn memory() -> u64 {
    static ALL: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *ALL.get_or_init(|| { let mut s = sysinfo::System::new(); s.refresh_memory(); s.total_memory() })
}

// ---- The monthly report ----
pub async fn reports(State(app): State<S>, ctx: Ctx) -> R {
    let sent: Vec<String> = app.db.rows("SELECT month FROM reports WHERE user_id=? ORDER BY month DESC LIMIT 13", [ctx.id])?.iter().map(|r| r.s("month")).collect();
    // Months with visitors, also those from before the first report.
    let mut all: Vec<String> = app.db.rows("SELECT DISTINCT substr(t.day,1,7) AS m FROM traffic t JOIN domains d ON d.id=t.domain_id WHERE d.user_id=? ORDER BY 1 DESC LIMIT 13", [ctx.id])?.iter().map(|r| r.s("m")).collect();
    all.extend(sent.iter().cloned());
    all.push(chrono::Utc::now().format("%Y-%m").to_string());
    all.retain(|m| crate::services::report::valid(m));
    all.sort();
    all.dedup();
    all.reverse();
    Ok(Json(json!({"months": all, "sent": sent, "on": options::on(&app, "monthly_reports")})))
}
fn month(m: &str) -> Result<&str, E> { if crate::services::report::valid(m) { Ok(m) } else { Err(not_found("There is no report for this month")) } }
pub async fn report(State(app): State<S>, ctx: Ctx, Path(m): Path<String>) -> R { Ok(Json(crate::services::report::get(&app, ctx.id, month(&m)?)?)) }
/// Send it to the address of the account right now.
pub async fn send_report(State(app): State<S>, ctx: Ctx, uri: axum::http::Uri, h: HeaderMap, Path(m): Path<String>) -> R {
    ctx.in_person()?;
    if !crate::services::notify::ready(&app) { return Err(bad("This panel does not send email yet. An administrator can set a sender address under Mail server.")) }
    if ctx.user(&app, ctx.id)?.s("email").is_empty() { return Err(bad("Add your email address on the profile page first")) }
    let key = format!("report:{}", ctx.id);
    if app.throttled(&key) { return Err(forbidden("Too many attempts. Try again in 15 minutes.")) }
    app.failed(&key);
    let r = crate::services::report::get(&app, ctx.id, month(&m)?)?;
    crate::services::report::mail(&app, ctx.id, &r, super::door::address(&app, &h, &uri, ctx.https));
    ok()
}
