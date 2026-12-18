//! phpMyAdmin on a port of its own, so its pages are a different origin than the panel.
//! The panel hands out a one-time link; from then on a cookie limited to /db-<id>/ selects the
//! database login, which goes to PHP with each request and never to the browser.
use super::web;
use crate::{auth::{self, Ctx}, db::J, paths, secret, state::S};
use axum::{body::Body, http::{header, HeaderValue, Method, Request, Response}};
use hyper::body::Incoming;
use serde_json::{json, Value};
use std::{net::SocketAddr, path::PathBuf, time::{Duration, Instant}};
use tokio::{net::TcpListener, task::JoinHandle};

/// Starts with the panel's cookie name, so hosted websites and PHP never receive it.
const COOKIE: &str = "sora_session_pma";
const LINK_LIFE: Duration = Duration::from_secs(60);
const IDLE: Duration = Duration::from_secs(8 * 3600);

#[derive(Clone)]
pub struct Ticket { ctx: Ctx, database: i64, link: bool, used: Instant }

pub fn root(app: &S) -> PathBuf { app.cfg.runtime().join("phpmyadmin") }
pub fn installed(app: &S) -> bool { root(app).join("index.php").exists() }

const CONFIG: &str = r#"<?php
// Written by SORA PANEL each time phpMyAdmin starts. The login comes from the panel.
$cfg['Servers'][1] = [
    'auth_type' => 'config',
    'host' => $_SERVER['SORA_DB_HOST'] ?? '',
    'port' => $_SERVER['SORA_DB_PORT'] ?? '',
    'user' => $_SERVER['SORA_DB_USER'] ?? '',
    'password' => $_SERVER['SORA_DB_PASS'] ?? '',
    'only_db' => str_replace('_', '\\_', $_SERVER['SORA_DB_NAME'] ?? ''),
    'compress' => false,
    'AllowNoPassword' => false,
];
$cfg['AllowArbitraryServer'] = false;
$cfg['ShowCreateDb'] = false;
$cfg['ShowChgPassword'] = false;
$cfg['ShowServerInfo'] = false;
$cfg['ShowPhpInfo'] = false;
$cfg['VersionCheck'] = false;
$cfg['SendErrorReports'] = 'never';
$cfg['PmaNoRelation_DisableWarning'] = true;
$cfg['UploadDir'] = '';
$cfg['SaveDir'] = '';
$cfg['TempDir'] = __DIR__ . '/tmp';
$cfg['ExecTimeLimit'] = 300;
$cfg['LoginCookieValidity'] = 28800;
"#;

pub async fn start(app: &S) -> anyhow::Result<Vec<JoinHandle<()>>> {
    anyhow::ensure!(installed(app), "phpMyAdmin is not installed");
    std::fs::write(root(app).join("config.inc.php"), CONFIG)?;
    #[cfg(unix)]
    crate::os::publish(&root(app))?;
    let tmp = root(app).join("tmp");
    std::fs::create_dir_all(&tmp)?;
    crate::os::own(&tmp, 0)?;
    let port = app.cfg.pma_port;
    let l = TcpListener::bind((app.cfg.bind.as_str(), port)).await.map_err(|e| anyhow::anyhow!("port {port}: {e}"))?;
    let tls = if app.cfg.panel_tls { Some(super::tls::acceptor(app)?) } else { None };
    let a = app.clone();
    Ok(vec![tokio::spawn(web::accept_loop(app.clone(), l, tls, move |req, peer, secure| serve(a.clone(), req, peer, secure)))])
}

fn issue(app: &S, t: Ticket) -> String {
    let id = secret::random(40);
    let mut m = app.pma.lock().unwrap();
    m.retain(|_, t| t.used.elapsed() < if t.link { LINK_LIFE } else { IDLE });
    m.insert(id.clone(), t);
    id
}
/// A link that works once, within a minute.
pub fn link(app: &S, ctx: &Ctx, database: i64) -> String {
    let t = issue(app, Ticket { ctx: ctx.clone(), database, link: true, used: Instant::now() });
    format!("/db-{database}/open?t={t}")
}

/// Checked on every request: signing out, suspending or deleting in the panel ends access here too.
fn database(app: &S, t: &Ticket) -> Option<Value> {
    if !auth::alive(app, &t.ctx) { return None }
    t.ctx.own(app, "databases", t.database).ok()
}

fn closed() -> Response<Body> {
    web::page(403, "Open phpMyAdmin from the panel", "This page has no database session, or it has ended. Choose a database in SORA PANEL and press phpMyAdmin.")
}

async fn serve(app: S, req: Request<Incoming>, peer: SocketAddr, secure: bool) -> Response<Body> {
    let path = percent_encoding::percent_decode_str(req.uri().path()).decode_utf8_lossy().to_string();
    let Some((id, rest)) = path.strip_prefix("/db-").and_then(|p| p.split_once('/')).and_then(|(i, r)| Some((i.parse::<i64>().ok()?, r.to_string()))) else { return closed() };
    let base = format!("/db-{id}");
    if rest == "open" {
        let q = req.uri().query().and_then(|q| q.strip_prefix("t=")).unwrap_or("").to_string();
        let t = app.pma.lock().unwrap().remove(&q).filter(|t| t.link && t.database == id && t.used.elapsed() < LINK_LIFE);
        let Some(t) = t else { return closed() };
        let Some(d) = database(&app, &t) else { return closed() };
        let key = issue(&app, Ticket { link: false, used: Instant::now(), ..t });
        let flags = if secure { "; Secure" } else { "" };
        let mut r = Response::builder().status(303).header(header::CACHE_CONTROL, "no-store").header("referrer-policy", "no-referrer")
            .header(header::LOCATION, format!("{base}/index.php?route=/database/structure&db={}", d.s("name")))
            .header(header::SET_COOKIE, format!("{COOKIE}={key}; Path={base}/; HttpOnly; SameSite=Strict{flags}"));
        // A new visit never continues the phpMyAdmin session of whoever used this browser before.
        for c in ["phpMyAdmin", "phpMyAdmin_https"] { r = r.header(header::SET_COOKIE, format!("{c}=; Path={base}/; Max-Age=0; HttpOnly{flags}")) }
        return r.body(Body::empty()).unwrap();
    }
    let ticket = auth::cookie(req.headers(), COOKIE).and_then(|k| {
        let mut m = app.pma.lock().unwrap();
        let t = m.get_mut(&k).filter(|t| !t.link && t.database == id && t.used.elapsed() < IDLE)?;
        t.used = Instant::now();
        Some(t.clone())
    });
    let Some(d) = ticket.and_then(|t| database(&app, &t)) else { return closed() };
    let rest = if rest.is_empty() { "index.php".to_string() } else { rest };
    let root = root(&app);
    let Ok(file) = paths::existing(&root, &rest) else { return web::missing() };
    // Judge the real path, so short names or odd casing cannot reach config.inc.php or tmp.
    let rel = paths::rel(&root, &file).to_lowercase();
    if matches!(rel.as_str(), "index.php" | "url.php" | "js/messages.php") {
        let (host, port) = super::mysql::address(&app);
        let extra = [("HOST", host), ("PORT", port.to_string()), ("NAME", d.s("name")), ("USER", d.s("console_user")), ("PASS", app.vault.unseal(&d.s("console_pass")))]
            .into_iter().map(|(k, v)| (format!("SORA_DB_{k}"), v)).collect();
        let site = web::Site {
            id: web::PMA_ID, owner: 0, name: "phpMyAdmin".into(), home: root.clone(), docroot: root.clone(), mode: "php".into(), php_version: String::new(),
            php_settings: json!({"memory_limit": "512M", "upload_max_filesize": "256M", "post_max_size": "256M", "max_execution_time": "300", "max_input_vars": "10000"}),
            app_port: None, redirect_url: String::new(), force_https: false, rewrite: false, listing: false, suspended: false, closed: None, redirects: vec![], protected: vec![], errors: None, hotlink: None, shield: Default::default(),
        };
        let host = req.headers().get(header::HOST).and_then(|h| h.to_str().ok()).map(|h| h.to_string()).or_else(|| req.uri().authority().map(|a| a.to_string())).unwrap_or_default();
        let host = web::host_only(&host);
        let at = web::Place { port: app.cfg.pma_port, base: &base, extra };
        return web::php(&app, &site, req, web::Peer { ip: peer.ip(), secure, host: &host, user: "" }, &file, "", at).await;
    }
    let open = ["js/", "themes/", "doc/html/"].iter().any(|p| rel.starts_with(p)) || matches!(rel.as_str(), "favicon.ico" | "robots.txt");
    if !open || web::is_php(&file) || !file.is_file() || !matches!(*req.method(), Method::GET | Method::HEAD) { return web::missing() }
    let mut r = web::send(req, &file).await;
    r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=86400"));
    r
}

pub async fn remove(app: &S) -> anyhow::Result<()> {
    super::stop(app, "phpmyadmin").await;
    app.php.reset(web::PMA_ID);
    tokio::time::sleep(Duration::from_millis(500)).await;
    Ok(std::fs::remove_dir_all(root(app))?)
}
