//! The public web server: virtual hosts, static files, PHP, redirects and proxying to apps.
use super::{fastcgi, guard, patient::{self, Patient}, shield, tls};
use crate::{auth, db::J, os, paths, secret, state::S};
use axum::{
    body::Body,
    http::{header, HeaderMap, HeaderValue, Method, Request, Response, StatusCode, Version},
};
use base64::Engine;
use bytes::Bytes;
use hyper::body::Incoming;
use hyper_util::{
    rt::{TokioExecutor, TokioIo, TokioTimer},
    server::conn::auto::Builder,
};
use serde_json::Value;
use std::{
    collections::HashMap,
    future::Future,
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
    pin::Pin,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc,
    },
    task::{Context, Poll},
    time::Duration,
};
use tokio::{net::TcpListener, task::JoinHandle};
use tower::ServiceExt;

/// Domain ids start at 1, so 0 is free for phpMyAdmin.
pub const PMA_ID: i64 = 0;

pub struct Site {
    pub id: i64,
    pub owner: i64,
    pub name: String,
    pub home: PathBuf,
    pub docroot: PathBuf,
    pub mode: String,
    pub php_version: String,
    pub php_settings: Value,
    pub app_port: Option<u16>,
    pub redirect_url: String,
    pub force_https: bool,
    pub rewrite: bool,
    pub listing: bool,
    pub suspended: bool,
    /// Maintenance: title, text and the key that still opens the website for its owner.
    pub closed: Option<(String, String, String)>,
    pub redirects: Vec<(String, String, u16)>,
    pub protected: Vec<(String, String, String)>,
    /// The owner's own error pages, when turned on.
    pub errors: Option<Value>,
    /// Websites that may show its pictures, and whether search engines may.
    pub hotlink: Option<(Vec<String>, bool)>,
    pub shield: shield::Choice,
}

impl Site {
    /// Folder name for its logs and php.ini.
    pub fn key(&self) -> String {
        match self.id { PMA_ID => "phpmyadmin".into(), super::roundcube::ID => "webmail".into(), id => id.to_string() }
    }
}

pub struct Hit {
    pub site: i64,
    pub line: String,
    pub bytes: u64,
}

pub async fn start(app: &S, secure: bool) -> anyhow::Result<Vec<JoinHandle<()>>> {
    let port = if secure { app.cfg.https_port } else { app.cfg.http_port };
    let l = TcpListener::bind((app.cfg.bind.as_str(), port)).await.map_err(|e| anyhow::anyhow!("port {port}: {e}"))?;
    let acc = if secure { Some(tls::acceptor(app)?) } else { None };
    let a = app.clone();
    Ok(vec![tokio::spawn(accept_loop(app.clone(), l, acc, move |req, peer, tls| serve(a.clone(), req, peer, tls)))])
}

/// Accept connections forever; shared by the public sites and the HTTPS panel.
pub async fn accept_loop<F, Fut>(app: S, l: TcpListener, tls: Option<tokio_rustls::TlsAcceptor>, f: F)
where
    F: Fn(Request<Incoming>, SocketAddr, bool) -> Fut + Clone + Send + 'static,
    Fut: Future<Output = Response<Body>> + Send + 'static,
{
    let limit = Arc::new(tokio::sync::Semaphore::new(6000));
    loop {
        let (sock, peer) = match l.accept().await {
            Ok(x) => x,
            Err(_) => {
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
        };
        if app.is_denied(peer.ip()) { continue }
        // Without a free place the connection ends at once. Waiting here would lock everybody out.
        let Ok(seat) = guard::enter(&app, peer.ip()) else { continue };
        let Ok(permit) = limit.clone().try_acquire_owned() else { continue };
        let _ = sock.set_nodelay(true);
        let (f, tls, app) = (f.clone(), tls.clone(), app.clone());
        tokio::spawn(async move {
            let _keep = (permit, seat);
            let secure = tls.is_some();
            let asked = Arc::new(AtomicBool::new(false));
            let first = asked.clone();
            let svc = hyper::service::service_fn(move |r| {
                first.store(true, Ordering::Relaxed);
                let go = (!app.is_denied(peer.ip()) && guard::request(&app, peer.ip())).then(|| f(r, peer, secure));
                async move { Ok::<_, std::convert::Infallible>(match go { Some(g) => g.await, None => too_many() }) }
            });
            let mut b = Builder::new(TokioExecutor::new());
            b.http1().timer(TokioTimer::new()).header_read_timeout(Duration::from_secs(20)).max_buf_size(128 * 1024);
            b.http2().timer(TokioTimer::new()).max_concurrent_streams(100).max_header_list_size(64 * 1024).keep_alive_interval(Duration::from_secs(30)).keep_alive_timeout(Duration::from_secs(20));
            if let Some(a) = tls {
                if let Ok(Ok(s)) = tokio::time::timeout(Duration::from_secs(10), a.accept(sock)).await {
                    let _ = b.serve_connection_with_upgrades(TokioIo::new(Patient::new(s, asked)), svc).await;
                }
            } else {
                let _ = b.serve_connection_with_upgrades(TokioIo::new(Patient::new(sock, asked)), svc).await;
            }
        });
    }
}

/// The answer to somebody who asks far too often.
fn too_many() -> Response<Body> {
    Response::builder().status(429).header(header::RETRY_AFTER, "10").header(header::CACHE_CONTROL, "no-store").header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body("Too many requests. Please wait a moment.".into()).unwrap()
}

/// Rebuild the host table after any change to domains, accounts or apps.
pub fn reload(app: &S) {
    let mut m: HashMap<String, Arc<Site>> = HashMap::new();
    let over = app.over_bandwidth.read().unwrap().clone();
    let all = app
        .db
        .rows(
            "SELECT d.*, u.username, a.port AS app_port FROM domains d JOIN users u ON u.id=d.user_id
             LEFT JOIN apps a ON a.id=d.app_id AND a.user_id=d.user_id ORDER BY d.kind='alias'",
            [],
        )
        .unwrap_or_default();
    for d in all {
        let (id, name) = (d.i("id"), d.s("name").to_lowercase());
        if d["kind"] == "alias" {
            let parent = m.values().find(|s| s.id == d.i("parent_id")).cloned();
            if let Some(p) = parent {
                m.insert(format!("www.{name}"), p.clone());
                m.insert(name, p);
            }
            continue;
        }
        let home = app.cfg.home(&d.s("username"));
        let uid = d.i("user_id");
        let redirects = app.db.rows("SELECT * FROM redirects WHERE domain_id=?", [id]).unwrap_or_default();
        let protected = app.db.rows("SELECT * FROM protected_dirs WHERE domain_id=?", [id]).unwrap_or_default();
        let site = Arc::new(Site {
            id,
            owner: uid,
            name: name.clone(),
            docroot: paths::target(&home, &d.s("docroot")).unwrap_or_else(|_| home.join("missing")),
            home,
            mode: d.s("mode"),
            php_version: d.s("php_version"),
            php_settings: serde_json::from_str(&d.s("php_settings")).unwrap_or_default(),
            app_port: d["app_port"].as_i64().map(|p| p as u16),
            redirect_url: d.s("redirect_url"),
            force_https: d.b("force_https"),
            rewrite: d.b("rewrite"),
            listing: d.b("listing"),
            suspended: d["status"] != "active" || !app.account_active(uid) || over.contains(&uid),
            closed: d.b("closed").then(|| (d.s("closed_title"), d.s("closed_text"), d.s("closed_key"))),
            redirects: redirects.iter().map(|r| (r.s("path"), r.s("target"), r.i("code") as u16)).collect(),
            protected: protected.iter().map(|r| (r.s("path").to_lowercase(), r.s("username"), r.s("password"))).collect(),
            errors: serde_json::from_str::<Value>(&d.s("error_pages")).ok().filter(|e| e.b("on")),
            hotlink: serde_json::from_str::<Value>(&d.s("hotlink")).ok().filter(|h| h.b("on")).map(|h| {
                // The domain itself with all its names, and what the owner added.
                let main = if d["kind"] == "subdomain" { app.db.row("SELECT name FROM domains WHERE id=?", [d.i("parent_id")]).ok().flatten().map(|p| p.s("name")).unwrap_or_default() } else { name.clone() };
                let mut allow: Vec<String> = app.db.rows("SELECT name FROM domains WHERE parent_id=? AND kind='alias'", [id]).unwrap_or_default().iter().map(|r| r.s("name").to_lowercase()).collect();
                allow.push(main.to_lowercase());
                allow.push(name.clone());
                allow.extend(h.s("allow").split([' ', ',', '\n']).map(|x| x.trim().trim_start_matches("*.").to_lowercase()).filter(|x| x.contains('.')));
                (allow, h.b("engines"))
            }),
            shield: shield::Choice::read(&serde_json::from_str(&d.s("shield")).unwrap_or_default()),
        });
        if d["kind"] == "domain" {
            m.insert(format!("www.{name}"), site.clone());
        }
        m.insert(name, site);
    }
    *app.sites.write().unwrap() = m;
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Marks a page that the server made itself, which the owner's own error page may replace.
#[derive(Clone)]
pub struct Ours;

pub fn page(status: u16, title: &str, text: &str) -> Response<Body> {
    let html = format!(
        "<!doctype html><html lang=en><meta charset=utf-8><meta name=viewport content='width=device-width'><title>{0}</title>\
         <style>body{{margin:0;min-height:100vh;display:grid;place-items:center;font:16px/1.6 'Segoe UI',system-ui,sans-serif;background:#f7f5fc;color:#2a1f45}}\
         main{{max-width:30rem;padding:2rem}}b{{color:#6d3fd4;font-size:.95rem}}h1{{margin:.3rem 0;font-size:1.7rem;line-height:1.25}}p{{margin:0;color:#5f5579}}</style>\
         <main><b>{status}</b><h1>{0}</h1><p>{1}</p></main></html>",
        esc(title),
        esc(text)
    );
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .extension(Ours)
        .body(html.into())
        .unwrap()
}

/// Put the owner's error page in place of one of ours.
fn own_error(site: &Site, thai: bool, r: Response<Body>) -> Response<Body> {
    let Some(c) = &site.errors else { return r };
    let code = r.status().as_u16();
    if r.extensions().get::<Ours>().is_none() || !(code == 404 || (500..600).contains(&code)) { return r }
    let mut out = Response::builder().status(code).header(header::CONTENT_TYPE, "text/html; charset=utf-8").header(header::CACHE_CONTROL, "no-store")
        .body(super::errors::render(code, c, thai).into()).unwrap();
    if let Some(v) = r.headers().get(header::RETRY_AFTER) { out.headers_mut().insert(header::RETRY_AFTER, v.clone()); }
    out
}

/// Cookie and address part that open a website in maintenance for its owner. The cookie's name begins
/// like that of the panel, so it is never handed to the website.
pub const PASS: &str = "sora_session_preview";
pub const PREVIEW: &str = "sora-preview=";

/// The page visitors see during maintenance. The texts are those of the owner, or ours in the language of the browser.
fn closed(title: &str, text: &str, h: &HeaderMap) -> Response<Body> {
    let th = h.get(header::ACCEPT_LANGUAGE).and_then(|v| v.to_str().ok()).unwrap_or("").to_lowercase().starts_with("th");
    let pick = |own: &str, thai: &'static str, english: &'static str| if own.is_empty() { (if th { thai } else { english }).to_string() } else { own.to_string() };
    let html = format!(
        "<!doctype html><html lang={lang}><meta charset=utf-8><meta name=viewport content='width=device-width'><meta name=robots content=noindex><title>{t}</title>\
         <style>body{{margin:0;min-height:100vh;display:grid;place-items:center;font:17px/1.65 'Segoe UI','Leelawadee UI',system-ui,sans-serif;color:#2a1f45;background:linear-gradient(170deg,#efe9ff,#f9f4ff 45%,#ffeede)}}\
         main{{max-width:34rem;margin:1.5rem;padding:3rem 2.6rem;text-align:center;background:rgb(255 255 255/.72);border:1px solid #fff;border-radius:28px;box-shadow:0 30px 80px -30px rgb(60 30 130/.35)}}\
         svg{{width:88px;height:60px}}h1{{margin:1.2rem 0 .5rem;font-size:1.75rem;line-height:1.35}}p{{margin:0;color:#5f5579;white-space:pre-line;overflow-wrap:anywhere}}</style>\
         <main><svg viewBox='0 0 88 60' fill=none stroke=#6a3bd1 stroke-width=4 stroke-linecap=round><path d='M20 34a24 24 0 0 1 48 0z' fill=#6a3bd1 stroke=none /><path d='M8 43h72M22 51h44M34 59h20' /></svg><h1>{t}</h1><p>{b}</p></main></html>",
        lang = if th { "th" } else { "en" },
        t = esc(&pick(title, "กำลังปรับปรุงเว็บไซต์", "We will be back soon")),
        b = esc(&pick(text, "เรากำลังปรับปรุงเว็บไซต์ให้ดีขึ้น กรุณากลับมาใหม่อีกครั้งในอีกสักครู่", "This website is being improved. Please come back in a little while."))
    );
    Response::builder().status(503).header(header::CONTENT_TYPE, "text/html; charset=utf-8").header(header::CACHE_CONTROL, "no-store").header(header::RETRY_AFTER, "3600").body(html.into()).unwrap()
}

fn redirect(code: u16, to: &str) -> Response<Body> {
    match HeaderValue::from_str(to) {
        Ok(v) => Response::builder().status(code).header(header::LOCATION, v).body(Body::empty()).unwrap_or_default(),
        Err(_) => page(500, "Bad redirect", "The redirect target is not valid."),
    }
}

async fn serve(app: S, req: Request<Incoming>, peer: SocketAddr, secure: bool) -> Response<Body> {
    let host = req
        .uri()
        .authority()
        .map(|a| a.as_str().to_string())
        .or_else(|| req.headers().get(header::HOST).and_then(|h| h.to_str().ok()).map(|s| s.to_string()))
        .unwrap_or_default();
    let name = host_only(&host);
    if let Some(t) = req.uri().path().strip_prefix("/.well-known/acme-challenge/") {
        if let Some(v) = app.acme.read().unwrap().get(t) {
            return Response::new(v.clone().into());
        }
    }
    if app.brands.read().unwrap().contains_key(&name) {
        return panel(&app, req, peer, secure, &name).await;
    }
    let site = app.sites.read().unwrap().get(&name).cloned();
    let Some(site) = site else {
        return page(404, "No website here yet", "This server is running, but no website is set up for this address.");
    };
    let hdr = |n: header::HeaderName| req.headers().get(n).and_then(|v| v.to_str().ok()).unwrap_or("-").replace(['"', '\r', '\n'], "").chars().take(500).collect::<String>();
    let start = format!(
        "{} - - [{}] \"{} {} {:?}\"",
        peer.ip().to_canonical(),
        chrono::Local::now().format("%d/%b/%Y:%H:%M:%S %z"),
        req.method(),
        req.uri().path_and_query().map(|p| p.as_str()).unwrap_or("/").chars().take(2000).collect::<String>(),
        req.version()
    );
    let end = format!("\"{}\" \"{}\"", hdr(header::REFERER), hdr(header::USER_AGENT));
    let id = site.id;
    let res = handle(&app, site, req, peer.ip(), secure, &name).await;
    let start = format!("{start} {}", res.status().as_u16());
    res.map(|b| Body::new(Counted { inner: b, n: 0, done: Some((app.log_tx.clone(), id, start, end)) }))
}

/// The panel itself, under the address of the server or of a reseller.
async fn panel(app: &S, req: Request<Incoming>, peer: SocketAddr, secure: bool, host: &str) -> Response<Body> {
    // Passwords travel here, so plain HTTP is only good enough on this computer.
    if !secure && !(peer.ip().to_canonical().is_loopback() && (host.ends_with(".localhost") || host.ends_with(".test"))) {
        let port = if app.cfg.https_port == 443 { String::new() } else { format!(":{}", app.cfg.https_port) };
        return redirect(308, &format!("https://{host}{port}{}", req.uri().path_and_query().map(|p| p.as_str()).unwrap_or("/")));
    }
    let Some(router) = app.panel.get().cloned() else { return page(503, "Starting", "Please try again in a moment.") };
    to_router(router, req, peer, secure).await
}
pub async fn to_router(router: axum::Router, req: Request<Incoming>, peer: SocketAddr, secure: bool) -> Response<Body> {
    let mut req = req.map(|b| patient::body(Body::new(b)));
    req.extensions_mut().insert(axum::extract::ConnectInfo(peer));
    if secure { req.extensions_mut().insert(auth::Https); }
    router.oneshot(req).await.unwrap_or_else(|e| match e {})
}

async fn handle(app: &S, site: Arc<Site>, req: Request<Incoming>, ip: IpAddr, secure: bool, host: &str) -> Response<Body> {
    if site.suspended {
        return page(503, "Website unavailable", "This website is currently suspended. Please contact the hosting provider.");
    }
    let pq = req.uri().path_and_query().map(|p| p.as_str().to_string()).unwrap_or("/".into());
    if site.force_https && !secure {
        let port = if app.cfg.https_port == 443 { String::new() } else { format!(":{}", app.cfg.https_port) };
        return redirect(308, &format!("https://{host}{port}{pq}"));
    }
    if let Some((title, text, key)) = &site.closed {
        let given = |v: &str| !key.is_empty() && secret::sha256(v) == secret::sha256(key);
        if let Some(v) = req.uri().query().and_then(|q| q.split('&').find_map(|p| p.strip_prefix(PREVIEW))) {
            if given(v) {
                // The key must not stay in the address, where it could be passed on by accident.
                let mut r = redirect(303, &format!("/{}", req.uri().path().trim_start_matches('/')));
                let end = if secure { "; Secure" } else { "" };
                if let Ok(c) = HeaderValue::from_str(&format!("{PASS}={key}; Path=/; Max-Age=86400; HttpOnly; SameSite=Lax{end}")) { r.headers_mut().insert(header::SET_COOKIE, c); }
                return r;
            }
        }
        if !auth::cookie(req.headers(), PASS).is_some_and(|v| given(&v)) { return closed(title, text, req.headers()) }
    }
    let path = match percent_encoding::percent_decode_str(req.uri().path()).decode_utf8() {
        Ok(p) => p.to_string(),
        Err(_) => return page(400, "Bad request", "The address is not valid."),
    };
    if shield::mode() < 2 && site.shield.covers(&path) {
        if let Some(why) = shield::address(req.uri().path(), req.uri().query().unwrap_or(""), req.headers()) {
            if shield::caught(app, site.owner, site.id, ip, why, &pq) { return stopped() }
        }
    }
    if let Some((_, to, code)) = site.redirects.iter().find(|(p, _, _)| p.trim_end_matches('/') == path.trim_end_matches('/')) {
        return redirect(*code, to);
    }
    if site.mode == "redirect" {
        return redirect(301, &format!("{}{}", site.redirect_url.trim_end_matches('/'), pq));
    }
    // Rules see the path the file system will see: "//Private/./" and 8.3 short names included.
    let Ok(rel) = paths::clean(&path) else { return page(400, "Bad request", "The address is not valid.") };
    let norm = |s: &str| format!("/{}/", s.replace('\\', "/").trim_matches('/').to_lowercase());
    let asked = norm(&rel.to_string_lossy());
    let real = os::by(site.owner, || paths::existing(&site.docroot, &path).map(|p| norm(&paths::rel(&site.docroot, &p)))).unwrap_or_default();
    let rules: Vec<_> = site
        .protected
        .iter()
        .filter(|(p, _, _)| {
            let p = format!("{}/", p.trim_end_matches('/'));
            asked.starts_with(&p) || real.starts_with(&p)
        })
        .cloned()
        .collect();
    let mut user = String::new();
    if !rules.is_empty() {
        match basic_auth(app, req.headers(), &rules, ip, site.id).await {
            Some(u) => user = u,
            None => {
                let mut r = page(401, "Password required", "This folder is protected.");
                r.headers_mut().insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Basic realm=\"Protected\", charset=\"UTF-8\""));
                return r;
            }
        }
    }
    if site.mode == "proxy" {
        return match site.app_port {
            Some(p) => proxy(app, req, p, ip, secure, host).await,
            None => page(503, "Application not connected", "Choose an application for this domain in the panel."),
        };
    }
    let thai = req.headers().get(header::ACCEPT_LANGUAGE).and_then(|v| v.to_str().ok()).unwrap_or("").to_lowercase().starts_with("th");
    let r = files(app, &site, req, Peer { ip, secure, host, user: &user }, &path).await;
    own_error(&site, thai, r)
}

/// The answer to an attack.
fn stopped() -> Response<Body> { page(403, "This request was blocked", "It looks like an attack on this website. If you did nothing unusual, please tell the owner of the website what you were doing.") }

pub struct Peer<'a> {
    pub ip: IpAddr,
    pub secure: bool,
    pub host: &'a str,
    pub user: &'a str,
}
/// Where a PHP program is mounted, and server variables only the panel can set.
pub struct Place<'a> {
    pub port: u16,
    pub base: &'a str,
    pub extra: Vec<(String, String)>,
}

pub fn host_only(host: &str) -> String {
    host.rsplit_once(':').filter(|(_, p)| p.bytes().all(|b| b.is_ascii_digit())).map(|(h, _)| h).unwrap_or(host).trim_end_matches('.').to_lowercase()
}

async fn basic_auth(app: &S, h: &HeaderMap, rules: &[(String, String, String)], ip: IpAddr, site: i64) -> Option<String> {
    let v = h.get(header::AUTHORIZATION)?.to_str().ok()?.strip_prefix("Basic ")?;
    let raw = String::from_utf8(base64::engine::general_purpose::STANDARD.decode(v.trim()).ok()?).ok()?;
    let (u, p) = raw.split_once(':')?;
    let guess = format!("folder:{site}:{}", guard::net(ip));
    for (_, _, hash) in rules.iter().filter(|r| r.1 == u) {
        let key = secret::sha256(format!("{hash}:{p}"));
        if app.basic_ok.lock().unwrap().get(&key).map(|t| t.elapsed().as_secs() < 300).unwrap_or(false) {
            return Some(u.into());
        }
        if app.throttled(&guess) { return None }
        if secret::verify_async(p.into(), hash.clone()).await {
            app.cleared(&guess);
            let mut m = app.basic_ok.lock().unwrap();
            if m.len() > 5000 {
                m.clear()
            }
            m.insert(key, std::time::Instant::now());
            return Some(u.into());
        }
    }
    app.failed(&guess);
    guard::wrong(app, &ip.to_canonical().to_string());
    None
}

const INDEX: &[&str] = &["index.php", "index.html", "index.htm"];
const PHP_EXT: &[&str] = &["php", "phtml", "php5", "php7", "php8", "phar"];

pub fn is_php(p: &Path) -> bool {
    p.extension().map(|e| PHP_EXT.contains(&e.to_string_lossy().to_lowercase().as_str())).unwrap_or(false)
}

/// Dotfiles (.env, .git, .htaccess) are never served; /.well-known is the exception.
fn hidden(root: &Path, p: &Path) -> bool {
    let rel = paths::rel(root, p).to_lowercase();
    let mut parts = rel.split('/').filter(|s| !s.is_empty());
    let first = parts.next().unwrap_or("");
    (first.starts_with('.') && first != ".well-known") || parts.any(|s| s.starts_with('.')) || rel.ends_with("web.config")
}

pub fn missing() -> Response<Body> {
    page(404, "Page not found", "There is nothing at this address.")
}

/// What a request for a website comes down to.
enum Found {
    Page(Response<Body>),
    Php(PathBuf, String),
    File(std::fs::File, PathBuf),
}

async fn files(app: &S, site: &Site, req: Request<Incoming>, peer: Peer<'_>, path: &str) -> Response<Body> {
    // Looked up with the rights of the customer, whose links lead nowhere else.
    match os::by(site.owner, || find(site, &req, path)) {
        Found::Page(r) => r,
        Found::Php(file, info) => {
            let port = if peer.secure { app.cfg.https_port } else { app.cfg.http_port };
            php(app, site, req, peer, &file, &info, Place { port, base: "", extra: vec![] }).await
        }
        Found::File(f, path) => send_open(req, f, &path).await,
    }
}

fn find(site: &Site, req: &Request<Incoming>, path: &str) -> Found {
    let root = &site.docroot;
    let mut info = String::new();
    let mut found = paths::existing(root, path).ok();
    // /index.php/extra/path
    if found.is_none() {
        let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        for i in (1..segs.len()).rev() {
            if let Ok(p) = paths::existing(root, &segs[..i].join("/")) {
                if p.is_file() && is_php(&p) {
                    info = format!("/{}", segs[i..].join("/"));
                    found = Some(p)
                }
                break;
            }
        }
    }
    if let Some(p) = found.clone().filter(|p| p.is_dir()) {
        if hidden(root, &p) {
            return Found::Page(missing());
        }
        if !path.ends_with('/') {
            let q = req.uri().query().map(|q| format!("?{q}")).unwrap_or_default();
            // one leading slash only: "//host" would be read as another site
            return Found::Page(redirect(301, &format!("/{}/{q}", req.uri().path().trim_matches('/'))));
        }
        let rel = paths::rel(root, &p);
        found = INDEX
            .iter()
            .filter(|i| site.mode == "php" || !i.ends_with("php"))
            .find_map(|i| paths::existing(root, &format!("{rel}/{i}")).ok().filter(|f| f.is_file()));
        if found.is_none() {
            if site.listing {
                return Found::Page(listing(root, &p));
            }
            if !(site.rewrite && site.mode == "php") || rel.is_empty() {
                return Found::Page(page(if rel.is_empty() { 404 } else { 403 }, "Nothing to show", "This folder has no index page."));
            }
        }
    }
    if found.as_ref().map(|p| hidden(root, p)).unwrap_or(false) {
        return Found::Page(missing());
    }
    if found.is_none() && site.rewrite && site.mode == "php" {
        found = paths::existing(root, "index.php").ok().filter(|f| f.is_file());
    }
    let Some(file) = found else { return Found::Page(missing()) };
    if is_php(&file) {
        if site.mode != "php" {
            return Found::Page(page(403, "PHP is turned off", "This website serves static files only."));
        }
        return Found::Php(file, info);
    }
    if let Some((allow, engines)) = &site.hotlink {
        let media = file.extension().map(|e| super::errors::MEDIA.contains(&e.to_string_lossy().to_lowercase().as_str())).unwrap_or(false);
        let from = req.headers().get(header::REFERER).and_then(|v| v.to_str().ok()).unwrap_or("");
        if media && !super::errors::referer_ok(from, allow, *engines) {
            return Found::Page(page(403, "Not allowed", "This file can only be shown on its own website."));
        }
    }
    if !matches!(*req.method(), Method::GET | Method::HEAD) {
        return Found::Page(page(405, "Method not allowed", "This file can only be read."));
    }
    match std::fs::File::open(&file) {
        Ok(f) => Found::File(f, file),
        Err(_) => Found::Page(page(403, "File could not be read", "The website has no right to read this file.")),
    }
}

/// A static file, with ranges, caching checks and compression.
pub async fn send(req: Request<Incoming>, file: &Path) -> Response<Body> {
    match std::fs::File::open(file) { Ok(f) => send_open(req, f, file).await, Err(_) => missing() }
}
async fn send_open(req: Request<Incoming>, open: std::fs::File, file: &Path) -> Response<Body> {
    let r = Request::from_parts(req.into_parts().0, Body::empty());
    // On Linux the name of the open file, so nobody can put another one in its place meanwhile.
    #[cfg(unix)]
    let at = PathBuf::from(format!("/proc/self/fd/{}", std::os::fd::AsRawFd::as_raw_fd(&open)));
    #[cfg(windows)]
    let at = file.to_path_buf();
    let sf = tower::ServiceBuilder::new()
        .layer(tower_http::compression::CompressionLayer::new())
        .service(tower_http::services::ServeFile::new_with_mime(&at, &mime_guess::from_path(file).first_or_octet_stream()));
    let r = match sf.oneshot(r).await {
        Ok(r) => r.map(Body::new),
        Err(_) => page(500, "File could not be read", "Please try again."),
    };
    drop(open);
    r
}

fn listing(root: &Path, dir: &Path) -> Response<Body> {
    let mut v: Vec<(bool, String)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| (!e.path().is_dir(), e.file_name().to_string_lossy().to_string()))
        .filter(|(_, n)| !n.starts_with('.'))
        .collect();
    v.sort();
    let items: String = v
        .iter()
        .map(|(file, n)| {
            let s = if *file { "" } else { "/" };
            format!("<li><a href=\"./{}{s}\">{}{s}</a>", percent_encoding::utf8_percent_encode(n, percent_encoding::NON_ALPHANUMERIC), esc(n))
        })
        .collect();
    let t = esc(&format!("/{}", paths::rel(root, dir)));
    let html = format!("<!doctype html><meta charset=utf-8><title>{t}</title><style>body{{font:16px/1.8 'Segoe UI',sans-serif;max-width:50rem;margin:3rem auto;padding:0 1rem;color:#2a1f45}}a{{color:#6d3fd4}}</style><h1>{t}</h1><ul>{items}</ul>");
    Response::builder().header(header::CONTENT_TYPE, "text/html; charset=utf-8").body(html.into()).unwrap()
}

/// The panel's session cookie must never reach a website that shares its hostname.
fn site_cookies(h: &HeaderMap) -> String {
    h.get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .map(|c| c.trim())
        .filter(|c| !c.starts_with(auth::COOKIE) && !c.starts_with(auth::SAFE_COOKIE))
        .collect::<Vec<_>>()
        .join("; ")
}

fn with_port(host: &str, port: u16, secure: bool) -> String {
    if port == if secure { 443 } else { 80 } {
        host.into()
    } else {
        format!("{host}:{port}")
    }
}

pub async fn php(app: &S, site: &Site, req: Request<Incoming>, peer: Peer<'_>, file: &Path, info: &str, at: Place<'_>) -> Response<Body> {
    let Ok(turn) = guard::busy(app, peer.ip).await else { return too_many() };
    let (parts, body) = req.into_parts();
    let mut body = patient::body(Body::new(body));
    let mut len = parts.headers.get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok());
    // CGI needs a length, so uploads without one are collected first. Small ones are too, because PHP has
    // only a few places and none of them should wait for a slow visitor.
    let unsized_ = len.is_none() && !matches!(parts.method, Method::GET | Method::HEAD);
    if unsized_ || len.is_some_and(|n| n > 0 && n <= 256 << 10) {
        static LARGE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(6);
        let Ok(_one) = (if unsized_ { LARGE.acquire().await.map(Some) } else { Ok(None) }) else { return too_many() };
        match axum::body::to_bytes(body, 32 << 20).await {
            Ok(b) => {
                // Only websites, never phpMyAdmin or webmail, whose whole purpose is to take such text.
                if site.id > 0 && shield::mode() < 2 && site.shield.covers(parts.uri.path()) {
                    let kind = parts.headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("");
                    if let Some(why) = shield::body(parts.uri.path(), kind, &b) {
                        if shield::caught(app, site.owner, site.id, peer.ip, why, parts.uri.path()) { return stopped() }
                    }
                }
                len = Some(b.len() as u64);
                body = b.into()
            }
            Err(_) if !unsized_ => return page(408, "The request took too long", "Please try again."),
            Err(_) => return page(413, "Upload too large", "Send the request with a Content-Length."),
        }
    }
    let form = parts.headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|v| v.to_ascii_lowercase().starts_with("multipart/"));
    if site.id > 0 && form { super::scan::mark(site.owner) }
    let login = site.id > 0 && parts.method == Method::POST && parts.uri.path().ends_with("/wp-login.php") && parts.uri.query().is_none_or(|q| !q.contains("action="));
    let script = format!("{}/{}", at.base, paths::rel(&site.docroot, file));
    let port = at.port;
    let mut p: Vec<(String, String)> = [
        ("GATEWAY_INTERFACE", "CGI/1.1".to_string()),
        ("SERVER_SOFTWARE", "Webserver".into()),
        ("SERVER_NAME", peer.host.into()),
        ("SERVER_PORT", port.to_string()),
        ("SERVER_PROTOCOL", format!("{:?}", parts.version)),
        ("REQUEST_METHOD", parts.method.to_string()),
        ("REQUEST_URI", parts.uri.path_and_query().map(|p| p.to_string()).unwrap_or("/".into())),
        ("QUERY_STRING", parts.uri.query().unwrap_or("").into()),
        ("DOCUMENT_ROOT", site.docroot.to_string_lossy().into()),
        ("SCRIPT_FILENAME", file.to_string_lossy().into()),
        ("PHP_SELF", format!("{script}{info}")),
        ("SCRIPT_NAME", script),
        ("REMOTE_ADDR", peer.ip.to_canonical().to_string()),
        ("REDIRECT_STATUS", "200".into()),
        ("REQUEST_SCHEME", if peer.secure { "https" } else { "http" }.into()),
        ("HTTP_HOST", with_port(peer.host, port, peer.secure)),
        ("CONTENT_TYPE", parts.headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").into()),
        ("CONTENT_LENGTH", len.map(|l| l.to_string()).unwrap_or_default()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect();
    if !info.is_empty() {
        p.push(("PATH_INFO".into(), info.into()))
    }
    if peer.secure {
        p.push(("HTTPS".into(), "on".into()))
    }
    if !peer.user.is_empty() {
        p.push(("REMOTE_USER".into(), peer.user.into()))
    }
    p.extend(at.extra);
    for k in parts.headers.keys() {
        // "proxy" would become HTTP_PROXY (httpoxy); names with "_" could forge other headers
        if matches!(k.as_str(), "proxy" | "content-length" | "content-type" | "cookie" | "host") || k.as_str().contains('_') {
            continue;
        }
        let v: Vec<_> = parts.headers.get_all(k).iter().map(|v| String::from_utf8_lossy(v.as_bytes())).collect();
        p.push((format!("HTTP_{}", k.as_str().to_uppercase().replace('-', "_")), v.join(", ")));
    }
    let c = site_cookies(&parts.headers);
    if !c.is_empty() {
        p.push(("HTTP_COOKIE".into(), c))
    }

    let lease = match app.php.lease(app, site).await {
        Ok(l) => l,
        Err(e) => {
            tracing::warn!("{}: {e:#}", site.name);
            return page(503, "PHP is not available", "The PHP version for this website is not installed or is busy. Please try again shortly.");
        }
    };
    let log = app.cfg.logs().join(site.key()).join("php-error.log");
    match fastcgi::request(lease, p, body, log).await {
        Ok((h, rx)) => {
            // WordPress sends people on who know the password, and shows the form again to all others.
            if login && h.status == 200 { guard::wrong(app, &peer.ip.to_canonical().to_string()) }
            let mut b = Response::builder().status(StatusCode::from_u16(h.status).unwrap_or(StatusCode::OK));
            for (k, v) in &h.headers {
                if hop(&k.to_lowercase()) {
                    continue;
                }
                if let (Ok(k), Ok(v)) = (header::HeaderName::from_bytes(k.as_bytes()), HeaderValue::from_bytes(v.as_bytes())) {
                    b = b.header(k, v)
                }
            }
            let s = futures_util::stream::unfold((rx, turn), |(mut rx, turn)| async { rx.recv().await.map(|x| (x, (rx, turn))) });
            b.body(Body::from_stream(s)).unwrap_or_else(|_| page(502, "PHP error", "The script sent an invalid answer."))
        }
        Err(e) => {
            tracing::warn!("{}: {e:#}", site.name);
            page(502, "PHP error", "The script stopped without an answer. Details are in the PHP error log.")
        }
    }
}

fn hop(k: &str) -> bool {
    matches!(k, "connection" | "keep-alive" | "proxy-connection" | "transfer-encoding" | "te" | "trailer" | "upgrade")
}

type Client = hyper_util::client::legacy::Client<hyper_util::client::legacy::connect::HttpConnector, Body>;

async fn proxy(app: &S, mut req: Request<Incoming>, port: u16, ip: IpAddr, secure: bool, host: &str) -> Response<Body> {
    static C: std::sync::OnceLock<Client> = std::sync::OnceLock::new();
    let client = C.get_or_init(|| hyper_util::client::legacy::Client::builder(TokioExecutor::new()).build_http());
    let up = req.headers().get(header::UPGRADE).cloned().filter(|_| req.version() == Version::HTTP_11);
    let inbound = up.is_some().then(|| hyper::upgrade::on(&mut req));
    let (mut parts, body) = req.into_parts();
    let pq = parts.uri.path_and_query().map(|p| p.to_string()).unwrap_or("/".into());
    let Ok(uri) = format!("http://127.0.0.1:{port}{pq}").parse() else {
        return page(400, "Bad request", "The address is not valid.");
    };
    parts.uri = uri;
    parts.version = Version::HTTP_11;
    let cookies = site_cookies(&parts.headers);
    let drop: Vec<_> = parts.headers.keys().filter(|k| hop(k.as_str()) || k.as_str().starts_with("x-forwarded-") || *k == header::COOKIE).cloned().collect();
    for k in drop {
        parts.headers.remove(k);
    }
    if let Some(u) = up {
        parts.headers.insert(header::UPGRADE, u);
        parts.headers.insert(header::CONNECTION, HeaderValue::from_static("upgrade"));
    }
    let full = with_port(host, if secure { app.cfg.https_port } else { app.cfg.http_port }, secure);
    let add = [
        ("cookie", cookies),
        ("host", full.clone()),
        ("x-forwarded-host", full),
        ("x-forwarded-for", ip.to_canonical().to_string()),
        ("x-forwarded-proto", if secure { "https" } else { "http" }.into()),
    ];
    for (k, v) in add {
        if let (false, Ok(v)) = (v.is_empty(), HeaderValue::from_str(&v)) {
            parts.headers.insert(k, v);
        }
    }
    let mut res = match client.request(Request::from_parts(parts, patient::body(Body::new(body)))).await {
        Ok(r) => r,
        Err(_) => return page(502, "Application not responding", "The application behind this website is stopped or still starting."),
    };
    if res.status() == StatusCode::SWITCHING_PROTOCOLS {
        if let Some(inb) = inbound {
            let out = hyper::upgrade::on(&mut res);
            tokio::spawn(async move {
                if let (Ok(a), Ok(b)) = (inb.await, out.await) {
                    let _ = tokio::io::copy_bidirectional(&mut TokioIo::new(a), &mut TokioIo::new(b)).await;
                }
            });
        }
        return res.map(|_| Body::empty());
    }
    let drop: Vec<_> = res.headers().keys().filter(|k| hop(k.as_str())).cloned().collect();
    for k in drop {
        res.headers_mut().remove(k);
    }
    res.map(Body::new)
}

/// Counts what was really sent and writes the log line when the response ends.
struct Counted {
    inner: Body,
    n: u64,
    done: Option<(tokio::sync::mpsc::Sender<Hit>, i64, String, String)>,
}
impl hyper::body::Body for Counted {
    type Data = Bytes;
    type Error = axum::Error;
    fn poll_frame(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Result<hyper::body::Frame<Bytes>, axum::Error>>> {
        let r = Pin::new(&mut self.inner).poll_frame(cx);
        if let Poll::Ready(Some(Ok(f))) = &r {
            if let Some(d) = f.data_ref() {
                self.n += d.len() as u64
            }
        }
        r
    }
    fn size_hint(&self) -> hyper::body::SizeHint {
        self.inner.size_hint()
    }
    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }
}
impl Drop for Counted {
    fn drop(&mut self) {
        if let Some((tx, site, a, b)) = self.done.take() {
            let _ = tx.try_send(Hit { site, line: format!("{a} {} {b}", self.n), bytes: self.n });
        }
    }
}

static WRITES: AtomicU64 = AtomicU64::new(0);
/// Append to a log, keeping one older file once it passes 20 MB.
pub fn append(file: &Path, data: &[u8]) {
    use std::io::Write;
    if let Some(p) = file.parent() {
        let _ = std::fs::create_dir_all(p);
    }
    if WRITES.fetch_add(1, Ordering::Relaxed) % 64 == 0 && std::fs::metadata(file).map(|m| m.len() > 20 << 20).unwrap_or(false) {
        let _ = std::fs::rename(file, file.with_extension("old.log"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = f.write_all(data);
        if !data.ends_with(b"\n") {
            let _ = f.write_all(b"\n");
        }
    }
}

/// Search engines and programs are no visitors.
fn person(line: &str) -> bool {
    let l = line.to_lowercase();
    l.contains("mozilla/") && !["bot", "crawl", "spider", "slurp", "curl/", "wget", "python", "headless", "monitor", "preview", "scan"].iter().any(|w| l.contains(w))
}
/// Single writer for access logs and traffic counters.
pub async fn log_writer(app: S, mut rx: tokio::sync::mpsc::Receiver<Hit>) {
    let mut t = tokio::time::interval(Duration::from_secs(2));
    let mut lines: HashMap<i64, (String, i64, i64, i64)> = HashMap::new();
    // Who was here today, as scrambled numbers. Everybody counts once per website and day.
    let (mut today, mut seen) = (String::new(), std::collections::HashSet::<u64>::new());
    let salt = std::hash::RandomState::new();
    loop {
        tokio::select! {
            h = rx.recv() => {
                let Some(h) = h else { return };
                let e = lines.entry(h.site).or_default();
                e.0.push_str(&h.line);
                e.0.push('\n');
                e.1 += 1;
                e.2 += h.bytes as i64;
                if seen.len() < 500_000 && person(&h.line) && seen.insert(std::hash::BuildHasher::hash_one(&salt, (h.site, h.line.split(' ').next()))) { e.3 += 1 }
            }
            _ = t.tick() => {
                let day = chrono::Utc::now().format("%Y-%m-%d").to_string();
                if day != today { seen.clear(); today = day.clone(); }
                for (id, (text, hits, bytes, people)) in lines.drain() {
                    append(&app.cfg.logs().join(id.to_string()).join("access.log"), text.as_bytes());
                    let _ = app.db.exec("INSERT INTO traffic(domain_id,day,hits,bytes,visitors) VALUES(?,?,?,?,?) ON CONFLICT(domain_id,day) DO UPDATE SET hits=hits+excluded.hits, bytes=bytes+excluded.bytes, visitors=visitors+excluded.visitors", rusqlite::params![id, day, hits, bytes, people]);
                }
            }
        }
    }
}

/// Find accounts that used up this month's bandwidth.
pub fn check_bandwidth(app: &S) {
    let month = chrono::Utc::now().format("%Y-%m").to_string();
    let rows = app.db.rows(
        "SELECT d.user_id FROM traffic t JOIN domains d ON d.id=t.domain_id JOIN users u ON u.id=d.user_id JOIN plans p ON p.id=u.plan_id
         WHERE t.day LIKE ?||'%' AND u.role<>'admin' AND p.bandwidth_mb>=0 GROUP BY d.user_id HAVING SUM(t.bytes) > p.bandwidth_mb*1048576 ORDER BY 1",
        [month],
    );
    let v: Vec<i64> = rows.unwrap_or_default().iter().map(|r| r.i("user_id")).collect();
    let changed = *app.over_bandwidth.read().unwrap() != v;
    if changed {
        *app.over_bandwidth.write().unwrap() = v;
        reload(app)
    }
}
