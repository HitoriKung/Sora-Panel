//! PHP and MariaDB on Debian and Ubuntu come as packages, so security updates arrive with the
//! updates of the system. Several PHP versions side by side come from Ondřej Surý, who also
//! maintains PHP for Debian itself.
use super::{mysql, php};
use crate::{os, state::S};
use anyhow::{bail, Context};
use serde_json::{json, Value};
use std::path::Path;

const LIST: &str = "/etc/apt/sources.list.d/sorapanel-php.sources";
const KEY: &str = "/etc/apt/keyrings/sorapanel-php.gpg";
const VERSIONS: &[&str] = &["8.5", "8.4", "8.3", "8.2", "8.1", "8.0", "7.4"];
/// opcache is part of PHP itself from 8.5 on.
const MODULES: &[&str] = &["cgi", "cli", "bcmath", "bz2", "curl", "gd", "gmp", "intl", "mbstring", "mysql", "opcache", "soap", "sqlite3", "xml", "zip"];
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// ("debian", "trixie")
fn system() -> Option<(String, String)> {
    let f = std::fs::read_to_string("/etc/os-release").ok()?;
    let get = |k: &str| f.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')).map(|v| v.trim_matches('"').to_string());
    let (id, code) = (get("ID")?, get("VERSION_CODENAME")?);
    (matches!(id.as_str(), "debian" | "ubuntu") && code.bytes().all(|b| b.is_ascii_lowercase())).then_some((id, code))
}
/// Which of these packages can be installed, with their version.
async fn offered(names: &[String]) -> Vec<(String, String)> {
    let Ok(o) = super::command(Path::new("/usr/bin/apt-cache")).env("LC_ALL", "C").arg("policy").args(names).output().await else { return vec![] };
    let (mut v, mut name) = (vec![], String::new());
    for l in String::from_utf8_lossy(&o.stdout).lines() {
        if !l.starts_with(' ') { name = l.trim_end_matches(':').into() } else if let Some(c) = l.trim().strip_prefix("Candidate: ") {
            if c != "(none)" { v.push((name.clone(), c.to_string())) }
        }
    }
    v
}

pub async fn available() -> Value {
    if system().is_none() || os::has("apt-get").is_none() { return json!({"php": [], "error": "PHP can be installed from here on Debian and Ubuntu only"}) }
    let have = offered(&VERSIONS.iter().map(|v| format!("php{v}-cgi")).collect::<Vec<_>>()).await;
    let known = Path::new(LIST).exists();
    // Before the first installation the server does not know the other versions yet.
    let php: Vec<Value> = VERSIONS.iter().filter_map(|b| {
        let v = have.iter().find(|(n, _)| *n == format!("php{b}-cgi")).map(|(_, v)| v.split(['-', '+', '~']).next().unwrap_or("").trim_start_matches(|c| c != '7' && c != '8').to_string());
        (v.is_some() || !known).then(|| json!({"branch": b, "version": v.unwrap_or(b.to_string())}))
    }).collect();
    json!({"php": php, "error": ""})
}

async fn apt(args: &[&str], note: impl FnMut(u8, &str)) -> anyhow::Result<()> {
    let mut all = vec!["-y", "-q", "-o", "APT::Status-Fd=1", "-o", "DPkg::Lock::Timeout=300", "-o", "Dpkg::Options::=--force-confdef", "-o", "Dpkg::Options::=--force-confold"];
    all.extend(args);
    os::apt("apt-get", &all, note).await
}
fn note<'a>(app: &'a S, job: &'a str) -> impl FnMut(u8, &str) + 'a {
    move |p, m| app.job(job, "running", p.clamp(5, 92), m)
}

/// Make all PHP versions known to the server.
async fn repository(app: &S, job: &str) -> anyhow::Result<()> {
    if Path::new(LIST).exists() { return Ok(()) }
    let (id, code) = system().context("this needs Debian or Ubuntu")?;
    app.job(job, "running", 3, "Adding the PHP package source");
    if id == "ubuntu" {
        apt(&["update"], |_, _| ()).await?;
        apt(&["install", "--no-install-recommends", "software-properties-common"], note(app, job)).await?;
        os::apt("add-apt-repository", &["-y", "--no-update", "ppa:ondrej/php"], |_, _| ()).await?;
        place(b"# The packages come from ppa:ondrej/php. This file tells SORA PANEL that it was added.\n", LIST).await?;
    } else {
        let key = app.http.get("https://packages.sury.org/php/apt.gpg").send().await?.error_for_status()?.bytes().await?;
        if key.len() < 500 || key.len() > 100_000 { bail!("the key of the PHP package source is not usable") }
        place(&key, KEY).await?;
        place(format!("# PHP versions for SORA PANEL\nTypes: deb\nURIs: https://packages.sury.org/php/\nSuites: {code}\nComponents: main\nSigned-By: {KEY}\n").as_bytes(), LIST).await?;
    }
    if let Err(e) = apt(&["update"], |_, _| ()).await {
        let _ = os::apt("rm", &["-f", LIST], |_, _| ()).await;
        return Err(e.context("the PHP package source"));
    }
    Ok(())
}
/// Put a file into /etc, which the service itself cannot write to.
async fn place(data: &[u8], to: &str) -> anyhow::Result<()> {
    let text = { use base64::Engine; base64::engine::general_purpose::STANDARD.encode(data) };
    os::apt("sh", &["-c", "mkdir -p \"$(dirname \"$2\")\" && printf %s \"$1\" | base64 -d > \"$2\" && chmod 644 \"$2\"", "sh", &text, to], |_, _| ()).await
}

pub async fn install(app: &S, what: &str) -> anyhow::Result<()> {
    anyhow::ensure!(os::root(), "the panel must run as root to install programs");
    let _turn = match TURN.try_lock() {
        Ok(t) => t,
        Err(_) => { app.job(what, "running", 0, "Waiting for the other installation"); TURN.lock().await }
    };
    if let Some(v) = what.strip_prefix("php-") {
        anyhow::ensure!(VERSIONS.contains(&v), "this PHP version is not available");
        repository(app, what).await?;
        app.job(what, "running", 5, "Reading the package list");
        apt(&["update"], |_, _| ()).await?;
        let names = offered(&MODULES.iter().map(|m| format!("php{v}-{m}")).collect::<Vec<_>>()).await;
        if names.is_empty() { bail!("PHP {v} is not available for this system") }
        let mut args = vec!["install", "--no-install-recommends"];
        args.extend(names.iter().map(|n| n.0.as_str()));
        apt(&args, note(app, what)).await?;
        anyhow::ensure!(php::versions(app).iter().any(|x| x == v), "PHP {v} was installed but cannot be found");
        app.php.reset_all();
    } else {
        if mysql::bin(app, "mariadbd").is_none() {
            // The panel runs the database itself, so the one of the package never starts.
            app.job(what, "running", 3, "Reading the package list");
            os::apt("systemctl", &["mask", "mariadb.service"], |_, _| ()).await?;
            apt(&["update"], |_, _| ()).await?;
            apt(&["install", "--no-install-recommends", "mariadb-server", "mariadb-client"], note(app, what)).await?;
        } else if os::apt("systemctl", &["is-active", "--quiet", "mariadb.service"], |_, _| ()).await.is_ok() {
            bail!("this server already runs a MariaDB of its own. Stop it, or connect to it under Settings");
        } else {
            super::stop(app, "mysql").await;
            apt(&["update"], |_, _| ()).await?;
            apt(&["install", "--no-install-recommends", "--only-upgrade", "mariadb-server", "mariadb-client"], note(app, what)).await?;
        }
        app.job(what, "running", 93, "Preparing the database server");
        super::start(app, "mysql").await.map_err(|e| anyhow::anyhow!(e))?;
    }
    Ok(())
}
/// Extensions that are not part of a new PHP, with what they are for.
pub const EXTRA: &[(&str, &str)] = &[
    ("apcu", "Fast memory cache inside PHP"), ("redis", "Connects to Redis"), ("memcached", "Connects to Memcached"), ("imagick", "Pictures with ImageMagick"),
    ("mongodb", "Connects to MongoDB"), ("pgsql", "Connects to PostgreSQL"), ("igbinary", "Compact storage of PHP data"), ("msgpack", "MessagePack format"),
    ("ldap", "Signs in against LDAP and Active Directory"), ("imap", "Reads mailboxes over IMAP"), ("yaml", "Reads and writes YAML"), ("uuid", "Creates UUIDs"),
    ("ssh2", "Connects to other servers over SSH"), ("tidy", "Cleans up HTML"), ("xdebug", "Debugger for developers. Makes websites slower"),
];
/// Extensions of EXTRA that this version could still get.
pub async fn extras(v: &str, have: &[php::Ext]) -> Vec<Value> {
    if system().is_none() { return vec![] }
    let missing: Vec<&(&str, &str)> = EXTRA.iter().filter(|(n, _)| !have.iter().any(|e| e.name == *n)).collect();
    let can = offered(&missing.iter().map(|(n, _)| format!("php{v}-{n}")).collect::<Vec<_>>()).await;
    missing.iter().filter(|(n, _)| can.iter().any(|(p, _)| *p == format!("php{v}-{n}"))).map(|(n, about)| json!({"name": n, "about": about})).collect()
}
pub async fn extension(app: &S, v: &str, name: &str) -> anyhow::Result<()> {
    anyhow::ensure!(os::root(), "the panel must run as root to install programs");
    anyhow::ensure!(VERSIONS.contains(&v) && EXTRA.iter().any(|e| e.0 == name), "this extension is not available");
    let job = format!("phpext-{v}");
    let _turn = TURN.lock().await;
    app.job(&job, "running", 5, "Reading the package list");
    apt(&["update"], |_, _| ()).await?;
    apt(&["install", "--no-install-recommends", &format!("php{v}-{name}")], note(app, &job)).await?;
    app.php.reset_all();
    Ok(())
}
/// Python (with the part that makes a separate environment for every application) or Go.
pub async fn language(app: &S, name: &str) -> anyhow::Result<()> {
    anyhow::ensure!(os::root(), "the panel must run as root to install programs");
    let _turn = TURN.lock().await;
    app.job(name, "running", 5, "Reading the package list");
    apt(&["update"], |_, _| ()).await?;
    let list: &[&str] = if name == "go" { &["golang-go"] } else { &["python3", "python3-venv"] };
    apt(&[&["install", "--no-install-recommends"], list].concat(), note(app, name)).await
}
pub async fn remove(v: &str) -> anyhow::Result<()> {
    let _turn = TURN.lock().await;
    apt(&["purge", &format!("php{v}-*")], |_, _| ()).await
}
