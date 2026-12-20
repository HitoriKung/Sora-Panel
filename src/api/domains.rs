use crate::{auth::{self, Ctx}, db::J, error::*, os, paths, secret, services::{components, dns as dnsd, mysql, php, tls, web}, state::S};
use axum::{extract::{Path, Query, State}, Json};
use rusqlite::params;
use serde_json::{json, Value};

pub async fn list(State(app): State<S>, ctx: Ctx) -> R {
    let month = chrono::Utc::now().format("%Y-%m").to_string();
    Ok(Json(json!(ctx.shared(app.db.rows(
        &format!(
            "SELECT d.id,d.name,d.kind,d.parent_id,d.docroot,d.mode,d.php_version,d.status,d.ssl_type,d.ssl_expires,d.closed,d.user_id,d.created_at,u.username AS owner,p.name AS parent,
             (SELECT COALESCE(SUM(bytes),0) FROM traffic t WHERE t.domain_id=d.id AND t.day LIKE ?||'%') AS bytes,
             (SELECT COALESCE(SUM(hits),0) FROM traffic t WHERE t.domain_id=d.id AND t.day LIKE ?1||'%') AS hits
             FROM domains d JOIN users u ON u.id=d.user_id LEFT JOIN domains p ON p.id=d.parent_id WHERE {} ORDER BY d.name",
            ctx.scope("d.user_id")
        ),
        [month],
    )?, "id"))))
}

pub fn valid_domain(app: &S, n: &str) -> Result<(), E> {
    let labels: Vec<&str> = n.split('.').collect();
    let good = n.len() <= 200 && labels.len() >= 2 && labels.iter().all(|l| !l.is_empty() && l.len() < 64 && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')) && !labels.last().unwrap().bytes().all(|b| b.is_ascii_digit());
    if !good {
        return Err(bad("Enter a domain such as example.com"));
    }
    if labels[0] == "www" {
        return Err(bad("Leave out www. It is added automatically."));
    }
    if n == app.db.setting("hostname") || app.brands.read().unwrap().contains_key(n) {
        return Err(bad("This name belongs to the server itself"));
    }
    Ok(())
}

pub async fn create(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    let (id, name) = add(&app, &ctx, &b)?;
    Ok(Json(json!({"id": id, "name": name})))
}
pub fn add(app: &S, ctx: &Ctx, b: &Value) -> Result<(i64, String), E> {
    let kind = b.s("kind");
    let (user, name, parent) = match kind.as_str() {
        "domain" => (ctx.owner(app, b)?, b.s("name").to_lowercase(), None),
        "subdomain" | "alias" => {
            let p = ctx.own(app, "domains", b.i("parent_id"))?;
            if p["kind"] != "domain" {
                return Err(bad("Choose a main domain"));
            }
            let n = b.s("name").to_lowercase();
            let n = if kind == "subdomain" { format!("{}.{}", n.trim_end_matches(&format!(".{}", p.s("name"))), p.s("name")) } else { n };
            (ctx.user(app, p.i("user_id"))?, n, Some(p))
        }
        _ => return Err(bad("Unknown domain type")),
    };
    let uid = user.i("id");
    valid_domain(app, &name)?;
    auth::check_limit(app, uid, if kind == "subdomain" { "subdomains" } else { "domains" })?;
    if app.db.int("SELECT COUNT(*) FROM domains WHERE name=?", [&name])? > 0 {
        return Err(bad("This domain is already on the server"));
    }
    // Nobody may claim a name above or below a domain that belongs to someone else.
    if kind != "subdomain" {
        let clash = app.db.int("SELECT COUNT(*) FROM domains WHERE user_id<>?1 AND (?2 LIKE '%.'||name OR name LIKE '%.'||?2)", params![uid, name])?;
        if clash > 0 && !ctx.is_admin() {
            return Err(bad("This name overlaps with a domain of another account"));
        }
    }
    let docroot = if kind == "alias" { String::new() } else { format!("domains/{name}/public_html") };
    let v = b.s("php_version");
    if !v.is_empty() && php::pick(app, &v).is_none() {
        return Err(bad("This PHP version is not installed"));
    }
    let id = app.db.insert(
        "INSERT INTO domains(user_id,name,kind,parent_id,docroot,php_version) VALUES(?,?,?,?,?,?)",
        params![uid, name, kind, parent.as_ref().map(|p| p.i("id")), docroot, v],
    )?;
    if kind != "alias" {
        os::by(uid, || {
            let dir = paths::target(&app.cfg.home(&user.s("username")), &docroot)?;
            std::fs::create_dir_all(&dir)?;
            if std::fs::read_dir(&dir)?.next().is_none() {
                std::fs::write(dir.join("index.html"), include_str!("../../ui/welcome.html").replace("{{domain}}", &name))?;
            }
            Ok::<_, E>(())
        })?;
    }
    match &parent {
        Some(p) if kind == "subdomain" => {
            let label = name.trim_end_matches(&format!(".{}", p.s("name"))).to_string();
            let ip = app.db.setting("server_ip");
            let ip = if ip.is_empty() { "127.0.0.1".to_string() } else { ip };
            app.db.exec("INSERT INTO dns_records(domain_id,name,type,value) VALUES(?,?,?,?)", params![p.i("id"), label, if ip.contains(':') { "AAAA" } else { "A" }, ip])?;
            dnsd::bump(app);
        }
        _ => dnsd::defaults(app, id),
    }
    web::reload(app);
    ctx.log(app, "domain.create", &name);
    if kind != "alias" { crate::services::notify::note(app, user.i("id"), "good", &format!("Website {name} was added"), "", &format!("site/{id}")) }
    Ok((id, name))
}

pub async fn get(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let mut d = ctx.own(&app, "domains", id)?;
    d["php_settings"] = serde_json::from_str(&d.s("php_settings")).unwrap_or_default();
    // Whether WordPress is in the website folder, for the add-on card.
    let wp = d["mode"] == "php" && os::by(d.i("user_id"), || Ok::<_, E>(paths::target(&app.cfg.home(&d.s("owner")), &d.s("docroot")).map(|r| r.join("wp-config.php").is_file()).unwrap_or(false))).unwrap_or(false);
    Ok(Json(json!({
        "wordpress": wp,
        "domain": d, "php_defaults": php::defaults().iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
        "redirects": app.db.rows("SELECT * FROM redirects WHERE domain_id=? ORDER BY path", [id])?,
        "protected": app.db.rows("SELECT id,path,username FROM protected_dirs WHERE domain_id=? ORDER BY path,username", [id])?,
        "children": app.db.rows("SELECT id,name,kind FROM domains WHERE parent_id=? ORDER BY name", [id])?,
        "apps": app.db.rows("SELECT id,name,port FROM apps WHERE user_id=?", [d.i("user_id")])?,
        "ssl_job": app.job_json(&format!("ssl-{id}")), "wp_job": app.job_json(&format!("wp-{id}")),
    })))
}

pub async fn update(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let d = ctx.own(&app, "domains", id)?;
    let text = |k: &str| if b.has(k) { b.s(k) } else { d.s(k) };
    let flag = |k: &str| if b.has(k) { b.b(k) } else { d.b(k) };
    let mode = text("mode");
    let status = text("status");
    if !["active", "suspended"].contains(&status.as_str()) {
        return Err(bad("Unknown status"));
    }
    if status != d.s("status") {
        ctx.staff()?;
    }
    if d["kind"] == "alias" {
        return Err(bad("An alias follows the settings of its main domain"));
    }
    // The folder is the limit of somebody who was invited, and applications belong to the account.
    if ctx.help.is_some() && ((b.has("docroot") && b.s("docroot") != d.s("docroot")) || (b.has("app_id") && b.i("app_id") != d.i("app_id")) || (mode == "proxy" && d["mode"] != "proxy")) {
        return Err(forbidden("Only the owner can change the folder and the application of this website"));
    }
    let app_id = if b.has("app_id") { Some(b.i("app_id")).filter(|i| *i > 0) } else { d["app_id"].as_i64() };
    match mode.as_str() {
        "php" | "static" => {}
        "proxy" => {
            let a = app_id.ok_or_else(|| bad("Choose an application"))?;
            if app.db.int("SELECT COUNT(*) FROM apps WHERE id=? AND user_id=?", [a, d.i("user_id")])? == 0 {
                return Err(bad("Choose an application of this account"));
            }
        }
        "redirect" => valid_url(&text("redirect_url"))?,
        _ => return Err(bad("Unknown website type")),
    }
    let v = text("php_version");
    if !v.is_empty() && v != d.s("php_version") && php::pick(&app, &v).is_none() {
        return Err(bad("This PHP version is not installed"));
    }
    let settings = if b["php_settings"].is_object() {
        let mut m = b["php_settings"].as_object().unwrap().clone();
        // Extensions and functions have their own form and stay as they are.
        m.remove("ext");
        m.remove("funcs");
        m.remove("tools");
        for (k, v) in &m {
            if !php::valid_setting(k, v.as_str().unwrap_or("")) {
                return Err(bad(format!("{k} has an invalid value")));
            }
        }
        let old: Value = serde_json::from_str(&d.s("php_settings")).unwrap_or_default();
        for k in ["ext", "funcs"] { if !old[k].is_null() { m.insert(k.into(), old[k].clone()); } }
        Value::Object(m).to_string()
    } else {
        d.s("php_settings")
    };
    let mut docroot = text("docroot");
    if b.has("docroot") && docroot != d.s("docroot") {
        let _as = os::act(d.i("user_id"));
        let full = paths::target(&app.cfg.home(&d.s("owner")), &docroot)?;
        docroot = paths::rel(&app.cfg.home(&d.s("owner")), &full);
        if docroot.is_empty() || docroot == "tmp" || docroot.starts_with("tmp/") {
            return Err(bad("Choose a folder inside the account, such as domains/example.com/public_html"));
        }
        std::fs::create_dir_all(full)?;
    }
    if flag("force_https") && d.s("ssl_type").is_empty() {
        return Err(bad("Add a certificate before turning on HTTPS only"));
    }
    app.db.exec(
        "UPDATE domains SET mode=?,php_version=?,php_settings=?,docroot=?,app_id=?,redirect_url=?,force_https=?,rewrite=?,listing=?,status=? WHERE id=?",
        params![mode, v, settings, docroot, app_id, text("redirect_url"), flag("force_https"), flag("rewrite"), flag("listing"), status, id],
    )?;
    app.php.reset(id);
    web::reload(&app);
    ctx.log(&app, "domain.update", d.s("name"));
    ok()
}

/// Remove everything kept outside the customer's own folder.
pub fn forget(app: &S, id: i64) {
    app.php.reset(id);
    tls::remove(app, id);
    let _ = std::fs::remove_dir_all(app.cfg.data_dir.join("php-conf").join(id.to_string()));
    let _ = std::fs::remove_dir_all(app.cfg.logs().join(id.to_string()));
    for m in app.db.rows("SELECT m.*,u.username AS owner FROM mailboxes m JOIN domains d ON d.id=m.domain_id JOIN users u ON u.id=d.user_id WHERE d.id=?", [id]).unwrap_or_default() {
        let _ = std::fs::remove_dir_all(crate::services::mail::folder(app, &m));
    }
}

pub async fn remove(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let d = ctx.own(&app, "domains", id)?;
    for c in app.db.rows("SELECT id FROM domains WHERE parent_id=?", [id])? {
        forget(&app, c.i("id"));
    }
    forget(&app, id);
    if d["kind"] == "subdomain" {
        let p = app.db.row("SELECT id,name FROM domains WHERE id=?", [d.i("parent_id")])?.unwrap_or_default();
        let label = d.s("name").trim_end_matches(&format!(".{}", p.s("name"))).to_string();
        app.db.exec("DELETE FROM dns_records WHERE domain_id=? AND name=? AND type IN('A','AAAA')", params![p.i("id"), label])?;
    }
    app.db.exec("DELETE FROM domains WHERE id=?", [id])?;
    dnsd::bump(&app);
    web::reload(&app);
    tls::reload(&app);
    ctx.log(&app, "domain.delete", d.s("name"));
    ok()
}

fn valid_url(u: &str) -> Result<(), E> {
    let p = reqwest::Url::parse(u).map_err(|_| bad("Enter a full address such as https://example.com/page"))?;
    if !["http", "https"].contains(&p.scheme()) || u.len() > 1000 || u.chars().any(|c| c.is_control()) {
        return Err(bad("Enter a full address such as https://example.com/page"));
    }
    Ok(())
}
/// Own path, always with one leading slash.
fn url_path(p: &str) -> Result<String, E> {
    let c = paths::clean(p)?.to_string_lossy().replace('\\', "/");
    Ok(format!("/{c}"))
}

pub async fn add_redirect(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let d = ctx.own(&app, "domains", id)?;
    let (path, to, code) = (url_path(&b.s("path"))?, b.s("target"), b.i("code"));
    if !(to.starts_with('/') && !to.starts_with("//") && !to.chars().any(|c| c.is_control())) {
        valid_url(&to)?;
    }
    if ![301, 302, 307, 308].contains(&code) {
        return Err(bad("Choose a redirect type"));
    }
    if to.trim_end_matches('/') == path.trim_end_matches('/') {
        return Err(bad("The address would redirect to itself"));
    }
    app.db.exec("INSERT INTO redirects(domain_id,path,target,code) VALUES(?,?,?,?) ON CONFLICT(domain_id,path) DO UPDATE SET target=excluded.target,code=excluded.code", params![id, path, to, code])?;
    web::reload(&app);
    ctx.log(&app, "redirect.save", format!("{}{path}", d.s("name")));
    ok()
}
pub async fn delete_redirect(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let r = ctx.own_via_domain(&app, "redirects", id)?;
    app.db.exec("DELETE FROM redirects WHERE id=?", [id])?;
    web::reload(&app);
    ctx.log(&app, "redirect.delete", format!("{}{}", r.s("domain"), r.s("path")));
    ok()
}
pub async fn add_protected(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let d = ctx.own(&app, "domains", id)?;
    let (path, user, pass) = (url_path(&b.s("path"))?.to_lowercase(), b.s("username"), b["password"].as_str().unwrap_or(""));
    if user.is_empty() || user.len() > 60 || user.contains(':') || pass.len() < 6 {
        return Err(bad("Enter a username without a colon and a password of at least 6 characters"));
    }
    app.db.exec("INSERT INTO protected_dirs(domain_id,path,username,password) VALUES(?,?,?,?) ON CONFLICT(domain_id,path,username) DO UPDATE SET password=excluded.password", params![id, path, user, secret::hash_password(pass)])?;
    web::reload(&app);
    ctx.log(&app, "protect.save", format!("{}{path}", d.s("name")));
    ok()
}
pub async fn delete_protected(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let r = ctx.own_via_domain(&app, "protected_dirs", id)?;
    app.db.exec("DELETE FROM protected_dirs WHERE id=?", [id])?;
    web::reload(&app);
    ctx.log(&app, "protect.delete", format!("{}{}", r.s("domain"), r.s("path")));
    ok()
}

pub async fn ssl(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let d = ctx.own(&app, "domains", id)?;
    if d["kind"] == "alias" {
        return Err(bad("An alias uses the certificate of its main domain"));
    }
    let job = format!("ssl-{id}");
    if app.job_running(&job) {
        return Err(bad("A certificate request is already running"));
    }
    match b.s("action").as_str() {
        "self" => {
            let (c, k) = tls::self_signed(tls::names(&app, &d))?;
            tls::install(&app, id, "self-signed", &c, &k)?;
        }
        "upload" => tls::install(&app, id, "custom", &b.s("cert"), &b.s("key"))?,
        "letsencrypt" => {
            app.job(&job, "running", 0, "Requesting a certificate");
            let (a, d) = (app.clone(), d.clone());
            tokio::spawn(async move {
                let (who, name, link) = (d.i("user_id"), d.s("name"), format!("site/{}/domain", d.i("id")));
                match tls::lets_encrypt(&a, &d).await {
                    Ok(_) => { a.job(&job, "done", 100, "Certificate installed"); crate::services::notify::note(&a, who, "good", &format!("HTTPS is on for {name}"), "", &link) }
                    Err(e) => { crate::services::notify::note(&a, who, "bad", &format!("HTTPS could not be turned on for {name}"), &format!("{e:#}"), &link); a.job(&job, "failed", 0, format!("{e:#}")) }
                }
            });
        }
        "remove" => {
            tls::remove(&app, id);
            app.db.exec("UPDATE domains SET ssl_type='',ssl_expires='',force_https=0 WHERE id=?", [id])?;
            tls::reload(&app);
            web::reload(&app);
        }
        _ => return Err(bad("Unknown action")),
    }
    ctx.log(&app, &format!("ssl.{}", b.s("action")), d.s("name"));
    ok()
}

/// Maintenance: visitors see a notice, the owner opens the website with a secret link.
pub async fn maintenance(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let d = whole(&app, &ctx, id)?;
    let (title, text) = (b.s("title"), b.s("text"));
    if title.chars().count() > 120 || text.chars().count() > 1000 { return Err(bad("The title can have 120 characters and the text 1000")) }
    let key = if d.s("closed_key").is_empty() || b.b("new_key") { secret::random(24) } else { d.s("closed_key") };
    app.db.exec("UPDATE domains SET closed=?,closed_title=?,closed_text=?,closed_key=? WHERE id=?", params![b.b("on"), title, text, key, id])?;
    web::reload(&app);
    if b.b("on") != d.b("closed") { ctx.log(&app, if b.b("on") { "domain.close" } else { "domain.open" }, d.s("name")); }
    Ok(Json(json!({"key": key})))
}
fn whole(app: &S, ctx: &Ctx, id: i64) -> Result<Value, E> {
    let d = ctx.own(app, "domains", id)?;
    if d["kind"] == "alias" { Err(bad("An alias follows the settings of its main domain")) } else { Ok(d) }
}
/// What is wrong with this website?
pub async fn check(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let d = whole(&app, &ctx, id)?;
    Ok(Json(crate::services::check::run(&app, &d).await?))
}
pub async fn repair(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let d = whole(&app, &ctx, id)?;
    crate::services::check::repair(&app, &d, &b.s("fix")).await?;
    ctx.log(&app, "domain.repair", d.s("name"));
    ok()
}

/// Last part of a log file.
pub fn tail(f: &std::path::Path) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(f) else { return String::new() };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let _ = f.seek(SeekFrom::Start(len.saturating_sub(64 * 1024)));
    let mut b = vec![];
    let _ = f.read_to_end(&mut b);
    let s = String::from_utf8_lossy(&b).into_owned();
    let v: Vec<&str> = s.lines().collect();
    v[v.len().saturating_sub(300)..].join("\n")
}
pub async fn logs(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Query(q): Query<Value>) -> R {
    ctx.own(&app, "domains", id)?;
    let f = if q.s("kind") == "error" { "php-error.log" } else { "access.log" };
    Ok(Json(json!({"text": tail(&app.cfg.logs().join(id.to_string()).join(f))})))
}
pub async fn stats(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    ctx.own(&app, "domains", id)?;
    let from = (chrono::Utc::now() - chrono::Duration::days(29)).format("%Y-%m-%d").to_string();
    Ok(Json(json!(app.db.rows("SELECT day,hits,bytes,visitors FROM traffic WHERE domain_id=? AND day>=? ORDER BY day", params![id, from])?)))
}

pub async fn dns(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let d = ctx.own(&app, "domains", id)?;
    Ok(Json(json!({"domain": d.s("name"), "records": app.db.rows("SELECT * FROM dns_records WHERE domain_id=? ORDER BY name<>'@',name,type", [id])?})))
}
pub fn dns_values(b: &Value, zone: &str) -> Result<(String, String, String, i64, i64), E> {
    let (n, t, v, ttl, prio) = (b.s("name").to_lowercase(), b.s("type"), b.s("value"), b.i("ttl"), b.i("prio"));
    let n = if n.is_empty() { "@".to_string() } else { n };
    let f = dnsd::fqdn(&n, zone);
    if (f != zone && !f.ends_with(&format!(".{zone}"))) || !dnsd::valid_name(f.strip_prefix("*.").unwrap_or(&f)) {
        return Err(bad("The name must be inside this domain"));
    }
    if !(60..=604800).contains(&ttl) {
        return Err(bad("TTL is between 60 and 604800 seconds"));
    }
    if v.chars().any(|c| c.is_control()) || dnsd::rdata(&t, &v, prio, zone).is_none() {
        return Err(bad(format!("This is not a valid {t} value")));
    }
    if t == "CNAME" && f == zone {
        return Err(bad("The domain itself cannot be a CNAME. Use an A record."));
    }
    Ok((n, t, v, ttl, prio))
}
pub fn cname_clash(app: &S, dom: i64, id: i64, n: &str, t: &str) -> Result<(), E> {
    let c = app.db.int("SELECT COUNT(*) FROM dns_records WHERE domain_id=?1 AND id<>?2 AND name=?3 AND (type='CNAME' OR ?4='CNAME')", params![dom, id, n, t])?;
    if c > 0 { Err(bad("A CNAME cannot share its name with other records")) } else { Ok(()) }
}
pub async fn add_dns(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let d = ctx.own(&app, "domains", id)?;
    if d["kind"] == "subdomain" {
        return Err(bad("Subdomains use the DNS zone of their main domain"));
    }
    if app.db.int("SELECT COUNT(*) FROM dns_records WHERE domain_id=?", [id])? >= 500 {
        return Err(bad("A zone can hold 500 records"));
    }
    let (n, t, v, ttl, prio) = dns_values(&b, &d.s("name"))?;
    cname_clash(&app, id, 0, &n, &t)?;
    app.db.exec("INSERT INTO dns_records(domain_id,name,type,value,ttl,prio) VALUES(?,?,?,?,?,?)", params![id, n, t, v, ttl, prio])?;
    dnsd::bump(&app);
    ctx.log(&app, "dns.add", format!("{} {n} {t}", d.s("name")));
    ok()
}
pub async fn update_dns(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let r = ctx.own_via_domain(&app, "dns_records", id)?;
    let (n, t, v, ttl, prio) = dns_values(&b, &r.s("domain"))?;
    cname_clash(&app, r.i("domain_id"), id, &n, &t)?;
    app.db.exec("UPDATE dns_records SET name=?,type=?,value=?,ttl=?,prio=? WHERE id=?", params![n, t, v, ttl, prio, id])?;
    dnsd::bump(&app);
    ctx.log(&app, "dns.update", format!("{} {n} {t}", r.s("domain")));
    ok()
}
pub async fn delete_dns(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let r = ctx.own_via_domain(&app, "dns_records", id)?;
    app.db.exec("DELETE FROM dns_records WHERE id=?", [id])?;
    dnsd::bump(&app);
    ctx.log(&app, "dns.delete", format!("{} {} {}", r.s("domain"), r.s("name"), r.s("type")));
    ok()
}
pub async fn reset_dns(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let d = ctx.own(&app, "domains", id)?;
    if d["kind"] == "subdomain" {
        return Err(bad("Subdomains use the DNS zone of their main domain"));
    }
    app.db.exec("DELETE FROM dns_records WHERE domain_id=?", [id])?;
    dnsd::defaults(&app, id);
    let ip = app.db.row("SELECT value,type FROM dns_records WHERE domain_id=? AND name='@' AND type IN('A','AAAA')", [id])?.unwrap_or_default();
    for c in app.db.rows("SELECT name FROM domains WHERE parent_id=? AND kind='subdomain'", [id])? {
        let label = c.s("name").trim_end_matches(&format!(".{}", d.s("name"))).to_string();
        app.db.exec("INSERT INTO dns_records(domain_id,name,type,value) VALUES(?,?,?,?)", params![id, label, ip.s("type"), ip.s("value")])?;
    }
    ctx.log(&app, "dns.reset", d.s("name"));
    ok()
}

/// One click WordPress: database, files and wp-config.php. The site then opens its own setup page.
pub async fn wordpress(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let d = ctx.own(&app, "domains", id)?;
    if d["mode"] != "php" || d["kind"] == "alias" {
        return Err(bad("WordPress needs a PHP website"));
    }
    if php::pick(&app, &d.s("php_version")).is_none() {
        return Err(bad("PHP is not installed on this server yet"));
    }
    let uid = d.i("user_id");
    auth::check_limit(&app, uid, "databases")?;
    let (root, welcome, ours, others) = os::by(uid, || {
        let root = paths::target(&app.cfg.home(&d.s("owner")), &d.s("docroot"))?;
        std::fs::create_dir_all(&root)?;
        let welcome = root.join("index.html");
        let ours = std::fs::read_to_string(&welcome).map(|s| s.contains("sora-welcome")).unwrap_or(false);
        let others = std::fs::read_dir(&root)?.flatten().filter(|e| !(ours && e.file_name() == "index.html")).count();
        Ok::<_, E>((root, welcome, ours, others))
    })?;
    if others > 0 {
        return Err(bad("The website folder is not empty. Move or delete its files first."));
    }
    let job = format!("wp-{id}");
    if app.job_running(&job) {
        return Err(bad("An installation is already running"));
    }
    app.job(&job, "running", 0, "Downloading WordPress");
    let name = format!("{}_wp{}", d.s("owner"), secret::random(5).to_lowercase());
    ctx.log(&app, "wordpress.install", d.s("name"));
    let (site_name, site_link) = (d.s("name"), format!("site/{id}"));
    let a = app.clone();
    tokio::spawn(async move {
        let app = a;
        let r: Result<(), E> = async {
            let zip = app.cfg.data_dir.join("cache").join("wordpress-latest.zip");
            let fresh = std::fs::metadata(&zip).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).map(|e| e.as_secs() < 86400).unwrap_or(false);
            if !fresh {
                components::download(&app, &job, components::WORDPRESS, None, &zip).await?;
            }
            app.job(&job, "running", 85, "Creating the database");
            let pass = secret::random(24);
            super::databases::make(&app, uid, &name).await?;
            let dbid = app.db.int("SELECT id FROM databases WHERE name=?", [&name])?;
            mysql::create_user(&app, &name, &name, &pass).await?;
            app.db.exec("INSERT INTO db_users(database_id,username) VALUES(?,?)", params![dbid, name])?;
            app.job(&job, "running", 90, "Unpacking files");
            let (z, r, room) = (std::fs::File::open(&zip)?, root.clone(), app.room(uid));
            let n = os::work(uid, move || components::unzip(z, &r, true, room)).await?.map_err(|e| bad(format!("{e:#}")))?;
            app.add_usage(uid, n);
            let (h, p) = mysql::address(&app);
            let mut c = format!("<?php\ndefine('DB_NAME', '{name}');\ndefine('DB_USER', '{name}');\ndefine('DB_PASSWORD', '{pass}');\ndefine('DB_HOST', '{h}:{p}');\ndefine('DB_CHARSET', 'utf8mb4');\ndefine('DB_COLLATE', '');\n");
            for k in ["AUTH_KEY", "SECURE_AUTH_KEY", "LOGGED_IN_KEY", "NONCE_KEY", "AUTH_SALT", "SECURE_AUTH_SALT", "LOGGED_IN_SALT", "NONCE_SALT"] {
                c += &format!("define('{k}', '{}');\n", secret::random(64));
            }
            c += "$table_prefix = 'wp_';\ndefine('WP_DEBUG', false);\ndefine('FS_METHOD', 'direct');\nif (!defined('ABSPATH')) define('ABSPATH', __DIR__ . '/');\nrequire_once ABSPATH . 'wp-settings.php';\n";
            os::by(uid, || {
                if ours {
                    let _ = std::fs::remove_file(&welcome);
                }
                std::fs::write(root.join("wp-config.php"), c)
            })?;
            Ok(())
        }
        .await;
        match r {
            Ok(_) => { app.job(&job, "done", 100, "WordPress is ready. Open the website to finish its setup."); crate::services::notify::note(&app, uid, "good", &format!("WordPress is ready on {site_name}"), "Open the website to finish its setup.", &site_link) }
            Err(e) => { crate::services::notify::note(&app, uid, "bad", &format!("WordPress could not be installed on {site_name}"), &e.message(), &site_link); app.job(&job, "failed", 0, e.message()) }
        }
    });
    ok()
}
