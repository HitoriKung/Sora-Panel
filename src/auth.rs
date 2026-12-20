use crate::{api, db::J, error::*, secret, services::options, state::S};
use axum::{extract::{ConnectInfo, FromRequestParts}, http::{header, request::Parts, Method, StatusCode}};
use serde_json::{json, Value};
use std::net::SocketAddr;

pub const COOKIE: &str = "sora_session";
/// Over HTTPS the name says that only this very host may set it, so a website on a neighbouring
/// subdomain cannot slip somebody a session of its own.
pub const SAFE_COOKIE: &str = "__Host-sora_session";
/// A browser that did nothing for this long has to sign in again.
fn idle() -> i64 { options::SESSION_HOURS.get() * 3600 }

/// The signed in account behind a request.
#[derive(Clone)]
pub struct Ctx {
    pub id: i64,
    pub username: String,
    pub role: String,
    /// Set while an admin or reseller is using "Log in as".
    pub real: Option<(i64, String)>,
    /// Name of the AI connection that acts for this account.
    pub ai: String,
    /// Hash of the browser session; empty for API tokens.
    pub session: String,
    pub ip: String,
    /// The request came over HTTPS, so its cookie must stay there.
    pub https: bool,
    /// Set while somebody who was invited works on one website of this account.
    pub help: Option<Help>,
}

/// What somebody who was invited may do: one website at a time, and only what was ticked. Every
/// request passes `allows` first, and `own` checks the thing itself again.
#[derive(Clone)]
pub struct Help { pub id: i64, pub site: i64, pub name: String, pub rights: Vec<String>, pub dbs: Vec<i64>, pub folder: String }
pub const RIGHTS: &[&str] = &["files", "settings", "databases", "email", "dns"];
impl Help {
    pub fn may(&self, right: &str) -> bool { self.rights.iter().any(|r| r == right) }
    fn load(app: &S, id: i64, site: i64, owner: i64, helper: i64) -> Option<Help> {
        let r = app.db.row("SELECT h.rights,d.name,d.docroot FROM helpers h JOIN helper_sites s ON s.helper_id=h.id JOIN domains d ON d.id=s.domain_id WHERE h.id=? AND h.owner_id=? AND h.user_id=? AND d.id=? AND d.user_id=h.owner_id AND d.kind<>'alias'",
            rusqlite::params![id, owner, helper, site]).ok()??;
        let dbs = app.db.rows("SELECT x.database_id FROM helper_dbs x JOIN databases d ON d.id=x.database_id WHERE x.helper_id=? AND d.user_id=?", [id, owner]).ok()?.iter().map(|r| r.i("database_id")).collect();
        let (name, root) = (r.s("name"), r.s("docroot"));
        // The whole folder of the website, so a Laravel project is in reach too. A folder chosen elsewhere is the limit itself.
        let own = format!("domains/{name}");
        let folder = if root == own || root.starts_with(&format!("{own}/")) { own } else { root };
        Some(Help { id, site, rights: r.s("rights").split(',').filter(|r| RIGHTS.contains(r)).map(String::from).collect(), name, dbs, folder })
    }
    /// Everything that is not named here is refused.
    pub fn allows(&self, m: &Method, path: &str) -> bool {
        let look = matches!(*m, Method::GET | Method::HEAD);
        let p: Vec<&str> = path.strip_prefix('/').unwrap_or(path).split('/').collect();
        match p.as_slice() {
            ["me"] | ["announcements", "now"] | ["domains"] => look,
            ["me", "prefs"] | ["logout"] | ["login-back"] => true,
            ["domains", d, rest @ ..] if d.parse() == Ok(self.site) => match rest {
                [] => look || (*m == Method::PUT && self.may("settings")),
                ["stats"] | ["check"] => look,
                ["logs"] => look && (self.may("files") || self.may("settings")),
                ["redirects"] | ["protected"] | ["ssl"] | ["maintenance"] | ["php"] | ["pages"] | ["pages", "preview"] | ["hotlink"] | ["shield"] | ["repair"] => self.may("settings"),
                ["laravel"] => self.may("settings") && self.may("files"),
                ["dns"] | ["dns", "reset"] => self.may("dns"),
                ["mail-check"] => self.may("email"),
                _ => false,
            },
            ["redirects", _] | ["protected", _] => self.may("settings"),
            ["dns", _] => self.may("dns"),
            ["files"] | ["files", _] => self.may("files"),
            ["databases"] => look && self.may("databases"),
            ["databases", d, "query" | "schema" | "phpmyadmin" | "export" | "import" | "slow" | "index"] => self.may("databases") && d.parse().is_ok_and(|d| self.dbs.contains(&d)),
            ["mailboxes"] | ["mailboxes", ..] | ["messages", ..] | ["aliases"] | ["aliases", _] => self.may("email"),
            _ => false,
        }
    }
}
/// An account made from an invitation has no hosting of its own: its own things are its profile,
/// its notifications and what was shared with it.
fn helper_page(path: &str) -> bool {
    let mut p = path.trim_start_matches('/').split('/');
    let (a, b) = (p.next().unwrap_or(""), p.next());
    matches!(a, "me" | "logout" | "help" | "invite" | "notes") && b != Some("tokens") && b != Some("send") || (a == "announcements" && b == Some("now"))
}

/// Put on requests that arrived over HTTPS.
#[derive(Clone)]
pub struct Https;

/// Put on requests the panel makes to itself for an AI. Nothing from the network can set it.
#[derive(Clone)]
pub struct Inside(pub Ctx);

/// A token may only make so many requests per minute.
pub fn count_call(app: &S, token: &str) -> Result<(), E> {
    let mut m = app.api_calls.lock().unwrap();
    if m.len() > 1000 { m.retain(|_, (t, _)| t.elapsed().as_secs() < 60) }
    let e = m.entry(token.into()).or_insert((std::time::Instant::now(), 0));
    if e.0.elapsed().as_secs() >= 60 { *e = (std::time::Instant::now(), 0) }
    e.1 += 1;
    let most = options::API_RATE.get();
    if e.1 as i64 > most { return Err(E::Http(StatusCode::TOO_MANY_REQUESTS, format!("An API token can make {most} requests per minute"))) }
    Ok(())
}
/// Who may connect an AI: everybody, only staff, or nobody.
pub fn ai_allowed(app: &S, uid: i64) -> bool {
    match app.db.setting("ai_access").as_str() {
        "off" => false,
        "staff" => app.db.int("SELECT COUNT(*) FROM users WHERE id=? AND role<>'user'", [uid]).unwrap_or(0) == 1,
        _ => true,
    }
}

/// May this account use API tokens? Customers of a reseller also need the reseller to have the right.
pub fn api_allowed(app: &S, uid: i64) -> bool {
    app.db.int("SELECT COUNT(*) FROM users u LEFT JOIN users p ON p.id=u.parent_id WHERE u.id=? AND u.api_access=1 AND (p.id IS NULL OR p.role='admin' OR p.api_access=1)", [uid]).unwrap_or(0) == 1
}

pub fn cookie(h: &axum::http::HeaderMap, name: &str) -> Option<String> {
    h.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).find_map(|c| {
        let (k, v) = c.trim().split_once('=')?;
        (k == name).then(|| v.to_string())
    })
}

fn deny(m: &str) -> E { E::Http(StatusCode::UNAUTHORIZED, m.into()) }

/// Is the browser session this came from still signed in and allowed? Counts as activity.
pub fn alive(app: &S, c: &Ctx) -> bool {
    let now = chrono::Utc::now().timestamp();
    let Ok(Some(r)) = app.db.row("SELECT * FROM sessions WHERE token=? AND seen_at>?", rusqlite::params![c.session, now - idle()]) else { return false };
    let who = if r.has("real_user_id") { r.i("real_user_id") } else { r.i("user_id") };
    if app.db.row("SELECT safety FROM users WHERE id=?", [who]).ok().flatten().is_none_or(|u| api::rested(&api::safety_of(&u), r.i("seen_at"))) { return false }
    if now - r.i("seen_at") > 60 {
        let _ = app.db.exec("UPDATE sessions SET seen_at=? WHERE token=?", rusqlite::params![now, c.session]);
    }
    let Some(who) = c.real.as_ref().map(|r| r.0).or(Some(c.id)).filter(|w| app.account_active(*w)) else { return false };
    let help = match &c.help { Some(h) => app.account_active(c.id) && Help::load(app, h.id, h.site, c.id, who).is_some(), None => true };
    r.i("user_id") == c.id && help
}

impl FromRequestParts<S> for Ctx {
    type Rejection = E;
    async fn from_request_parts(p: &mut Parts, app: &S) -> Result<Self, E> {
        if let Some(i) = p.extensions.get::<Inside>() { return Ok(i.0.clone()) }
        let ip = p.extensions.get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip().to_canonical().to_string()).unwrap_or_default();
        let now = chrono::Utc::now().timestamp();
        let bearer = p.headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).map(|s| s.to_string());
        // Set for a browser session: when it was last used, and the choices of whoever sits in front of it.
        let (mut seen, mut own) = (0, None);
        let (uid, real, session, help) = if let Some(t) = bearer {
            let h = secret::sha256(t.trim());
            let r = app.db.row("SELECT user_id,readonly FROM api_tokens WHERE token=? AND (expires_at IS NULL OR expires_at>?)", rusqlite::params![h, now])?.ok_or_else(|| deny("Invalid or expired API token"))?;
            if !api_allowed(app, r.i("user_id")) { return Err(forbidden("API access is turned off for this account")) }
            if r.b("readonly") && !matches!(p.method, Method::GET | Method::HEAD) { return Err(forbidden("This API token can only read")) }
            count_call(app, &h)?;
            app.db.exec("UPDATE api_tokens SET used_at=CURRENT_TIMESTAMP WHERE token=?", [&h])?;
            (r.i("user_id"), None, String::new(), None)
        } else {
            let t = cookie(&p.headers, if app.cfg.panel_tls || p.extensions.get::<Https>().is_some() { SAFE_COOKIE } else { COOKIE }).ok_or_else(|| deny("Please sign in"))?;
            // A custom header cannot be sent cross-origin without CORS approval, which is never given.
            if !matches!(p.method, Method::GET | Method::HEAD) && !p.headers.contains_key("x-sora") {
                return Err(forbidden("Missing X-Sora header"));
            }
            let h = secret::sha256(t);
            let r = app.db.row("SELECT * FROM sessions WHERE token=? AND seen_at>?", rusqlite::params![h, now - idle()])?.ok_or_else(|| deny("Your session has ended. Please sign in again."))?;
            seen = r.i("seen_at");
            // The page marks what it asks by itself, so a forgotten window does not stay open for ever.
            if now - seen > 60 && !p.headers.contains_key("x-sora-idle") {
                app.db.exec("UPDATE sessions SET seen_at=? WHERE token=?", rusqlite::params![now, h])?;
            }
            let real = if r.has("real_user_id") {
                let ru = app.db.row("SELECT id,username,safety FROM users WHERE id=?", [r.i("real_user_id")])?.ok_or_else(|| deny("Please sign in"))?;
                if !app.account_active(ru.i("id")) { return Err(deny("This account is suspended")) }
                own = Some(api::safety_of(&ru));
                Some((ru.i("id"), ru.s("username")))
            } else { None };
            let help = if r.has("help_id") {
                let who = real.as_ref().map(|r| r.0).unwrap_or(0);
                let found = if app.account_active(r.i("user_id")) { Help::load(app, r.i("help_id"), r.i("help_site"), r.i("user_id"), who) } else { None };
                // Signing out and going back work, whatever happened to the invitation.
                if found.is_none() && !matches!(p.uri.path(), "/logout" | "/login-back") { return Err(deny("This website is no longer shared with you. Please sign in again.")) }
                Some(found.unwrap_or(Help { id: 0, site: 0, name: String::new(), rights: vec![], dbs: vec![], folder: String::new() }))
            } else { None };
            (r.i("user_id"), real, h, help)
        };
        let u = app.db.row("SELECT id,username,role,must_change,helper,totp_enabled,safety FROM users WHERE id=?", [uid])?.ok_or_else(|| deny("Please sign in"))?;
        if !session.is_empty() {
            let own = own.unwrap_or_else(|| api::safety_of(&u));
            if api::rested(&own, seen) {
                app.db.exec("DELETE FROM sessions WHERE token=?", [&session])?;
                return Err(deny("Your session has ended. Please sign in again."));
            }
            if !api::from_here(&own, &ip) { return Err(deny("This account can only be opened from the networks its owner chose")) }
            if real.is_none() { api::ask(app, &own, &p.method, p.uri.path(), &session)? }
        }
        if let Some(h) = &help {
            if !h.allows(&p.method, p.uri.path()) { return Err(forbidden("This is not shared with you")) }
        } else if u.b("helper") && !helper_page(p.uri.path()) {
            return Err(forbidden("This account has no hosting of its own"));
        }
        // Staff may still open a suspended account through "Log in as".
        if real.is_none() && !app.account_active(uid) { return Err(deny("This account is suspended")) }
        // The router has already removed "/api" here.
        if real.is_none() && u.b("must_change") && !matches!(p.uri.path(), "/me" | "/me/password" | "/logout") {
            return Err(forbidden("Set a new password first"));
        }
        if real.is_none() && !session.is_empty() && !u.b("totp_enabled") && options::needs_code(app, &u.s("role")) && !matches!(p.uri.path(), "/me" | "/me/password" | "/me/totp" | "/me/prefs" | "/logout") {
            return Err(forbidden("Turn on two-step sign in first"));
        }
        // Staff can look at the panel as a customer sees it: their own things only, no staff pages.
        let as_user = p.headers.get("x-sora-view").and_then(|v| v.to_str().ok()) == Some("user");
        let role = if as_user || help.is_some() { "user".to_string() } else { u.s("role") };
        Ok(Ctx { id: uid, username: u.s("username"), role, real, ai: String::new(), session, ip, https: p.extensions.get::<Https>().is_some(), help })
    }
}

impl Ctx {
    pub fn is_admin(&self) -> bool { self.role == "admin" }
    pub fn admin(&self) -> Result<(), E> { if self.is_admin() { Ok(()) } else { Err(forbidden("Administrator access is required")) } }
    pub fn staff(&self) -> Result<(), E> { if self.role != "user" { Ok(()) } else { Err(forbidden("Reseller access is required")) } }
    /// API tokens and impersonated sessions must not touch credentials.
    pub fn in_person(&self) -> Result<(), E> {
        if self.session.is_empty() || self.real.is_some() { Err(forbidden("Sign in to this account directly to change its security settings")) } else { Ok(()) }
    }
    pub fn log(&self, app: &S, action: &str, detail: impl AsRef<str>) {
        let actor = match &self.real { Some((_, r)) => format!("{r} as {}", self.username), None if !self.ai.is_empty() => format!("{} with AI ({})", self.username, self.ai), None if self.session.is_empty() => format!("{} via API", self.username), None => self.username.clone() };
        app.audit(&actor, action, detail.as_ref(), &self.ip);
    }

    /// SQL condition limiting `col` (a user id column) to the accounts this one may see.
    pub fn scope(&self, col: &str) -> String {
        match self.role.as_str() {
            "admin" => "1=1".into(),
            "reseller" => format!("{col} IN (SELECT id FROM users WHERE id={0} OR parent_id={0})", self.id),
            _ => format!("{col}={}", self.id),
        }
    }
    /// Load a user this account may manage (itself included).
    pub fn user(&self, app: &S, id: i64) -> Result<Value, E> {
        app.db.row(&format!("SELECT * FROM users WHERE id=? AND {}", self.scope("id")), [id])?.ok_or_else(|| not_found("Account not found"))
    }
    /// The account a new object is created for: `user_id` from the body, else the caller.
    pub fn owner(&self, app: &S, body: &Value) -> Result<Value, E> {
        let id = if body.i("user_id") > 0 { body.i("user_id") } else { self.id };
        let u = self.user(app, id)?;
        if u.b("helper") { return Err(bad("This account only helps others. Give it a plan first.")) }
        Ok(u)
    }
    /// Load a row with a user_id column, hiding rows of other accounts.
    pub fn own(&self, app: &S, table: &'static str, id: i64) -> Result<Value, E> {
        if let Some(h) = &self.help {
            let shared = match table { "domains" => id == h.site, "databases" => h.may("databases") && h.dbs.contains(&id), _ => false };
            if !shared { return Err(not_found("Not found")) }
        }
        app.db.row(&format!("SELECT t.*, u.username AS owner FROM {table} t JOIN users u ON u.id=t.user_id WHERE t.id=? AND {}", self.scope("t.user_id")), [id])?.ok_or_else(|| not_found("Not found"))
    }
    /// Load a row that belongs to a domain.
    pub fn own_via_domain(&self, app: &S, table: &'static str, id: i64) -> Result<Value, E> {
        app.db.row(&format!("SELECT t.*, d.name AS domain, d.user_id, u.username AS owner FROM {table} t JOIN domains d ON d.id=t.domain_id JOIN users u ON u.id=d.user_id WHERE t.id=? AND {}", self.scope("d.user_id")), [id])?
            .filter(|r| self.help.as_ref().is_none_or(|h| r.i("domain_id") == h.site && h.may(match table { "mailboxes" | "mail_aliases" => "email", "dns_records" => "dns", _ => "settings" })))
            .ok_or_else(|| not_found("Not found"))
    }
    /// Of a list, what is shared with somebody who was invited. `key` names the website of a row.
    pub fn shared(&self, rows: Vec<Value>, key: &str) -> Vec<Value> {
        match &self.help { Some(h) => rows.into_iter().filter(|r| r.i(key) == h.site).collect(), None => rows }
    }
}

const COUNTS: &[(&str, &str, &str)] = &[
    ("domains", "max_domains", "SELECT COUNT(*) FROM domains WHERE kind<>'subdomain' AND user_id"),
    ("subdomains", "max_subdomains", "SELECT COUNT(*) FROM domains WHERE kind='subdomain' AND user_id"),
    ("databases", "max_databases", "SELECT COUNT(*) FROM databases WHERE user_id"),
    ("mailboxes", "max_mailboxes", "SELECT COUNT(*) FROM mailboxes m JOIN domains d ON d.id=m.domain_id WHERE d.user_id"),
    ("ftp", "max_ftp", "SELECT COUNT(*) FROM ftp_accounts WHERE user_id"),
    ("cron", "max_cron", "SELECT COUNT(*) FROM cron_jobs WHERE user_id"),
    ("apps", "max_apps", "SELECT COUNT(*) FROM apps WHERE user_id"),
];

/// Refuse when one more `what` would break the owner's plan, or the plan of their reseller.
pub fn check_limit(app: &S, uid: i64, what: &str) -> Result<(), E> {
    let (_, col, sql) = COUNTS.iter().find(|c| c.0 == what).expect("known limit");
    let u = app.db.row(&format!("SELECT u.role,u.parent_id,p.{col} AS lim FROM users u LEFT JOIN plans p ON p.id=u.plan_id WHERE u.id=?"), [uid])?.ok_or_else(|| not_found("Account not found"))?;
    if u["role"] == "admin" { return Ok(()) }
    let used = app.db.int(&format!("{sql}=?"), [uid])?;
    let lim = u.i("lim");
    if lim >= 0 && used >= lim { return Err(forbidden(format!("Plan limit reached: {used} of {lim} {what} in use"))) }
    let boss = if u["role"] == "reseller" { uid } else { u.i("parent_id") };
    let r = app.db.row(&format!("SELECT u.role,p.{col} AS lim FROM users u LEFT JOIN plans p ON p.id=u.plan_id WHERE u.id=?"), [boss])?;
    if let Some(r) = r.filter(|r| r["role"] == "reseller" && r.i("lim") >= 0) {
        let used = app.db.int(&format!("{sql} IN (SELECT id FROM users WHERE id=?1 OR parent_id=?1)"), [boss])?;
        if used >= r.i("lim") { return Err(forbidden(format!("The reseller plan is full: {used} of {} {what} in use", r.i("lim")))) }
    }
    Ok(())
}

/// Running own programs is a privilege. The plan decides, unless the account has a setting of its
/// own (1 yes, -1 no). Customers of a reseller also need the reseller to have it.
pub fn apps_allowed(app: &S, uid: i64) -> bool {
    let q = "SELECT u.role,u.parent_id,u.apps_access,p.allow_apps FROM users u LEFT JOIN plans p ON p.id=u.plan_id WHERE u.id=?";
    let Ok(Some(u)) = app.db.row(q, [uid]) else { return false };
    let may = |u: &Value| match u.i("apps_access") { -1 => false, 1 => true, _ => u.b("allow_apps") };
    if u["role"] == "admin" { return true }
    if !may(&u) { return false }
    match app.db.row(q, [u.i("parent_id")]) { Ok(Some(p)) if p["role"] == "reseller" => may(&p), _ => true }
}

pub fn usage_summary(app: &S, uid: i64) -> Result<Value, E> {
    let p = app.db.row("SELECT p.*,u.role FROM users u LEFT JOIN plans p ON p.id=u.plan_id WHERE u.id=?", [uid])?.unwrap_or(Value::Null);
    let unlimited = p["role"] == "admin";
    let lim = |k: &str| if unlimited { -1 } else { p.i(k) };
    let mut out = serde_json::Map::new();
    for (n, col, sql) in COUNTS {
        out.insert(n.to_string(), json!({"used": app.db.int(&format!("{sql}=?"), [uid])?, "limit": lim(col)}));
    }
    let month = chrono::Utc::now().format("%Y-%m").to_string();
    let bw = app.db.int("SELECT SUM(bytes) FROM traffic t JOIN domains d ON d.id=t.domain_id WHERE d.user_id=? AND day LIKE ?||'%'", rusqlite::params![uid, month])?;
    let mb = |k: &str| match lim(k) { -1 => -1, n => n * 1_048_576 };
    out.insert("disk".into(), json!({"used": app.used(uid), "limit": mb("disk_mb")}));
    out.insert("bandwidth".into(), json!({"used": bw, "limit": mb("bandwidth_mb")}));
    if p["role"] == "reseller" {
        out.insert("users".into(), json!({"used": app.db.int("SELECT COUNT(*) FROM users WHERE parent_id=?", [uid])?, "limit": lim("max_users")}));
    }
    Ok(Value::Object(out))
}

pub fn valid_username(u: &str) -> Result<(), E> {
    let good = (3..=16).contains(&u.len()) && u.as_bytes()[0].is_ascii_lowercase() && u.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    if !good || !crate::paths::portable(u) { return Err(bad("Usernames use 3 to 16 lowercase letters or digits and start with a letter")) }
    Ok(())
}
/// Name and email of an account. The address may be left out.
pub fn valid_person(name: &str, email: &str) -> Result<(), E> {
    if name.chars().count() > 100 || name.chars().any(|c| c.is_control()) { return Err(bad("The name can have 100 characters")) }
    if !email.is_empty() && !crate::services::mail::valid_address(email) { return Err(bad("Enter a full email address")) }
    Ok(())
}
pub fn valid_password(p: &str) -> Result<(), E> {
    let least = options::PASSWORD_MIN.get();
    if (p.chars().count() as i64) < least || p.len() > 200 || p.chars().any(|c| c.is_control()) { return Err(bad(format!("Passwords need at least {least} characters"))) }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn help(rights: &[&str]) -> Help { Help { id: 1, site: 5, name: "a.com".into(), rights: rights.iter().map(|r| r.to_string()).collect(), dbs: vec![9], folder: "domains/a.com".into() } }
    #[test]
    fn helpers_get_what_was_ticked() {
        let (g, p, d) = (Method::GET, Method::POST, Method::DELETE);
        let f = help(&["files"]);
        for (m, x) in [(&g, "/files"), (&p, "/files/save"), (&g, "/domains"), (&g, "/domains/5"), (&g, "/domains/5/logs"), (&g, "/me"), (&p, "/login-back")] { assert!(f.allows(m, x), "{x}") }
        for (m, x) in [(&g, "/domains/6"), (&g, "/domains/6/logs"), (&Method::PUT, "/domains/5"), (&d, "/domains/5"), (&g, "/mailboxes"), (&g, "/databases"), (&g, "/databases/9/schema"), (&g, "/backups"), (&p, "/backups"), (&g, "/apps"), (&g, "/cron"),
            (&g, "/ftp"), (&p, "/commands"), (&g, "/me/tokens"), (&p, "/me/password"), (&Method::PUT, "/me"), (&g, "/helpers"), (&p, "/helpers"), (&p, "/ai"), (&g, "/users"), (&p, "/domains/5/wordpress"), (&g, "/search"), (&g, "/domains/5/dns"), (&g, "/domains/%35"), (&g, "//files"), (&g, "/notes")] { assert!(!f.allows(m, x), "{x}") }
        let all = help(RIGHTS);
        for (m, x) in [(&Method::PUT, "/domains/5"), (&g, "/databases/9/schema"), (&g, "/mailboxes/3/messages"), (&p, "/domains/5/dns"), (&p, "/domains/5/laravel")] { assert!(all.allows(m, x), "{x}") }
        for (m, x) in [(&d, "/domains/5"), (&d, "/databases/9"), (&g, "/databases/8/schema"), (&p, "/databases"), (&p, "/databases/9/users"), (&p, "/domains"), (&g, "/backups"), (&p, "/deploys/1/run"), (&g, "/dashboard")] { assert!(!all.allows(m, x), "{x}") }
    }
    #[test]
    fn helper_accounts_have_no_hosting() {
        for x in ["/me", "/me/password", "/help", "/help/4/open", "/notes", "/announcements/now", "/logout"] { assert!(helper_page(x), "{x}") }
        for x in ["/domains", "/files", "/me/tokens", "/me/tokens/4", "/helpers", "/ai/answer", "/announcements", "/dashboard", "/notes/send", "/tickets"] { assert!(!helper_page(x), "{x}") }
    }
}
