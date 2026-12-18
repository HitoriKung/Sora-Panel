//! The first visit: create the administrator and install what websites need.
use crate::{auth::{self, Ctx}, db::J, error::*, secret, services::{components, guard, mysql, php, web}, state::S};
use axum::{extract::{ConnectInfo, State}, http::{header, HeaderMap}, response::Response, Extension, Json};
use rusqlite::params;
use serde_json::{json, Value};
use std::net::SocketAddr;

fn needed(app: &S) -> bool { app.db.int("SELECT COUNT(*) FROM users", []).unwrap_or(1) == 0 }
pub fn code_file(app: &S) -> std::path::PathBuf { app.cfg.data_dir.join("setup-code.txt") }

/// On this computer no code is asked. The address must be a local name as well, so that a website
/// in the same browser cannot reach the setup through a trick with its own DNS.
fn local(peer: &SocketAddr, h: &HeaderMap) -> bool {
    let host = h.get(header::HOST).and_then(|v| v.to_str().ok()).map(web::host_only).unwrap_or_default();
    peer.ip().to_canonical().is_loopback() && ["localhost", "127.0.0.1", "[::1]"].contains(&host.as_str())
}

pub async fn status(State(app): State<S>, ConnectInfo(peer): ConnectInfo<SocketAddr>, h: HeaderMap) -> R {
    if !needed(&app) { return Ok(Json(json!({"needed": false}))) }
    Ok(Json(json!({
        "needed": true, "linux": cfg!(unix), "code": !local(&peer, &h), "runtime": components::runtime_ok(), "versions": components::available(&app).await,
        "have": {"php": php::versions(&app), "mariadb": mysql::installed(&app), "phpmyadmin": crate::services::pma::installed(&app)},
    })))
}

pub async fn run(State(app): State<S>, ConnectInfo(peer): ConnectInfo<SocketAddr>, https: Option<Extension<auth::Https>>, h: HeaderMap, Json(b): Json<Value>) -> Result<Response, E> {
    if !h.contains_key("x-sora") { return Err(forbidden("Missing X-Sora header")) }
    if !needed(&app) { return Err(forbidden("This panel is already set up")) }
    let ip = peer.ip().to_canonical().to_string();
    if !local(&peer, &h) {
        let key = format!("setup:{}", guard::net_of(&ip));
        if app.throttled(&key) { return Err(forbidden("Too many failed attempts. Try again in 15 minutes.")) }
        let code = std::fs::read_to_string(code_file(&app)).unwrap_or_default();
        if code.trim().is_empty() || secret::sha256(code.trim()) != secret::sha256(b.s("code")) {
            app.failed(&key);
            guard::wrong(&app, &ip);
            return Err(bad("The setup code is wrong. It is in the file setup-code.txt in the data folder on the server."));
        }
    }
    let name = b.s("username").to_lowercase();
    auth::valid_username(&name)?;
    let pass = b["password"].as_str().unwrap_or("");
    auth::valid_password(pass)?;
    let host = b.s("hostname").to_lowercase();
    if !host.is_empty() && !crate::services::dns::valid_name(&host) { return Err(bad("The server name is not valid")) }
    let brand = b.s("panel_name").chars().filter(|c| !c.is_control()).take(40).collect::<String>();
    let mut parts = vec![];
    for c in b["components"].as_array().into_iter().flatten().filter_map(|c| c.as_str()) {
        if !components::known(c) { return Err(bad("Unknown component")) }
        parts.push(c.to_string());
    }
    let prefs = super::session::clean_prefs(&b["prefs"]);
    // The condition inside the statement decides between two people who press the button together.
    let made = app.db.exec("INSERT INTO users(username,name,email,password,role,api_access,prefs) SELECT ?,?,?,?,'admin',1,? WHERE NOT EXISTS(SELECT 1 FROM users)",
        params![name, b.s("name"), b.s("email"), secret::hash_password(pass), prefs.to_string()])?;
    if made == 0 { return Err(forbidden("This panel is already set up")) }
    let id = app.db.int("SELECT id FROM users WHERE username=?", [&name])?;
    plans(&app, id)?;
    for (k, v) in [("backup_keep", "5"), ("hostname", host.as_str()), ("drive_keep", "14")] { app.db.set_setting(k, v)?; }
    if !brand.is_empty() { app.db.exec("INSERT INTO brands(user_id,name) VALUES(?,?)", params![id, brand])?; }
    super::brand::follow_hostname(&app, "")?;
    crate::os::home(&app, id, &name)?;
    let _ = std::fs::remove_file(code_file(&app));
    app.audit(&name, "setup", "", &ip);
    for p in &parts { app.job(p, "running", 0, "Waiting"); }
    for p in parts { components::spawn_install(&app, p); }
    let agent = h.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("").chars().take(200).collect::<String>();
    super::session::signed_in(&app, id, &ip, &agent, https.is_some())
}

fn plans(app: &S, owner: i64) -> Result<(), E> {
    for (n, disk, bw, d, s, dbs, m, f, c, u, cpu, ram) in [
        ("Starter", 1024, 20480, 1, 5, 1, 5, 2, 2, 0, 25, 1024),
        ("Business", 10240, 204800, 10, 50, 10, 50, 10, 10, 0, 50, 2048),
        ("Reseller", 102400, 1048576, 100, 500, 100, 500, 100, 100, 50, 75, 6144),
    ] {
        app.db.exec(
            "INSERT INTO plans(owner_id,name,disk_mb,bandwidth_mb,max_domains,max_subdomains,max_databases,max_mailboxes,max_ftp,max_cron,max_users,cpu_pct,ram_mb) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?)",
            params![owner, n, disk, bw, d, s, dbs, m, f, c, u, cpu, ram],
        )?;
    }
    Ok(())
}

/// Progress of every running installation.
pub async fn jobs(State(app): State<S>, ctx: Ctx) -> R {
    ctx.admin()?;
    Ok(Json(app.jobs_json()))
}
