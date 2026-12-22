//! Connections of an AI to an account: the page in the panel, and the OAuth 2.1 sign-in that programs
//! such as Claude and ChatGPT use. What a connected AI can do is in mcp.rs.
use crate::{auth::{self, Ctx}, db::J, error::*, secret, services::brand, state::S};
use axum::{body::Bytes, extract::{Path, RawQuery, State}, http::{header, HeaderMap, StatusCode, Uri}, response::{IntoResponse, Response}, Extension, Json};
use base64::Engine;
use rusqlite::params;
use serde_json::{json, Value};
use sha2::Digest;
use std::{collections::HashMap, time::Instant};

const HOUR: i64 = 3600;
/// A connection that nobody has used for this long ends.
const IDLE: i64 = 90 * 24 * HOUR;
const MOST: i64 = 30;
/// Programs on a computer or phone that receive the answer under an address of their own.
const PROGRAMS: &[&str] = &["cursor", "vscode", "vscode-insiders", "windsurf", "zed", "claude"];
const SCOPES: &str = "panel.read panel.write";

fn now() -> i64 { chrono::Utc::now().timestamp() }
fn text(s: &str, most: usize) -> String { s.chars().filter(|c| !c.is_control()).take(most).collect::<String>().trim().to_string() }

/// The address this request came to, such as https://panel.example.com.
pub fn base(h: &HeaderMap, uri: &Uri, https: bool) -> String {
    let host = uri.authority().map(|a| a.as_str()).or_else(|| h.get(header::HOST).and_then(|v| v.to_str().ok())).unwrap_or("localhost");
    let host: String = host.chars().filter(|c| c.is_ascii_alphanumeric() || ".-:[]".contains(*c)).collect();
    format!("http{}://{}", if https { "s" } else { "" }, host.to_lowercase())
}
type Tls = Option<Extension<auth::Https>>;

// ---- What programs read to find their way ----
pub async fn resource(https: Tls, uri: Uri, h: HeaderMap) -> Json<Value> {
    let b = base(&h, &uri, https.is_some());
    Json(json!({"resource": format!("{b}/mcp"), "authorization_servers": [b], "scopes_supported": SCOPES.split(' ').collect::<Vec<_>>(), "bearer_methods_supported": ["header"]}))
}
pub async fn server(https: Tls, uri: Uri, h: HeaderMap) -> Json<Value> {
    let b = base(&h, &uri, https.is_some());
    Json(json!({
        "issuer": b, "authorization_endpoint": format!("{b}/oauth/authorize"), "token_endpoint": format!("{b}/oauth/token"), "registration_endpoint": format!("{b}/oauth/register"),
        "response_types_supported": ["code"], "grant_types_supported": ["authorization_code", "refresh_token"], "token_endpoint_auth_methods_supported": ["none"],
        "code_challenge_methods_supported": ["S256"], "scopes_supported": SCOPES.split(' ').collect::<Vec<_>>(), "authorization_response_iss_parameter_supported": true,
    }))
}

fn wrong(code: &str, why: &str) -> Response { (StatusCode::BAD_REQUEST, Json(json!({"error": code, "error_description": why}))).into_response() }

/// Split an address into its scheme, host with port, and the rest.
fn parts(u: &str) -> Option<(String, String, &str)> {
    let (scheme, rest) = u.split_once("://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    Some((scheme.to_lowercase(), rest[..end].to_lowercase(), &rest[end..]))
}
fn local(host: &str) -> Option<&'static str> {
    let name = if host.starts_with('[') { host.split_inclusive(']').next()? } else { host.split(':').next()? };
    ["localhost", "127.0.0.1", "[::1]"].into_iter().find(|n| *n == name)
}
/// Where an answer may be sent: a website with HTTPS, this person's own computer, or a known program.
fn good_target(u: &str) -> bool {
    if u.len() > 500 || !u.bytes().all(|b| b.is_ascii_graphic() && !b"\"'<>\\`".contains(&b)) || u.contains('#') { return false }
    let Some((scheme, host, _)) = parts(u) else { return false };
    if host.is_empty() || host.contains('@') { return false }
    match scheme.as_str() { "https" => true, "http" => local(&host).is_some(), s => PROGRAMS.contains(&s) }
}
/// The address has to be one that was registered. Only the port on one's own computer may differ.
fn same_target(a: &str, b: &str) -> bool {
    if a == b { return true }
    let (Some(x), Some(y)) = (parts(a), parts(b)) else { return false };
    x.0 == "http" && y.0 == "http" && local(&x.1).is_some() && local(&x.1) == local(&y.1) && x.2 == y.2
}

/// A program introduces itself. Nothing is stored: its sealed details are its own client id.
pub async fn register(State(app): State<S>, body: Bytes) -> Response {
    let Ok(b) = serde_json::from_slice::<Value>(&body) else { return wrong("invalid_client_metadata", "JSON is expected") };
    let to: Vec<String> = b["redirect_uris"].as_array().into_iter().flatten().filter_map(|u| u.as_str().map(String::from)).collect();
    if to.is_empty() || to.len() > 10 || !to.iter().all(|u| good_target(u)) { return wrong("invalid_redirect_uri", "One to ten HTTPS or loopback addresses are expected") }
    let name = match text(&b.s("client_name"), 60) { n if n.is_empty() => "AI".to_string(), n => n };
    let id = format!("mcp_{}", app.vault.seal(&json!({"mcp": 1, "name": name, "to": to}).to_string()).replace('+', "-").replace('/', "_").replace('=', "."));
    (StatusCode::CREATED, Json(json!({"client_id": id, "client_id_issued_at": now(), "client_name": name, "redirect_uris": to, "token_endpoint_auth_method": "none", "grant_types": ["authorization_code", "refresh_token"], "response_types": ["code"]}))).into_response()
}
fn client(app: &S, id: &str) -> Option<Value> {
    let v: Value = serde_json::from_str(&app.vault.unseal(&id.strip_prefix("mcp_")?.replace('-', "+").replace('_', "/").replace('.', "="))).ok()?;
    (v["mcp"] == 1).then_some(v)
}

/// The browser of the person arrives here. The question itself is a page of the panel, after signing in.
pub async fn authorize(RawQuery(q): RawQuery) -> Response {
    let q = percent_encoding::utf8_percent_encode(q.as_deref().unwrap_or(""), percent_encoding::NON_ALPHANUMERIC).to_string();
    (StatusCode::SEE_OTHER, [(header::LOCATION, format!("/#/connect/{q}"))]).into_response()
}

fn pairs(q: &str) -> HashMap<String, String> {
    reqwest::Url::parse(&format!("http://x/?{q}")).map(|u| u.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect()).unwrap_or_default()
}
struct Asked { q: HashMap<String, String>, name: String, to: String, host: String }
/// Check a request before anything is shown. A bad one is never sent back to the address it names.
fn asked(app: &S, ctx: &Ctx, base: &str, query: &str) -> Result<Asked, E> {
    ctx.in_person()?;
    if !auth::ai_allowed(app, ctx.id) { return Err(forbidden("AI connections are turned off for this account")) }
    let q = pairs(query);
    let get = |k: &str| q.get(k).cloned().unwrap_or_default();
    let c = client(app, &get("client_id")).ok_or_else(|| bad("This program is not known here. Remove the connection in your AI and add it again."))?;
    let to = get("redirect_uri");
    if !good_target(&to) || !c["to"].as_array().into_iter().flatten().any(|u| u.as_str().is_some_and(|u| same_target(u, &to))) { return Err(bad("The program asks for an answer at an address it did not register")) }
    if get("response_type") != "code" || get("code_challenge_method") != "S256" || get("code_challenge").len() != 43 { return Err(bad("The program did not send a complete request")) }
    let want = get("resource");
    if !want.is_empty() && ![format!("{base}/mcp"), base.to_string()].contains(&want.trim_end_matches('/').to_lowercase()) { return Err(bad("The program asks for access to a different server")) }
    let (scheme, host, _) = parts(&to).ok_or_else(|| bad("The program did not send a complete request"))?;
    let host = if local(&host).is_some() { String::new() } else if scheme == "https" { host } else { scheme };
    Ok(Asked { name: c.s("name"), to, host, q })
}
pub async fn ask(State(app): State<S>, ctx: Ctx, https: Tls, uri: Uri, h: HeaderMap, Json(b): Json<Value>) -> R {
    let a = asked(&app, &ctx, &base(&h, &uri, https.is_some()), &b.s("query"))?;
    let known = ["claude.ai", "claude.com", "chatgpt.com"].contains(&a.host.as_str()) || PROGRAMS.contains(&a.host.as_str());
    let write = a.q.get("scope").is_none_or(|s| s.is_empty() || s.contains("panel.write"));
    Ok(Json(json!({"name": a.name, "host": a.host, "known": known, "write": write})))
}
pub async fn answer(State(app): State<S>, ctx: Ctx, https: Tls, uri: Uri, h: HeaderMap, Json(b): Json<Value>) -> R {
    let base = base(&h, &uri, https.is_some());
    let a = asked(&app, &ctx, &base, &b.s("query"))?;
    let mut add = vec![("iss", base)];
    if let Some(s) = a.q.get("state") { add.push(("state", s.clone())) }
    if b.b("yes") {
        room(&app, ctx.id)?;
        let code = secret::random(43);
        let mut m = app.ai_codes.lock().unwrap();
        m.retain(|_, (t, _)| t.elapsed().as_secs() < 300);
        m.insert(secret::sha256(&code), (Instant::now(), json!({"uid": ctx.id, "name": a.name, "host": a.host, "client": secret::sha256(&a.q["client_id"]), "to": a.to, "proof": a.q["code_challenge"], "level": level(&b)})));
        add.push(("code", code));
    } else {
        add.push(("error", "access_denied".into()));
    }
    let q: Vec<String> = add.iter().map(|(k, v)| format!("{k}={}", percent_encoding::utf8_percent_encode(v, percent_encoding::NON_ALPHANUMERIC))).collect();
    Ok(Json(json!({"to": format!("{}{}{}", a.to, if a.to.contains('?') { "&" } else { "?" }, q.join("&"))})))
}
fn level(b: &Value) -> &'static str { if b["level"] == "write" { "write" } else { "read" } }
fn room(app: &S, uid: i64) -> Result<(), E> {
    app.db.exec("DELETE FROM ai_links WHERE until>0 AND until<?", [now()])?;
    if app.db.int("SELECT COUNT(*) FROM ai_links WHERE user_id=?", [uid])? >= MOST { return Err(bad(format!("An account can have {MOST} AI connections"))) }
    Ok(())
}

/// A program fetches its key, or a new one before the old one ends.
pub async fn token(State(app): State<S>, body: Bytes) -> Response {
    let q = pairs(&String::from_utf8_lossy(&body));
    let get = |k: &str| q.get(k).cloned().unwrap_or_default();
    let usable = |u: i64| app.account_active(u) && auth::ai_allowed(&app, u);
    let (key, again) = (format!("sora_ai_{}", secret::random(40)), format!("sora_air_{}", secret::random(40)));
    let (t, r, me) = (secret::sha256(&key), secret::sha256(&again), secret::sha256(get("client_id")));
    let done = match get("grant_type").as_str() {
        "authorization_code" => {
            // Taken out at once, so a code works a single time.
            let c = app.ai_codes.lock().unwrap().remove(&secret::sha256(get("code")));
            let Some((_, c)) = c.filter(|(t, _)| t.elapsed().as_secs() < 300) else { return wrong("invalid_grant", "This code has ended") };
            let proof = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(sha2::Sha256::digest(get("code_verifier")));
            if c.s("client") != me || c.s("to") != get("redirect_uri") || c.s("proof") != proof || !usable(c.i("uid")) { return wrong("invalid_grant", "This code belongs to another request") }
            let r = app.db.exec("INSERT INTO ai_links(user_id,name,host,client,level,token,expires,refresh,until) VALUES(?,?,?,?,?,?,?,?,?)",
                params![c.i("uid"), c.s("name"), c.s("host"), me, c.s("level"), t, now() + HOUR, r, now() + IDLE]);
            let who = app.db.row("SELECT username FROM users WHERE id=?", [c.i("uid")]).ok().flatten().map(|u| u.s("username")).unwrap_or_default();
            app.audit(&who, "ai.connect", &c.s("name"), "");
            r.map(|_| c.s("level"))
        }
        "refresh_token" => {
            let old = secret::sha256(get("refresh_token"));
            let l = app.db.row("SELECT * FROM ai_links WHERE client=?1 AND client<>'' AND (refresh=?2 OR before=?2) AND until>?3", params![me, old, now()]).ok().flatten();
            let Some(l) = l.filter(|l| usable(l.i("user_id"))) else { return wrong("invalid_grant", "This connection has ended") };
            if l.s("refresh") != old && now() - l.i("turned") > 120 {
                // An old key that turns up again may have been stolen, so the whole connection ends.
                let _ = app.db.exec("DELETE FROM ai_links WHERE id=?", [l.i("id")]);
                app.audit("system", "ai.reused", &l.s("name"), "");
                return wrong("invalid_grant", "This connection has ended");
            }
            app.db.exec("UPDATE ai_links SET token=?,expires=?,refresh=?,before=?,turned=?,until=? WHERE id=?", params![t, now() + HOUR, r, old, now(), now() + IDLE, l.i("id")]).map(|_| l.s("level"))
        }
        _ => return wrong("unsupported_grant_type", "Use authorization_code or refresh_token"),
    };
    match done {
        Ok(l) => Json(json!({"access_token": key, "token_type": "Bearer", "expires_in": HOUR, "refresh_token": again, "scope": if l == "write" { SCOPES } else { "panel.read" }})).into_response(),
        Err(e) => E::from(e).into_response(),
    }
}

/// The account and connection behind a key.
pub fn link(app: &S, h: &HeaderMap) -> Option<Value> {
    let key = h.get(header::AUTHORIZATION)?.to_str().ok()?.strip_prefix("Bearer ")?.trim();
    let l = app.db.row("SELECT l.*,u.username FROM ai_links l JOIN users u ON u.id=l.user_id WHERE l.token=? AND l.expires>?", params![secret::sha256(key), now()]).ok()??;
    (app.account_active(l.i("user_id")) && auth::ai_allowed(app, l.i("user_id"))).then_some(l)
}

// ---- The page in the panel ----
pub async fn list(State(app): State<S>, ctx: Ctx, https: Tls, uri: Uri, h: HeaderMap) -> R {
    app.db.exec("DELETE FROM ai_links WHERE until>0 AND until<?", [now()])?;
    let links = app.db.rows("SELECT id,name,host,level,client<>'' AS signed_in,CASE WHEN client='' THEN expires ELSE 0 END AS ends,calls,used_at,created_at FROM ai_links WHERE user_id=? ORDER BY id DESC", [ctx.id])?;
    let done = app.db.rows("SELECT at,actor,detail FROM audit WHERE action='ai.tool' AND actor LIKE ?||' with AI (%' ORDER BY id DESC LIMIT 200", [&ctx.username])?;
    let who = access(&app);
    Ok(Json(json!({"allowed": auth::ai_allowed(&app, ctx.id), "access": who, "address": format!("{}/mcp", base(&h, &uri, https.is_some())), "brand": brand::name_for(&app, ctx.id), "links": links, "done": done, "tools": super::mcp::summary()})))
}
/// A key for programs that cannot sign in by themselves.
pub async fn create_key(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    ctx.in_person()?;
    if !auth::ai_allowed(&app, ctx.id) { return Err(forbidden("AI connections are turned off for this account")) }
    let name = text(&b.s("name"), 60);
    if name.is_empty() { return Err(bad("Give the connection a name")) }
    room(&app, ctx.id)?;
    let key = format!("sora_ai_{}", secret::random(40));
    let ends = now() + b.i("days").clamp(1, 365) * 24 * HOUR;
    app.db.exec("INSERT INTO ai_links(user_id,name,level,token,expires,until) VALUES(?,?,?,?,?,?)", params![ctx.id, name, level(&b), secret::sha256(&key), ends, ends])?;
    ctx.log(&app, "ai.connect", name);
    Ok(Json(json!({"key": key})))
}
pub async fn change(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    ctx.in_person()?;
    if app.db.exec("UPDATE ai_links SET level=? WHERE id=? AND user_id=?", params![level(&b), id, ctx.id])? == 0 { return Err(not_found("Not found")) }
    ctx.log(&app, "ai.change", level(&b));
    ok()
}
pub async fn remove(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    ctx.in_person()?;
    let l = app.db.row("SELECT name FROM ai_links WHERE id=? AND user_id=?", [id, ctx.id])?.ok_or_else(|| not_found("Not found"))?;
    app.db.exec("DELETE FROM ai_links WHERE id=?", [id])?;
    ctx.log(&app, "ai.disconnect", l.s("name"));
    ok()
}
/// Who may connect an AI.
pub fn access(app: &S) -> String { match app.db.setting("ai_access") { s if s.is_empty() => "all".into(), s => s } }
pub async fn settings(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    ctx.admin()?;
    ctx.in_person()?;
    let v = b.s("access");
    if !["all", "staff", "off"].contains(&v.as_str()) { return Err(bad("Choose who may connect an AI")) }
    app.db.set_setting("ai_access", &v)?;
    ctx.log(&app, "ai.settings", v);
    ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn targets() {
        for u in ["https://claude.ai/api/mcp/auth_callback", "http://localhost:3118/callback", "http://127.0.0.1/cb", "http://[::1]:9/cb", "cursor://anysphere.cursor-mcp/oauth/callback"] { assert!(good_target(u), "{u}") }
        for u in ["javascript:alert(1)", "javascript://x/%0aalert(1)", "data://x/y", "http://evil.example/cb", "http://localhost@evil.example/", "http://localhost.evil.example/", "https://", "https://a/#x", "file:///etc/passwd", "https://a/\"x"] { assert!(!good_target(u), "{u}") }
        assert!(same_target("http://localhost/callback", "http://localhost:3118/callback"));
        assert!(!same_target("http://localhost/callback", "http://127.0.0.1:3118/callback"));
        assert!(!same_target("http://localhost/callback", "http://localhost:1/other"));
        assert!(!same_target("https://claude.ai/cb", "https://claude.ai:444/cb"));
    }
}
