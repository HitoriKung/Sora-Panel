use crate::{db::J, error::*, secret, state::S};
use axum::{extract::{ConnectInfo, FromRequestParts}, http::{header, request::Parts, Method, StatusCode}};
use serde_json::{json, Value};
use std::net::SocketAddr;

pub const COOKIE: &str = "sora_session";
/// Over HTTPS the name says that only this very host may set it, so a website on a neighbouring
/// subdomain cannot slip somebody a session of its own.
pub const SAFE_COOKIE: &str = "__Host-sora_session";
const IDLE: i64 = 8 * 3600;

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
}

/// Put on requests that arrived over HTTPS.
#[derive(Clone)]
pub struct Https;

/// Put on requests the panel makes to itself for an AI. Nothing from the network can set it.
#[derive(Clone)]
pub struct Inside(pub Ctx);

/// Requests a token may make per minute.
const CALLS: u32 = 120;
pub fn count_call(app: &S, token: &str) -> Result<(), E> {
    let mut m = app.api_calls.lock().unwrap();
    if m.len() > 1000 { m.retain(|_, (t, _)| t.elapsed().as_secs() < 60) }
    let e = m.entry(token.into()).or_insert((std::time::Instant::now(), 0));
    if e.0.elapsed().as_secs() >= 60 { *e = (std::time::Instant::now(), 0) }
    e.1 += 1;
    if e.1 > CALLS { return Err(E::Http(StatusCode::TOO_MANY_REQUESTS, format!("An API token can make {CALLS} requests per minute"))) }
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
    let Ok(Some(r)) = app.db.row("SELECT * FROM sessions WHERE token=? AND seen_at>?", rusqlite::params![c.session, now - IDLE]) else { return false };
    if now - r.i("seen_at") > 60 {
        let _ = app.db.exec("UPDATE sessions SET seen_at=? WHERE token=?", rusqlite::params![now, c.session]);
    }
    r.i("user_id") == c.id && app.account_active(c.real.as_ref().map(|r| r.0).unwrap_or(c.id))
}

impl FromRequestParts<S> for Ctx {
    type Rejection = E;
    async fn from_request_parts(p: &mut Parts, app: &S) -> Result<Self, E> {
        if let Some(i) = p.extensions.get::<Inside>() { return Ok(i.0.clone()) }
        let ip = p.extensions.get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip().to_canonical().to_string()).unwrap_or_default();
        let now = chrono::Utc::now().timestamp();
        let bearer = p.headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).map(|s| s.to_string());
        let (uid, real, session) = if let Some(t) = bearer {
            let h = secret::sha256(t.trim());
            let r = app.db.row("SELECT user_id,readonly FROM api_tokens WHERE token=? AND (expires_at IS NULL OR expires_at>?)", rusqlite::params![h, now])?.ok_or_else(|| deny("Invalid or expired API token"))?;
            if !api_allowed(app, r.i("user_id")) { return Err(forbidden("API access is turned off for this account")) }
            if r.b("readonly") && !matches!(p.method, Method::GET | Method::HEAD) { return Err(forbidden("This API token can only read")) }
            count_call(app, &h)?;
            app.db.exec("UPDATE api_tokens SET used_at=CURRENT_TIMESTAMP WHERE token=?", [&h])?;
            (r.i("user_id"), None, String::new())
        } else {
            let t = cookie(&p.headers, if app.cfg.panel_tls || p.extensions.get::<Https>().is_some() { SAFE_COOKIE } else { COOKIE }).ok_or_else(|| deny("Please sign in"))?;
            // A custom header cannot be sent cross-origin without CORS approval, which is never given.
            if !matches!(p.method, Method::GET | Method::HEAD) && !p.headers.contains_key("x-sora") {
                return Err(forbidden("Missing X-Sora header"));
            }
            let h = secret::sha256(t);
            let r = app.db.row("SELECT * FROM sessions WHERE token=? AND seen_at>?", rusqlite::params![h, now - IDLE])?.ok_or_else(|| deny("Your session has ended. Please sign in again."))?;
            if now - r.i("seen_at") > 60 {
                app.db.exec("UPDATE sessions SET seen_at=? WHERE token=?", rusqlite::params![now, h])?;
            }
            let real = if r.has("real_user_id") {
                let ru = app.db.row("SELECT id,username FROM users WHERE id=?", [r.i("real_user_id")])?.ok_or_else(|| deny("Please sign in"))?;
                if !app.account_active(ru.i("id")) { return Err(deny("This account is suspended")) }
                Some((ru.i("id"), ru.s("username")))
            } else { None };
            (r.i("user_id"), real, h)
        };
        let u = app.db.row("SELECT id,username,role,must_change FROM users WHERE id=?", [uid])?.ok_or_else(|| deny("Please sign in"))?;
        // Staff may still open a suspended account through "Log in as".
        if real.is_none() && !app.account_active(uid) { return Err(deny("This account is suspended")) }
        // The router has already removed "/api" here.
        if real.is_none() && u.b("must_change") && !matches!(p.uri.path(), "/me" | "/me/password" | "/logout") {
            return Err(forbidden("Set a new password first"));
        }
        // Staff can look at the panel as a customer sees it: their own things only, no staff pages.
        let as_user = p.headers.get("x-sora-view").and_then(|v| v.to_str().ok()) == Some("user");
        let role = if as_user { "user".to_string() } else { u.s("role") };
        Ok(Ctx { id: uid, username: u.s("username"), role, real, ai: String::new(), session, ip, https: p.extensions.get::<Https>().is_some() })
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
        self.user(app, id)
    }
    /// Load a row with a user_id column, hiding rows of other accounts.
    pub fn own(&self, app: &S, table: &'static str, id: i64) -> Result<Value, E> {
        app.db.row(&format!("SELECT t.*, u.username AS owner FROM {table} t JOIN users u ON u.id=t.user_id WHERE t.id=? AND {}", self.scope("t.user_id")), [id])?.ok_or_else(|| not_found("Not found"))
    }
    /// Load a row that belongs to a domain.
    pub fn own_via_domain(&self, app: &S, table: &'static str, id: i64) -> Result<Value, E> {
        app.db.row(&format!("SELECT t.*, d.name AS domain, d.user_id, u.username AS owner FROM {table} t JOIN domains d ON d.id=t.domain_id JOIN users u ON u.id=d.user_id WHERE t.id=? AND {}", self.scope("d.user_id")), [id])?.ok_or_else(|| not_found("Not found"))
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
    if p.chars().count() < 10 || p.len() > 200 || p.chars().any(|c| c.is_control()) { return Err(bad("Passwords need at least 10 characters")) }
    Ok(())
}
