//! Roundcube webmail on a port of its own. Mailbox owners sign in with their address and password;
//! the panel can also open a mailbox directly with a one-time link, like phpMyAdmin.
use super::web;
use crate::{auth::{self, Ctx}, db::J, paths, secret, state::S};
use anyhow::{bail, Context};
use axum::{body::Body, http::{header, HeaderValue, Method, Request, Response}};
use hyper::body::Incoming;
use serde_json::{json, Value};
use std::{net::SocketAddr, path::PathBuf, time::{Duration, Instant}};
use tokio::{net::TcpListener, task::JoinHandle};

/// Starts with the panel's cookie name, so hosted websites and PHP never receive it.
const COOKIE: &str = "sora_session_wm";
const LINK_LIFE: Duration = Duration::from_secs(60);
const IDLE: Duration = Duration::from_secs(8 * 3600);
/// Site id of webmail for PHP pools and logs; websites start at 1 and phpMyAdmin is 0.
pub const ID: i64 = -1;
const RELEASES: &str = "https://api.github.com/repos/roundcube/roundcubemail/releases/latest";

#[derive(Clone)]
pub struct Ticket { ctx: Ctx, mailbox: i64, address: String, token: String, link: bool, used: Instant }

/// PHP may only open files below this folder: the program, its data and tmp.
fn base(app: &S) -> PathBuf { app.cfg.runtime().join("webmail") }
pub fn root(app: &S) -> PathBuf { base(app).join("roundcube") }
/// Database, temporary files and logs. Kept apart, so an update replaces only the program.
fn data(app: &S) -> PathBuf { base(app).join("data") }
pub fn installed(app: &S) -> bool { root(app).join("index.php").exists() && root(app).join("program").is_dir() }
pub fn version(app: &S) -> String {
    let s = std::fs::read_to_string(root(app).join("program/include/iniset.php")).unwrap_or_default();
    s.split("define('RCMAIL_VERSION', '").nth(1).and_then(|r| r.split('\'').next()).unwrap_or("").to_string()
}

const CONFIG: &str = r#"<?php
// Written by SORA PANEL each time webmail starts. Secrets come from the panel with each request.
$config = [];
$config['db_dsnw'] = 'sqlite:///' . ($_SERVER['SORA_RC_DB'] ?? getenv('SORA_RC_DB')) . '?mode=0600';
$config['des_key'] = $_SERVER['SORA_RC_KEY'] ?? getenv('SORA_RC_KEY');
$config['imap_host'] = '127.0.0.1:IMAP_PORT';
$config['smtp_host'] = '127.0.0.1:SMTP_PORT';
$config['smtp_user'] = '%u';
$config['smtp_pass'] = '%p';
$config['product_name'] = $_SERVER['SORA_RC_NAME'] ?? 'Webmail';
$config['temp_dir'] = ($_SERVER['SORA_RC_DATA'] ?? getenv('SORA_RC_DATA')) . '/temp/';
$config['log_dir'] = ($_SERVER['SORA_RC_DATA'] ?? getenv('SORA_RC_DATA')) . '/logs/';
$config['skin'] = 'elastic';
$config['plugins'] = ['sora_login', 'archive', 'zipdownload', 'markasjunk', 'newmail_notifier'];
$config['enable_installer'] = false;
$config['support_url'] = '';
$config['login_rate_limit'] = 5;
$config['login_lc'] = 2;
$config['ip_check'] = true;
$config['identities_level'] = 3;
$config['session_lifetime'] = 30;
$config['useragent'] = 'Webmail';
$config['drafts_mbox'] = 'Drafts';
$config['junk_mbox'] = 'Junk';
$config['sent_mbox'] = 'Sent';
$config['trash_mbox'] = 'Trash';
$config['create_default_folders'] = false;
$config['max_message_size'] = '25M';
"#;

/// Signs in with the mailbox the panel opened, so nobody types a password.
const PLUGIN: &str = r#"<?php
class sora_login extends rcube_plugin
{
    public $task = 'login|logout';
    function init()
    {
        $this->add_hook('startup', [$this, 'startup']);
        $this->add_hook('authenticate', [$this, 'authenticate']);
    }
    function startup($args)
    {
        if (empty($_SESSION['user_id']) && !empty($_SERVER['SORA_MAIL_USER']) && $args['task'] == 'login') {
            $args['action'] = 'login';
        }
        return $args;
    }
    function authenticate($args)
    {
        if (!empty($_SERVER['SORA_MAIL_USER'])) {
            $args['user'] = $_SERVER['SORA_MAIL_USER'];
            $args['pass'] = $_SERVER['SORA_MAIL_PASS'];
            $args['host'] = rcube::get_instance()->config->get('imap_host');
            $args['cookiecheck'] = false;
            $args['valid'] = true;
        }
        return $args;
    }
}
"#;

fn key(app: &S) -> String {
    let k = app.db.setting("roundcube_key");
    if !k.is_empty() { let k = app.vault.unseal(&k); if k.len() == 24 { return k } }
    let new = secret::random(24);
    let _ = app.db.set_setting("roundcube_key", &app.vault.seal(&new));
    new
}
/// `uid` is whose mailbox is open; 0 for the page without one.
fn env(app: &S, uid: i64) -> Vec<(String, String)> {
    let d = data(app);
    vec![
        ("SORA_RC_DB".into(), d.join("db").join("roundcube.sqlite").to_string_lossy().into()),
        ("SORA_RC_DATA".into(), d.to_string_lossy().into()),
        ("SORA_RC_KEY".into(), key(app)),
        ("SORA_RC_NAME".into(), super::brand::name_for(app, uid)),
    ]
}
/// A PHP version Roundcube runs on: the oldest installed from 8.1 on.
fn php_version(app: &S) -> Option<String> {
    let mut v = super::php::versions(app);
    v.sort_by_key(|x| x.split('.').filter_map(|p| p.parse::<u32>().ok()).collect::<Vec<_>>());
    v.into_iter().find(|x| x.as_str() >= "8.1")
}

/// Write the configuration and prepare folders. Creates the database the first time.
async fn prepare(app: &S) -> anyhow::Result<()> {
    let r = root(app);
    // Every service listens on the address of the configuration; any address also answers on 127.0.0.1.
    let host = if app.cfg.bind == "0.0.0.0" || app.cfg.bind == "::" { "127.0.0.1".to_string() } else { app.cfg.bind.clone() };
    let conf = CONFIG.replace("127.0.0.1:", &format!("{host}:")).replace("IMAP_PORT", &app.cfg.imap_port.to_string()).replace("SMTP_PORT", &app.cfg.submission_port.to_string());
    std::fs::write(r.join("config/config.inc.php"), conf)?;
    let p = r.join("plugins/sora_login");
    std::fs::create_dir_all(&p)?;
    std::fs::write(p.join("sora_login.php"), PLUGIN)?;
    #[cfg(unix)]
    crate::os::publish(&r)?;
    let d = data(app);
    for s in ["db", "temp", "logs"] { std::fs::create_dir_all(d.join(s))?; }
    crate::os::own(&d, 0)?;
    let tmp = base(app).join("tmp");
    std::fs::create_dir_all(&tmp)?;
    crate::os::own(&tmp, 0)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(base(app), std::fs::Permissions::from_mode(0o755))?;
    }
    // Roundcube creates its SQLite database by itself on first use.
    Ok(())
}
/// Run a Roundcube command line script as the webmail user.
async fn script(app: &S, file: &str, args: &[&str]) -> anyhow::Result<()> {
    let v = php_version(app).context("Roundcube needs PHP 8.1 or newer")?;
    let mut c = super::command(&super::php::program(app, &v, false));
    crate::os::run_as(&mut c, 0);
    c.envs(env(app, 0)).env("PATH", "/usr/bin:/bin").arg(root(app).join(file)).args(args).current_dir(root(app));
    let o = tokio::time::timeout(Duration::from_secs(120), c.output()).await.context("took too long")??;
    if !o.status.success() { bail!("{}", String::from_utf8_lossy(if o.stderr.is_empty() { &o.stdout } else { &o.stderr }).trim().chars().take(400).collect::<String>()) }
    Ok(())
}

/// Download the newest release from GitHub, check its SHA-256 and put it in place.
pub async fn install(app: &S) -> anyhow::Result<()> {
    if php_version(app).is_none() { bail!("install PHP 8.1 or newer first") }
    let j: Value = app.http.get(RELEASES).header("accept", "application/vnd.github+json").send().await?.error_for_status()?.json().await?;
    let asset = j["assets"].as_array().into_iter().flatten().find(|a| a.s("name").ends_with("-complete.tar.gz")).context("the release has no complete package")?;
    let (name, url) = (asset.s("name"), asset.s("browser_download_url"));
    let sha = asset.s("digest").strip_prefix("sha256:").unwrap_or("").to_string();
    if sha.len() != 64 || !paths::valid_name(&name) || !url.starts_with("https://github.com/roundcube/") { bail!("the release has no usable checksum") }
    let file = app.cfg.data_dir.join("cache").join(&name);
    super::components::download(app, "roundcube", &url, Some(&sha), &file).await?;
    app.job("roundcube", "running", 85, "Unpacking");
    let dest = root(app);
    let new = dest.with_extension("new");
    let _ = std::fs::remove_dir_all(&new);
    std::fs::create_dir_all(&new)?;
    let o = tokio::process::Command::new("tar").arg("-xzf").arg(&file).arg("-C").arg(&new).arg("--strip-components=1").arg("--no-same-owner").output().await?;
    let _ = std::fs::remove_file(&file);
    if !o.status.success() { bail!("unpacking failed: {}", String::from_utf8_lossy(&o.stderr).trim()) }
    for bad in ["installer", ".htaccess", "public_html/installer.php", "public_html/.htaccess"] { let p = new.join(bad); if p.is_dir() { let _ = std::fs::remove_dir_all(&p); } else { let _ = std::fs::remove_file(&p); } }
    super::stop(app, "webmail").await;
    app.php.reset(ID);
    let had = dest.exists();
    if had { std::fs::remove_dir_all(&dest)? }
    std::fs::rename(&new, &dest)?;
    prepare(app).await?;
    if had { script(app, "bin/updatedb.sh", &["--package=roundcube", "--dir=SQL"]).await? }
    super::start(app, "webmail").await.map_err(|e| anyhow::anyhow!(e))?;
    Ok(())
}
pub async fn remove(app: &S) -> anyhow::Result<()> {
    super::stop(app, "webmail").await;
    app.php.reset(ID);
    tokio::time::sleep(Duration::from_millis(500)).await;
    Ok(std::fs::remove_dir_all(base(app))?)
}

pub async fn start(app: &S) -> anyhow::Result<Vec<JoinHandle<()>>> {
    anyhow::ensure!(installed(app), "Roundcube is not installed");
    prepare(app).await?;
    let port = app.cfg.webmail_port;
    let l = TcpListener::bind((app.cfg.bind.as_str(), port)).await.map_err(|e| anyhow::anyhow!("port {port}: {e}"))?;
    let tls = if app.cfg.panel_tls { Some(super::tls::acceptor(app)?) } else { None };
    let a = app.clone();
    Ok(vec![tokio::spawn(web::accept_loop(app.clone(), l, tls, move |req, peer, secure| serve(a.clone(), req, peer, secure)))])
}

fn issue(app: &S, t: Ticket) -> String {
    let id = secret::random(40);
    let mut m = app.webmail.lock().unwrap();
    m.retain(|_, t| t.used.elapsed() < if t.link { LINK_LIFE } else { IDLE });
    m.insert(id.clone(), t);
    id
}
/// A link that opens a mailbox once, within a minute.
pub fn link(app: &S, ctx: &Ctx, mailbox: &Value) -> String {
    let address = format!("{}@{}", mailbox.s("local"), mailbox.s("domain"));
    let t = issue(app, Ticket { ctx: ctx.clone(), mailbox: mailbox.i("id"), address, token: format!("sorawm_{}", secret::random(40)), link: true, used: Instant::now() });
    format!("/sso?t={t}")
}
/// The mail servers accept the token of an open webmail session in place of the password.
pub fn by_token(app: &S, user: &str, pass: &str) -> Option<i64> {
    if !pass.starts_with("sorawm_") { return None }
    let t = app.webmail.lock().unwrap().values().find(|t| !t.link && t.token == pass && t.address.eq_ignore_ascii_case(user) && t.used.elapsed() < IDLE).cloned()?;
    (auth::alive(app, &t.ctx) && t.ctx.own_via_domain(app, "mailboxes", t.mailbox).is_ok()).then_some(t.mailbox)
}

fn cookie(secure: bool, v: &str, age: Option<u32>) -> String {
    format!("{COOKIE}={v}; Path=/; HttpOnly; SameSite=Lax{}{}", if secure { "; Secure" } else { "" }, age.map(|a| format!("; Max-Age={a}")).unwrap_or_default())
}

async fn serve(app: S, req: Request<Incoming>, peer: SocketAddr, secure: bool) -> Response<Body> {
    let path = percent_encoding::percent_decode_str(req.uri().path()).decode_utf8_lossy().to_string();
    let query = req.uri().query().unwrap_or("").to_string();
    if path == "/sso" {
        let q = query.strip_prefix("t=").unwrap_or("").to_string();
        let t = app.webmail.lock().unwrap().remove(&q).filter(|t| t.link && t.used.elapsed() < LINK_LIFE);
        let Some(t) = t.filter(|t| auth::alive(&app, &t.ctx)) else { return web::page(403, "Open webmail from the panel", "This link has expired. Open the mailbox again in the panel.") };
        let k = issue(&app, Ticket { link: false, used: Instant::now(), ..t });
        let mut r = Response::builder().status(303).header(header::CACHE_CONTROL, "no-store").header("referrer-policy", "no-referrer").header(header::LOCATION, "/?_task=mail").header(header::SET_COOKIE, cookie(secure, &k, None));
        // Whoever used webmail in this browser before is signed out first.
        for c in ["roundcube_sessid", "roundcube_sessauth"] { r = r.header(header::SET_COOKIE, format!("{c}=; Path=/; Max-Age=0; HttpOnly")) }
        return r.body(Body::empty()).unwrap();
    }
    let key = auth::cookie(req.headers(), COOKIE);
    let leaving = query.split('&').any(|p| p == "_task=logout");
    let ticket = key.as_ref().and_then(|k| {
        let mut m = app.webmail.lock().unwrap();
        if leaving { m.remove(k); return None }
        let t = m.get_mut(k).filter(|t| !t.link && t.used.elapsed() < IDLE)?;
        t.used = Instant::now();
        Some(t.clone())
    }).filter(|t| auth::alive(&app, &t.ctx));
    // Since 1.7 only public_html is meant for the web; static.php there serves skins and plugin files.
    let rest = path.trim_start_matches('/');
    let rest = rest.strip_prefix("static.php/").unwrap_or(rest);
    let root = root(&app);
    let web_root = root.join("public_html");
    if rest.is_empty() || rest == "index.php" {
        let file = web_root.join("index.php");
        let mut extra = env(&app, ticket.as_ref().map_or(0, |t| t.ctx.id));
        if let Some(t) = &ticket { extra.push(("SORA_MAIL_USER".into(), t.address.clone())); extra.push(("SORA_MAIL_PASS".into(), t.token.clone())); }
        let site = web::Site {
            id: ID, owner: 0, name: "Webmail".into(), home: base(&app), docroot: web_root.clone(), mode: "php".into(), php_version: php_version(&app).unwrap_or_default(),
            php_settings: json!({"memory_limit": "256M", "upload_max_filesize": "25M", "post_max_size": "30M", "max_execution_time": "120"}),
            app_port: None, redirect_url: String::new(), force_https: false, rewrite: false, listing: false, suspended: false, closed: None, redirects: vec![], protected: vec![], errors: None, hotlink: None, shield: Default::default(),
        };
        let host = req.headers().get(header::HOST).and_then(|h| h.to_str().ok()).map(|h| h.to_string()).or_else(|| req.uri().authority().map(|a| a.to_string())).unwrap_or_default();
        let host = web::host_only(&host);
        let at = web::Place { port: app.cfg.webmail_port, base: "", extra };
        let mut r = web::php(&app, &site, req, web::Peer { ip: peer.ip(), secure, host: &host, user: "" }, &file, "", at).await;
        if leaving && key.is_some() { if let Ok(v) = HeaderValue::from_str(&cookie(secure, "", Some(0))) { r.headers_mut().append(header::SET_COOKIE, v); } }
        r.headers_mut().insert("x-frame-options", HeaderValue::from_static("SAMEORIGIN"));
        return r;
    }
    let Ok(file) = paths::existing(&root, rest) else { return web::missing() };
    let rel = paths::rel(&root, &file).to_lowercase();
    let open = ["skins/", "plugins/", "program/js/", "program/resources/"].iter().any(|p| rel.starts_with(p)) || matches!(rel.as_str(), "favicon.ico" | "robots.txt");
    let shown = matches!(file.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).as_deref(), Some("css" | "js" | "png" | "jpg" | "jpeg" | "gif" | "svg" | "ico" | "woff" | "woff2" | "ttf" | "eot" | "map" | "webp" | "html" | "mp3" | "wav"));
    if !open || !shown || !file.is_file() || !matches!(*req.method(), Method::GET | Method::HEAD) { return web::missing() }
    let mut r = web::send(req, &file).await;
    r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=86400"));
    r
}
