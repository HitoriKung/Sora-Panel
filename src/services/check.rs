//! Finds out why a website does not work, says so in plain words and repairs what can be repaired.
use super::{apps as sup, php, web};
use crate::{db::J, error::*, os, paths, state::S};
use rusqlite::params;
use serde_json::{json, Value};
use std::{collections::HashSet, net::{IpAddr, SocketAddr}, path::{Path, PathBuf}, time::Duration};

/// level: good, note, warn or bad. fix: what `repair` is called with.
struct Report(Vec<Value>);
impl Report {
    fn add(&mut self, level: &str, topic: &str, title: impl Into<String>, text: impl Into<String>, fix: Option<(&str, &str)>) {
        self.0.push(json!({"level": level, "topic": topic, "title": title.into(), "text": text.into(), "fix": fix.map(|f| f.0), "label": fix.map(|f| f.1)}));
    }
    fn link(&mut self, to: String) { if let Some(v) = self.0.last_mut() { v["link"] = json!(to); } }
}

fn port(p: u16, usual: u16) -> String { if p == usual { String::new() } else { format!(":{p}") } }
async fn addresses(name: &str) -> Vec<IpAddr> {
    let look = tokio::net::lookup_host((name.to_string(), 80));
    tokio::time::timeout(Duration::from_secs(6), look).await.ok().and_then(|r| r.ok()).map(|v| v.map(|a| a.ip().to_canonical()).collect::<HashSet<_>>().into_iter().collect()).unwrap_or_default()
}
/// Networks of Cloudflare, behind which the own address does not show.
fn cloudflare(ip: &IpAddr) -> bool {
    ["173.245.48.0/20", "103.21.244.0/22", "103.22.200.0/22", "103.31.4.0/22", "141.101.64.0/18", "108.162.192.0/18", "190.93.240.0/20", "188.114.96.0/20", "197.234.240.0/22", "198.41.128.0/17", "162.158.0.0/15", "104.16.0.0/13", "104.24.0.0/14", "172.64.0.0/13", "131.0.72.0/22",
        "2400:cb00::/32", "2606:4700::/32", "2803:f800::/32", "2405:b500::/32", "2405:8100::/32", "2a06:98c0::/29", "2c0f:f248::/32"].iter().filter_map(|c| crate::state::parse_cidr(c)).any(|(n, l)| crate::state::in_net(*ip, n, l))
}

pub async fn run(app: &S, d: &Value) -> Result<Value, E> {
    let mut r = Report(vec![]);
    let (id, uid, name, mode) = (d.i("id"), d.i("user_id"), d.s("name"), d.s("mode"));

    // ---- The account ----
    if d["status"] != "active" || !app.account_active(uid) { r.add("bad", "hosting", "The website is suspended", "Visitors see a notice instead of the website. Your hosting provider can activate it again.", None) }
    else if app.over_bandwidth.read().unwrap().contains(&uid) { r.add("bad", "hosting", "The traffic of this month is used up", "The website is closed until the next month or until the plan is changed.", None) }
    if d.b("closed") { r.add("note", "hosting", "Maintenance mode is on", "Visitors see the maintenance page.", Some(("open", "Open the website again"))) }
    if app.quota(uid).is_some_and(|q| q > 0 && app.used(uid) as f64 > q as f64 * 0.97) {
        r.add("bad", "hosting", "The disk space is full", "Uploads, emails and databases can fail. Delete files that are no longer needed, or choose a larger plan.", None);
        r.link(format!("#/files/{uid}/"));
    }

    // ---- The name ----
    let own = app.db.setting("server_ip");
    let ips = addresses(&name).await;
    let text = ips.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(", ");
    let mut reach = true;
    if ips.is_empty() {
        reach = false;
        r.add("bad", "dns", "The domain leads nowhere yet", if own.is_empty() { format!("No address was found for {name}. Set the name servers of this server at your registrar. A change can take some hours.") } else { format!("No address was found for {name}. Set the name servers of this server at your registrar, or add an A record with the value {own}. A change can take some hours.") }, None);
        r.link(format!("#/dns/{}", if d["kind"] == "subdomain" { d.i("parent_id") } else { id }));
    } else if ips.iter().all(cloudflare) {
        r.add("good", "dns", "The domain goes through Cloudflare", "The address of this server does not show, which is normal there.", None);
    } else if !own.is_empty() && !ips.iter().any(|i| i.to_string() == own) {
        reach = false;
        r.add("bad", "dns", "The domain leads to another server", format!("{name} points to {text}, but this server has the address {own}. Change the A record where the DNS of the domain is managed."), None);
    } else {
        r.add("good", "dns", "The domain leads to this server", text, None);
    }

    // ---- HTTPS ----
    let left = d.s("ssl_expires").get(..10).and_then(|t| t.parse::<chrono::NaiveDate>().ok()).map(|t| (t - chrono::Utc::now().date_naive()).num_days());
    let get = if reach { Some(("certificate", "Get a certificate")) } else { None };
    match d.s("ssl_type").as_str() {
        "" => r.add("warn", "https", "The website has no HTTPS", if reach { "Browsers call it not secure. A certificate is free." } else { "A free certificate can be requested as soon as the domain leads to this server." }, get),
        _ if left.is_some_and(|l| l < 0) => r.add("bad", "https", "The certificate has expired", "Browsers stop visitors with a warning.", get),
        "self-signed" => r.add("warn", "https", "Browsers do not trust the certificate", "It is self-signed, so visitors see a warning first.", get),
        _ => {
            if left.is_some_and(|l| l < 14) { r.add("warn", "https", format!("The certificate ends in {} days", left.unwrap_or(0)), "It should have been renewed by now.", get) } else { r.add("good", "https", "The certificate is valid", "", None) }
            if !d.b("force_https") { r.add("note", "https", "Visitors can still use HTTP", "The website does not send them to the secure address.", Some(("https", "Always use HTTPS"))) }
        }
    }

    // ---- Files and programs ----
    if mode == "proxy" { program(app, d, &mut r) }
    if mode == "php" || mode == "static" { files(app, d, &mut r).await? }
    if mode == "php" {
        match php::pick(app, &d.s("php_version")) {
            None => r.add("bad", "php", "PHP is not installed on this server", "An administrator can install it on the software page.", None),
            Some(v) if !d.s("php_version").is_empty() && v != d.s("php_version") => r.add("bad", "php", format!("PHP {} is no longer installed", d.s("php_version")), "Choose another version for this website.", Some(("php", "Use the newest version"))),
            _ => {}
        }
        errors(app, d, &mut r);
    }

    // ---- Does it answer? ----
    if d["status"] == "active" && app.account_active(uid) { answer(app, d, &mut r).await }
    let order = |v: &Value| match v["level"].as_str() { Some("bad") => 0, Some("warn") => 1, Some("note") => 2, _ => 3 };
    r.0.sort_by_key(order);
    Ok(json!({"items": r.0, "at": chrono::Utc::now().timestamp()}))
}

fn program(app: &S, d: &Value, r: &mut Report) {
    let a = app.db.row("SELECT * FROM apps WHERE id=?", [d.i("app_id")]).ok().flatten();
    let Some(a) = a else { return r.add("bad", "app", "No application is connected", "Choose one in the hosting settings of this website.", None) };
    let (state, _) = sup::status(app, a.i("id"));
    let last = || super::super::api::tail(&sup::log_file(app, a.i("id"))).lines().rev().find(|l| !l.trim().is_empty() && !l.starts_with("---")).unwrap_or("").chars().take(300).collect::<String>();
    match state.as_str() {
        "running" => {
            let on = std::net::TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], a.i("port") as u16)), Duration::from_millis(800)).is_ok();
            if on { r.add("good", "app", "The application is running", a.s("name"), None) } else { r.add("bad", "app", "The application runs, but does not listen", format!("It must listen on the port in the PORT variable, which is {} here.", a.s("port")), Some(("restart", "Restart the application"))) }
        }
        "installing" | "starting" => r.add("note", "app", "The application is being installed", "Check again when it is running.", None),
        "stopped" => r.add("bad", "app", "The application is off", a.s("name"), Some(("start", "Start the application"))),
        _ => r.add("bad", "app", "The application keeps stopping", last(), Some(("restart", "Restart the application"))),
    }
    r.link(format!("#/app/{}/console", a.i("id")));
}

fn root_of(app: &S, d: &Value) -> Result<PathBuf, E> { paths::target(&app.cfg.home(&d.s("owner")), &d.s("docroot")) }
/// Files and folders the website cannot use, and those that everybody on the server may change.
#[cfg(unix)]
fn rights(root: &Path, repair: bool) -> (Vec<String>, Vec<String>) {
    use std::os::unix::fs::PermissionsExt;
    let (mut closed, mut open) = (vec![], vec![]);
    // A folder is opened before the walk goes into it, so a repair reaches everything in one go.
    let mut todo = vec![root.to_path_buf()];
    let mut n = 0;
    while let Some(p) = todo.pop() {
        n += 1;
        if n > 200_000 { break }
        let Ok(m) = std::fs::symlink_metadata(&p) else { continue };
        if m.file_type().is_symlink() { continue }
        let mode = m.permissions().mode() & 0o777;
        let need = if m.is_dir() { 0o700 } else { 0o400 };
        let (shut, wide) = (mode & need != need, mode & 0o002 != 0);
        if shut || wide {
            (if shut { &mut closed } else { &mut open }).push(paths::rel(root, &p));
            if repair { let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(if m.is_dir() { 0o755 } else if mode & 0o100 != 0 { 0o755 } else { 0o644 })); }
        }
        if m.is_dir() { todo.extend(std::fs::read_dir(&p).into_iter().flatten().flatten().map(|e| e.path())) }
    }
    (closed, open)
}
#[cfg(not(unix))]
fn rights(_: &Path, _: bool) -> (Vec<String>, Vec<String>) { (vec![], vec![]) }

async fn files(app: &S, d: &Value, r: &mut Report) -> Result<(), E> {
    let (uid, home, docroot, mode) = (d.i("user_id"), app.cfg.home(&d.s("owner")), d.s("docroot"), d.s("mode"));
    let seen = os::work(uid, move || {
        let root = paths::existing(&home, &docroot).ok().filter(|p| p.is_dir())?;
        let there = |n: &str| root.join(n).is_file();
        let index = there("index.html") || there("index.htm") || mode == "php" && there("index.php");
        let rules = std::fs::read_to_string(root.join(".htaccess")).unwrap_or_default().to_lowercase();
        Some((index, rules, there("index.php"), rights(&root, false)))
    }).await?;
    let at = format!("#/files/{uid}/{}", percent_encoding::utf8_percent_encode(&d.s("docroot"), percent_encoding::NON_ALPHANUMERIC));
    let Some((index, rules, index_php, (closed, open))) = seen else {
        r.add("bad", "files", "The website folder is missing", d.s("docroot"), Some(("folder", "Create the folder")));
        return Ok(());
    };
    if !index && !d.b("listing") { r.add("bad", "files", "There is no start page", "Upload a file named index.html or index.php into the website folder.", None); r.link(at.clone()) }
    let some = |v: &[String]| format!("{}{}", v.iter().take(4).map(|p| if p.is_empty() { "/".to_string() } else { p.clone() }).collect::<Vec<_>>().join(", "), if v.len() > 4 { ", …" } else { "" });
    if !closed.is_empty() { r.add("bad", "files", format!("{} files or folders cannot be read", closed.len()), some(&closed), Some(("rights", "Repair the permissions"))) }
    if !open.is_empty() { r.add("warn", "files", format!("Everybody may change {} files or folders", open.len()), some(&open), Some(("rights", "Repair the permissions"))) }
    if closed.is_empty() && open.is_empty() && index { r.add("good", "files", "Files and permissions are fine", "", None) }
    if rules.contains("rewriterule") && index_php && !d.b("rewrite") && d["mode"] == "php" { r.add("warn", "files", "Clean links are turned off", "The .htaccess file asks for them. This server does not read that file, but has a setting of its own.", Some(("rewrite", "Turn on clean links"))) }
    if rules.contains("deny from") || rules.contains("require all denied") || rules.contains("authtype") { r.add("note", "files", "The .htaccess file protects something", "This server does not read that file. Use protected folders instead.", None); r.link(format!("#/site/{}/protect", d.i("id"))) }
    Ok(())
}

/// The last serious PHP error in plain words: (title, what to do, repair).
fn explain(line: &str) -> (&'static str, &'static str, Option<(&'static str, &'static str)>) {
    let l = line.to_lowercase();
    let is = |w: &str| l.contains(w);
    if is("allowed memory size") { ("A page needs more memory than PHP may use", "Raise the memory limit, or look for a plugin that uses too much.", Some(("memory", "Raise the memory limit"))) }
    else if is("maximum execution time") { ("A page takes too long", "Allow a longer run time, or find out what the page waits for.", Some(("time", "Allow more time"))) }
    else if is("access denied for user") { ("The database refuses the password", "User name or password in the configuration file of the website are wrong.", None) }
    else if is("unknown database") { ("The database does not exist", "Check the database name in the configuration file of the website.", None) }
    else if is("connection refused") || is("no such file or directory in") && is("mysqli") || is("sqlstate[hy000] [2002]") { ("The database cannot be reached", "Use the MySQL host from the connection details of your account, not localhost.", None) }
    else if is("base table or view not found") || is("doesn't exist") && is("table") { ("A table is missing in the database", "Import the database again or run the installation of the website once more.", None) }
    else if is("parse error") || is("syntax error") { ("A PHP file has a typing mistake", "Open the file at the line that is named here.", None) }
    else if is("call to undefined function") { ("A PHP function is missing", "The PHP version may be too new or too old for this website. Try another version.", None) }
    else if is("permission denied") { ("PHP may not read or write a file", "The permissions are wrong.", Some(("rights", "Repair the permissions"))) }
    else if is("failed to open stream") || is("failed opening required") { ("A file of the website is missing", "Upload the missing file again.", None) }
    else if is("has been disabled for security reasons") { ("The website uses a function that is blocked here", "Programs may not start commands on this server.", None) }
    else { ("A page stopped with an error", "The message below names the file and the line.", None) }
}
fn errors(app: &S, d: &Value, r: &mut Report) {
    let f = app.cfg.logs().join(d.s("id")).join("php-error.log");
    let new = std::fs::metadata(&f).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|e| e.as_secs() < 86400);
    if !new { return r.add("good", "php", "No PHP errors in the last 24 hours", "", None) }
    let text = super::super::api::tail(&f);
    let serious: Vec<&str> = text.lines().filter(|l| ["Fatal error", "Parse error", "Uncaught", "Allowed memory size"].iter().any(|w| l.contains(w))).collect();
    let Some(last) = serious.last() else { return r.add("note", "php", "PHP has written notices", "Nothing serious. They are in the error log.", None) };
    let (title, what, mut fix) = explain(last);
    // Raising something that is already high does not help.
    let set: Value = serde_json::from_str(&d.s("php_settings")).unwrap_or_default();
    if fix.is_some_and(|f| f.0 == "memory") && megabytes(&set.s("memory_limit")) >= 1024 || fix.is_some_and(|f| f.0 == "time") && set.i("max_execution_time") >= 300 { fix = None }
    r.add("bad", "php", title, what, fix);
    let home = app.cfg.home(&d.s("owner")).to_string_lossy().to_string();
    if let Some(v) = r.0.last_mut() {
        let shown = last.replace(&format!("{home}/"), "");
        v["detail"] = json!(shown.chars().take(600).collect::<String>());
        // "… in /path/file.php on line 12" and "… in /path/file.php:12"
        if let Some(rest) = last.rsplit_once(&format!(" in {home}/")).map(|x| x.1) {
            let file = rest.split(" on line ").next().unwrap_or("").split(".php:").next().unwrap_or("").trim().to_string();
            let file = if file.ends_with(".php") || !rest.contains(".php:") { file } else { format!("{file}.php") };
            if paths::clean(&file).is_ok() && !file.is_empty() { v["file"] = json!(file); }
        }
    }
    r.link(format!("#/site/{}/logs", d.i("id")));
}
fn megabytes(s: &str) -> i64 {
    let s = s.trim().to_uppercase();
    let n: i64 = s.trim_end_matches(['M', 'G', 'K']).parse().unwrap_or(0);
    if s.ends_with('G') { n * 1024 } else if s.ends_with('K') { n / 1024 } else if s.ends_with('M') { n } else { n >> 20 }
}

/// Visit the start page the way a browser does, but directly on this server.
async fn answer(app: &S, d: &Value, r: &mut Report) {
    let name = d.s("name");
    let ip: IpAddr = app.cfg.bind.parse().ok().filter(|i: &IpAddr| !i.is_unspecified()).unwrap_or(IpAddr::from([127, 0, 0, 1]));
    let secure = d.b("force_https");
    let (p, u) = if secure { (app.cfg.https_port, format!("https://{name}{}/", port(app.cfg.https_port, 443))) } else { (app.cfg.http_port, format!("http://{name}{}/", port(app.cfg.http_port, 80))) };
    // Only to this server itself, so a certificate that is not valid yet does not matter.
    let c = reqwest::Client::builder().resolve(&name, SocketAddr::new(ip, p)).redirect(reqwest::redirect::Policy::none()).danger_accept_invalid_certs(true).timeout(Duration::from_secs(20)).user_agent("SoraPanel check").build();
    let Ok(c) = c else { return };
    let began = std::time::Instant::now();
    let mut q = c.get(&u);
    if d.b("closed") { q = q.header("cookie", format!("{}={}", web::PASS, d.s("closed_key"))) }
    match q.send().await {
        Err(_) => r.add("bad", "answer", "The website does not answer", "The web server is off, or a page takes longer than 20 seconds.", None),
        Ok(a) => {
            let (code, ms) = (a.status().as_u16(), began.elapsed().as_millis());
            match code {
                500..=599 if d["mode"] == "proxy" && (502..=504).contains(&code) => r.add("bad", "answer", format!("The start page shows an error ({code})"), "The application does not answer.", None),
                500..=599 => r.add("bad", "answer", format!("The start page shows an error ({code})"), "A program of the website stopped. The PHP error above or in the log names the reason.", None),
                404 | 403 => r.add("warn", "answer", format!("The start page shows an error ({code})"), "The website answers, but there is nothing at its start address.", None),
                _ if ms > 3000 => r.add("warn", "answer", "The start page is slow", format!("It took {:.1} seconds on the server itself.", ms as f64 / 1000.0), None),
                _ => r.add("good", "answer", "The website answers", format!("{ms} ms on the server itself"), None),
            }
        }
    }
}

/// Carry out one of the repairs above.
pub async fn repair(app: &S, d: &Value, what: &str) -> Result<(), E> {
    let (id, uid) = (d.i("id"), d.i("user_id"));
    let php_setting = |k: &str, v: String| -> Result<(), E> {
        let mut s: Value = serde_json::from_str(&d.s("php_settings")).unwrap_or_else(|_| json!({}));
        if !s.is_object() { s = json!({}) }
        s[k] = json!(v);
        app.db.exec("UPDATE domains SET php_settings=? WHERE id=?", params![s.to_string(), id])?;
        Ok(())
    };
    let set: Value = serde_json::from_str(&d.s("php_settings")).unwrap_or_default();
    match what {
        "open" => { app.db.exec("UPDATE domains SET closed=0 WHERE id=?", [id])?; }
        "https" => { if d.s("ssl_type").is_empty() { return Err(bad("Add a certificate before turning on HTTPS only")) } app.db.exec("UPDATE domains SET force_https=1 WHERE id=?", [id])?; }
        "rewrite" => { app.db.exec("UPDATE domains SET rewrite=1 WHERE id=?", [id])?; }
        "php" => { app.db.exec("UPDATE domains SET php_version='' WHERE id=?", [id])?; }
        "memory" => {
            let now = megabytes(&set.s("memory_limit"));
            let now = if now > 0 { now } else { megabytes(php::DEFAULTS.iter().find(|x| x.0 == "memory_limit").map(|x| x.1).unwrap_or("128M")) };
            php_setting("memory_limit", format!("{}M", (now * 2).clamp(256, 1024)))?
        }
        "time" => php_setting("max_execution_time", "300".into())?,
        "folder" => { let p = root_of(app, d)?; os::by(uid, || std::fs::create_dir_all(p))?; }
        "rights" => { let p = root_of(app, d)?; os::work(uid, move || rights(&p, true)).await?; }
        "start" | "restart" => {
            let a = d.i("app_id");
            if a <= 0 { return Err(bad("No application is connected")) }
            if !crate::auth::apps_allowed(app, uid) { return Err(forbidden("This plan does not allow running programs")) }
            app.db.exec("UPDATE apps SET enabled=1 WHERE id=? AND user_id=?", [a, uid])?;
            sup::start(app, a);
        }
        _ => return Err(not_found("Unknown action")),
    }
    app.php.reset(id);
    web::reload(app);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plain_words() {
        assert_eq!(explain("PHP Fatal error:  Allowed memory size of 134217728 bytes exhausted").2.unwrap().0, "memory");
        assert_eq!(explain("PHP Parse error: syntax error, unexpected token").0, "A PHP file has a typing mistake");
        assert_eq!((megabytes("128M"), megabytes("1G"), megabytes("134217728")), (128, 1024, 128));
        assert!(cloudflare(&"104.21.5.5".parse().unwrap()) && !cloudflare(&"203.0.113.5".parse().unwrap()));
    }
}
