//! One small pool of php-cgi per website. Workers start on the first request and stop
//! when the site goes quiet; each one only runs with that site's php.ini.
//! On Linux one php-cgi per website starts its workers itself, so they share one opcache:
//! code is compiled once per website instead of once per worker, which saves memory and time.
use crate::{db::J, os, state::S};
use anyhow::{bail, Context};
use serde_json::{json, Value};
use std::{collections::HashMap, path::{Path, PathBuf}, sync::{Arc, Mutex}, time::{Duration, Instant}};
use tokio::{process::Child, sync::{OwnedSemaphorePermit, Semaphore}};

/// Where a worker listens. On Linux that is a socket in a folder only the panel can enter, because a
/// port would let any program on the server run PHP code as the owner of the website.
#[cfg(windows)]
mod line {
    pub type Addr = u16;
    pub type Stream = tokio::net::TcpStream;
    pub async fn connect(a: &Addr) -> std::io::Result<Stream> {
        let s = Stream::connect(("127.0.0.1", *a)).await?;
        s.set_nodelay(true)?;
        Ok(s)
    }
}
#[cfg(unix)]
mod line {
    pub type Addr = std::path::PathBuf;
    pub type Stream = tokio::net::UnixStream;
    pub async fn connect(a: &Addr) -> std::io::Result<Stream> { Stream::connect(a).await }
}

pub struct Worker { child: Child, addr: line::Addr, pub uses: u32, last: Instant, #[cfg(unix)] _all: os::Group }
#[cfg(unix)]
impl Drop for Worker {
    fn drop(&mut self) { let _ = std::fs::remove_file(&self.addr); }
}
pub struct Pool { idle: Mutex<Vec<Worker>>, sem: Arc<Semaphore>, exe: PathBuf, ini: PathBuf, size: usize, owner: i64, used: Mutex<Instant>, starting: tokio::sync::Mutex<()>, waiting: std::sync::atomic::AtomicUsize }
#[derive(Default)]
pub struct Pools(Mutex<HashMap<i64, Arc<Pool>>>);

/// A borrowed worker. Dropping it without `done` kills the process, because it may be mid-request.
pub struct Lease { addr: line::Addr, worker: Option<Worker>, pool: Arc<Pool>, _permit: OwnedSemaphorePermit }

const DEFAULTS: &[(&str, &str)] = &[
    ("memory_limit", "256M"), ("upload_max_filesize", "64M"), ("post_max_size", "64M"), ("max_execution_time", "60"),
    ("max_input_vars", "3000"), ("display_errors", "Off"), ("date.timezone", "UTC"),
];
/// What a website gets that has not chosen a value of its own.
pub fn defaults() -> Vec<(&'static str, String)> {
    use super::options as o;
    DEFAULTS.iter().map(|(k, v)| (*k, match *k {
        "memory_limit" => format!("{}M", o::PHP_MEMORY.get()),
        "upload_max_filesize" | "post_max_size" => format!("{}M", o::PHP_UPLOAD.get()),
        "max_execution_time" => o::PHP_TIME.get().to_string(),
        _ => v.to_string(),
    })).collect()
}
const NO_FUNCS: &str = "exec,passthru,shell_exec,system,proc_open,popen,dl,symlink,link,putenv";
/// Functions a website may get back. dl stays off: it would load any library into PHP.
pub const FUNCS: &[&str] = &["exec", "passthru", "shell_exec", "system", "proc_open", "popen", "symlink", "link", "putenv"];
/// Extensions that others need loaded first.
const NEEDS: &[(&str, &[&str])] = &[
    ("mysqli", &["mysqlnd"]), ("pdo_mysql", &["pdo", "mysqlnd"]), ("pdo_sqlite", &["pdo"]), ("pdo_pgsql", &["pdo"]), ("pdo_odbc", &["pdo"]),
    ("dom", &["xml"]), ("simplexml", &["xml"]), ("xmlreader", &["xml"]), ("xmlwriter", &["xml"]), ("xsl", &["xml", "dom"]), ("soap", &["xml"]),
    ("redis", &["igbinary", "msgpack"]), ("memcached", &["igbinary", "msgpack"]), ("apcu_bc", &["apcu"]),
];
/// What a version of PHP can load: name, load order, the lines that load it, on unless a website says otherwise.
#[derive(Clone)]
pub struct Ext { pub name: String, prio: u32, text: String, pub default: bool }
#[cfg(unix)]
pub fn extensions(version: &str) -> Vec<Ext> {
    let base = Path::new("/etc/php").join(version);
    let on: std::collections::HashSet<String> = std::fs::read_dir(base.join("cgi").join("conf.d")).into_iter().flatten().flatten()
        .filter_map(|e| { let n = e.file_name().to_string_lossy().to_string(); n.strip_suffix(".ini").map(|n| n.split_once('-').map(|x| x.1).unwrap_or(n).to_string()) }).collect();
    let mut v: Vec<Ext> = std::fs::read_dir(base.join("mods-available")).into_iter().flatten().flatten().filter_map(|e| {
        let n = e.file_name().to_string_lossy().strip_suffix(".ini")?.to_string();
        let text = std::fs::read_to_string(e.path()).ok()?;
        if !n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') || !text.lines().any(|l| l.trim_start().contains("extension")) { return None }
        let prio = text.lines().find_map(|l| l.trim_start_matches(';').trim().strip_prefix("priority=")?.trim().parse().ok()).unwrap_or(20);
        Some(Ext { default: on.contains(&n), name: n, prio, text })
    }).collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}
#[cfg(windows)]
pub fn extensions(_: &str) -> Vec<Ext> { vec![] }
/// The extensions a website loads: its own choice, else the default, plus what those need.
pub fn chosen(all: &[Ext], settings: &Value) -> Vec<Ext> {
    let mut on: Vec<String> = all.iter().filter(|e| settings["ext"][&e.name].as_bool().unwrap_or(e.default)).map(|e| e.name.clone()).collect();
    let mut i = 0;
    while i < on.len() {
        for (n, deps) in NEEDS { if *n == on[i] { for d in *deps { if all.iter().any(|e| e.name == *d) && !on.iter().any(|o| o == d) { on.push(d.to_string()) } } } }
        i += 1;
    }
    all.iter().filter(|e| on.contains(&e.name)).cloned().collect()
}
/// Which extensions need this one.
pub fn needed_by(name: &str) -> Vec<&'static str> { NEEDS.iter().filter(|(_, d)| d.contains(&name)).map(|(n, _)| *n).collect() }
/// May this account give PHP the functions that start programs?
pub fn may_run_programs(app: &S, owner: i64) -> bool {
    app.db.setting("php_exec") == "1" || app.db.int("SELECT COUNT(*) FROM users WHERE id=? AND role='admin'", [owner]).unwrap_or(0) > 0
}
fn disabled(app: &S, owner: i64, settings: &Value) -> String {
    // Composer and artisan, started by the panel for an account that may run programs.
    if settings.b("tools") { return "dl".into() }
    let back: Vec<&str> = if may_run_programs(app, owner) { settings["funcs"].as_array().into_iter().flatten().filter_map(|f| f.as_str()).filter(|f| FUNCS.contains(f)).collect() } else { vec![] };
    NO_FUNCS.split(',').filter(|f| !back.contains(f)).collect::<Vec<_>>().join(",")
}
#[cfg(windows)]
const EXTENSIONS: &[&str] = &["bz2", "curl", "exif", "fileinfo", "gd", "gd2", "gettext", "gmp", "intl", "mbstring", "mysqli", "openssl", "pdo_mysql", "pdo_sqlite", "soap", "sodium", "sqlite3", "xsl", "zip"];

#[cfg(windows)]
pub fn root(app: &S) -> PathBuf { app.cfg.runtime().join("php") }
/// The programs of one version: for websites and for the command line.
#[cfg(windows)]
pub fn program(app: &S, version: &str, web: bool) -> PathBuf { root(app).join(version).join(if web { "php-cgi.exe" } else { "php.exe" }) }
#[cfg(unix)]
pub fn program(_: &S, version: &str, web: bool) -> PathBuf { format!("/usr/bin/php{}{version}", if web { "-cgi" } else { "" }).into() }

pub fn versions(app: &S) -> Vec<String> {
    #[cfg(windows)]
    let mut v: Vec<String> = std::fs::read_dir(root(app)).into_iter().flatten().flatten()
        .filter(|e| e.path().join("php-cgi.exe").exists()).map(|e| e.file_name().to_string_lossy().to_string()).collect();
    #[cfg(unix)]
    let mut v: Vec<String> = std::fs::read_dir("/usr/bin").into_iter().flatten().flatten()
        .filter_map(|e| e.file_name().to_str()?.strip_prefix("php-cgi").map(String::from))
        .filter(|v| v.contains('.') && v.bytes().all(|b| b.is_ascii_digit() || b == b'.') && program(app, v, false).exists()).collect();
    v.sort_by_key(|s| s.split('.').filter_map(|p| p.parse::<u32>().ok()).collect::<Vec<_>>());
    v.reverse();
    v
}
/// The asked version if installed, otherwise the newest one.
pub fn pick(app: &S, want: &str) -> Option<String> {
    let v = versions(app);
    if v.iter().any(|x| x == want) { Some(want.to_string()) } else if want.is_empty() { v.into_iter().next() } else { None }
}

pub fn valid_setting(k: &str, v: &str) -> bool {
    let size = |v: &str| { let d = v.trim_end_matches(['K', 'M', 'G']); v.len() - d.len() <= 1 && !d.is_empty() && d.len() <= 6 && d.bytes().all(|c| c.is_ascii_digit()) };
    match k {
        "memory_limit" | "upload_max_filesize" | "post_max_size" => size(v),
        "max_execution_time" => v.parse::<u32>().map(|n| (1..=3600).contains(&n)).unwrap_or(false),
        "max_input_vars" => v.parse::<u32>().map(|n| (1..=100000).contains(&n)).unwrap_or(false),
        "display_errors" => v == "On" || v == "Off",
        "date.timezone" => !v.is_empty() && v.len() < 40 && v.bytes().all(|c| c.is_ascii_alphanumeric() || b"/_+-".contains(&c)),
        _ => false,
    }
}

/// Write the php.ini for `key` (a domain id, or `u<id>` for scheduled scripts).
pub fn write_ini(app: &S, owner: i64, key: &str, version: &str, home: &Path, settings: &Value, log: &Path) -> anyhow::Result<PathBuf> {
    let dir = app.cfg.data_dir.join("php-conf").join(key);
    let tmp = home.join("tmp");
    std::fs::create_dir_all(&dir)?;
    os::by(owner, || std::fs::create_dir_all(&tmp))?;
    if let Some(p) = log.parent() { std::fs::create_dir_all(p)?; }
    let q = |p: &Path| format!("\"{}\"", p.to_string_lossy());
    let mut s = String::from("; Generated by SORA PANEL. Change these values in the panel.\n[PHP]\n");
    for (k, d) in defaults() {
        let v = settings[k].as_str().filter(|v| valid_setting(k, v)).unwrap_or(&d);
        s += &format!("{k} = {v}\n");
    }
    // The trailing slash keeps "homes/bob" from also matching "homes/bobby".
    if !settings.b("tools") { s += &format!("open_basedir = \"{}{}\"\n", home.to_string_lossy(), if cfg!(windows) { "\\\\" } else { "/" }); }
    s += &format!("disable_functions = {}\n", disabled(app, owner, settings));
    s += &format!("upload_tmp_dir = {0}\nsys_temp_dir = {0}\nsession.save_path = {0}\n", q(&tmp));
    // On Linux PHP runs as the customer, so errors travel to the panel, which writes them down.
    if cfg!(windows) { s += &format!("error_log = {}\n", q(log)); }
    s += "log_errors = On\nexpose_php = Off\nallow_url_include = Off\nenable_dl = Off\nshort_open_tag = Off\ncgi.force_redirect = 0\nvariables_order = GPCS\nsession.cookie_httponly = 1\nsession.use_strict_mode = 1\nopcache.enable = 1\nopcache.memory_consumption = 64\nopcache.interned_strings_buffer = 8\nopcache.max_accelerated_files = 10000\nopcache.revalidate_freq = 2\nrealpath_cache_size = 4096K\nrealpath_cache_ttl = 600\nmysqli.allow_local_infile = Off\nuser_ini.filename =\n";
    s += "sendmail_from = \"noreply@localhost\"\n";
    #[cfg(windows)]
    {
        let ext = root(app).join(version).join("ext");
        s += &format!("SMTP = 127.0.0.1\nsmtp_port = {}\nextension_dir = {}\n", app.cfg.smtp_port, q(&ext));
        for e in EXTENSIONS {
            if ext.join(format!("php_{e}.dll")).exists() { s += &format!("extension={e}\n"); }
        }
        if ext.join("php_opcache.dll").exists() { s += "zend_extension=opcache\n"; }
        let ca = app.cfg.runtime().join("cacert.pem");
        if ca.exists() { s += &format!("curl.cainfo = {0}\nopenssl.cafile = {0}\n", q(&ca)); }
    }
    // The packages on Linux bring one file per extension, which PHP reads by itself.
    #[cfg(unix)]
    {
        // PHP reads these instead of the folder of the package, so each website loads only what it chose.
        let conf = dir.join("conf.d");
        let _ = std::fs::remove_dir_all(&conf);
        std::fs::create_dir_all(&conf)?;
        for e in chosen(&extensions(version), settings) { std::fs::write(conf.join(format!("{:02}-{}.ini", e.prio, e.name)), &e.text)?; }
        s += "session.gc_probability = 1\nsession.gc_divisor = 100\n";
        if let Ok(me) = std::env::current_exe() { s += &format!("sendmail_path = \"'{}' sendmail --port {} -t -i\"\n", me.display(), app.cfg.smtp_port); }
        if !super::mysql::external(app) { let k = q(&super::mysql::socket(app)); s += &format!("mysqli.default_socket = {k}\npdo_mysql.default_socket = {k}\n"); }
    }
    let f = dir.join("php.ini");
    std::fs::write(&f, s)?;
    #[cfg(unix)]
    os::publish(&dir)?;
    Ok(f)
}

struct Line(Arc<Pool>);
impl Line {
    fn join(p: &Arc<Pool>) -> Option<Self> {
        let l = Line(p.clone());
        (p.waiting.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 200).then_some(l)
    }
}
impl Drop for Line { fn drop(&mut self) { self.0.waiting.fetch_sub(1, std::sync::atomic::Ordering::Relaxed); } }

impl Pools {
    pub async fn lease(&self, app: &S, site: &super::web::Site) -> anyhow::Result<Lease> {
        let pool = {
            let mut m = self.0.lock().unwrap();
            match m.get(&site.id) {
                Some(p) => p.clone(),
                None => {
                    let v = pick(app, &site.php_version).context("PHP version is not installed")?;
                    let ini = write_ini(app, site.owner, &site.key(), &v, &site.home, &site.php_settings, &app.cfg.logs().join(site.key()).join("php-error.log"))?;
                    let n = super::options::PHP_WORKERS.get() as usize;
                    let p = Arc::new(Pool { idle: Default::default(), sem: Arc::new(Semaphore::new(n)), exe: program(app, &v, true), ini, size: n, owner: site.owner, used: Mutex::new(Instant::now()), starting: Default::default(), waiting: Default::default() });
                    m.insert(site.id, p.clone());
                    p
                }
            }
        };
        // A queue that no visitor would wait through only makes a flood worse.
        let Some(_in_line) = Line::join(&pool) else { bail!("too many requests are waiting for PHP") };
        let permit = tokio::time::timeout(Duration::from_secs(30), pool.sem.clone().acquire_owned()).await.context("all PHP workers are busy")??;
        *pool.used.lock().unwrap() = Instant::now();
        #[cfg(unix)]
        {
            // The one php-cgi of the website, started again when it has ended.
            let live = |pool: &Pool| {
                let mut m = pool.idle.lock().unwrap();
                if m.first_mut().is_some_and(|w| !matches!(w.child.try_wait(), Ok(None))) { m.clear() }
                m.first().map(|w| w.addr.clone())
            };
            let addr = match live(&pool) {
                Some(a) => a,
                None => {
                    let _one = pool.starting.lock().await;
                    match live(&pool) {
                        Some(a) => a,
                        None => { let w = spawn(app, &pool).await?; let a = w.addr.clone(); pool.idle.lock().unwrap().push(w); a }
                    }
                }
            };
            return Ok(Lease { addr, worker: None, pool, _permit: permit });
        }
        #[cfg(windows)]
        loop {
            let w = pool.idle.lock().unwrap().pop();
            match w {
                Some(mut w) => if w.child.try_wait()?.is_none() { return Ok(Lease { addr: w.addr, worker: Some(w), pool, _permit: permit }) },
                None => break,
            }
        }
        #[cfg(windows)]
        {
            let w = spawn(app, &pool).await?;
            Ok(Lease { addr: w.addr, worker: Some(w), pool, _permit: permit })
        }
    }
    /// Forget a site's pool so the next request picks up new settings.
    pub fn reset(&self, id: i64) { self.0.lock().unwrap().remove(&id); }
    pub fn reset_all(&self) { self.0.lock().unwrap().clear(); }
    pub fn reap(&self) {
        let mut m = self.0.lock().unwrap();
        m.retain(|_, p| {
            let mut i = p.idle.lock().unwrap();
            let quiet = p.used.lock().unwrap().elapsed() >= Duration::from_secs(120) && p.sem.available_permits() == p.size;
            i.retain(|w| if cfg!(unix) { !quiet } else { w.last.elapsed() < Duration::from_secs(120) });
            !(i.is_empty() && p.sem.available_permits() == p.size)
        });
    }
    pub fn stats(&self) -> Value {
        let m = self.0.lock().unwrap();
        let busy = |p: &Pool| p.size - p.sem.available_permits();
        json!({"pools": m.len(), "workers": m.values().map(|p| if cfg!(unix) { if p.idle.lock().unwrap().is_empty() { 0 } else { p.size } } else { p.idle.lock().unwrap().len() + busy(p) }).sum::<usize>(), "busy": m.values().map(|p| busy(p)).sum::<usize>()})
    }
}

impl Lease {
    pub async fn connect(&self) -> std::io::Result<line::Stream> {
        line::connect(&self.addr).await
    }
    /// Hand a healthy worker back to the pool.
    pub fn done(mut self) {
        *self.pool.used.lock().unwrap() = Instant::now();
        if let Some(mut w) = self.worker.take() {
            w.uses += 1;
            w.last = Instant::now();
            if w.uses < 500 { self.pool.idle.lock().unwrap().push(w) }
        }
    }
}

/// PHP takes over a socket that already listens, so there is nothing to wait for.
#[cfg(unix)]
async fn spawn(app: &S, pool: &Pool) -> anyhow::Result<Worker> {
    let addr = app.cfg.data_dir.join("run").join(format!("{}.sock", crate::secret::random(12)));
    let l = std::os::unix::net::UnixListener::bind(&addr).with_context(|| format!("cannot listen on {}", addr.display()))?;
    let mut c = super::command(&pool.exe);
    // php-cgi starts the workers and starts a new one after 500 requests, which keeps leaks small.
    if let Some(d) = pool.ini.parent() { c.env("PHP_INI_SCAN_DIR", d.join("conf.d")); }
    c.arg("-c").arg(&pool.ini).env("PHP_FCGI_CHILDREN", pool.size.to_string()).env("PHP_FCGI_MAX_REQUESTS", "500")
        .stdin(std::os::fd::OwnedFd::from(l)).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    os::run_as(&mut c, pool.owner);
    super::limits::prepare(app, pool.owner, &mut c)?;
    match c.spawn() {
        Ok(child) => { let all = os::Group::of(&child); Ok(Worker { child, addr, uses: 0, last: Instant::now(), _all: all }) }
        Err(e) => {
            let _ = std::fs::remove_file(&addr);
            bail!("cannot start {}: {e}", pool.exe.display())
        }
    }
}
#[cfg(windows)]
async fn spawn(app: &S, pool: &Pool) -> anyhow::Result<Worker> {
    for _ in 0..3 {
        let port = std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
        let mut c = super::command(&pool.exe);
        c.arg("-b").arg(format!("127.0.0.1:{port}")).arg("-c").arg(&pool.ini)
            .env("PHP_FCGI_MAX_REQUESTS", "0").env("FCGI_WEB_SERVER_ADDRS", "127.0.0.1")
            .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        let mut child = c.spawn().with_context(|| format!("cannot start {}", pool.exe.display()))?;
        super::limits::hold(app, pool.owner, &child)?;
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(10) {
            if let Some(st) = child.try_wait()? {
                tracing::warn!("php-cgi exited during start: {st}");
                break;
            }
            if line::connect(&port).await.is_ok() {
                return Ok(Worker { child, addr: port, uses: 0, last: Instant::now() });
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
    bail!("php-cgi.exe did not start. It needs the Microsoft Visual C++ Redistributable")
}

/// Run a script from the command line for a scheduled task.
pub fn cli(app: &S, user: &Value, version: &str, script: &Path) -> anyhow::Result<tokio::process::Command> {
    let v = pick(app, version).context("PHP is not installed")?;
    let id = format!("u{}", user.i("id"));
    let home = app.cfg.home(&user.s("username"));
    let ini = write_ini(app, user.i("id"), &id, &v, &home, &json!({"max_execution_time": "300"}), &app.cfg.logs().join(&id).join("php-error.log"))?;
    let mut c = super::command(&program(app, &v, false));
    if cfg!(unix) { c.env("HOME", &home).env("USER", user.s("username")).env("LOGNAME", user.s("username")).env("TMPDIR", home.join("tmp")); }
    if let Some(d) = ini.parent().filter(|_| cfg!(unix)) { c.env("PHP_INI_SCAN_DIR", d.join("conf.d")); }
    os::run_as(&mut c, user.i("id"));
    c.arg("-c").arg(ini).arg("-f").arg(script).current_dir(script.parent().unwrap_or(&home));
    Ok(c)
}
