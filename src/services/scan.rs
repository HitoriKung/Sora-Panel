//! Looks for programs that attackers leave behind on websites, and for PHP files that have changed.
//! It judges by patterns that honest software hardly ever has. Nothing is deleted on its own.
use super::notify;
use crate::{db::J, os, paths, secret, state::S};
use rusqlite::params;
use serde_json::{json, Value};
use std::{collections::HashMap, io::Read, path::{Path, PathBuf}};

const BIG: u64 = 3 << 20;
const SKIP: &[&str] = &["node_modules", ".git", ".venv", ".next", "__pycache__", ".trash"];
const DAY: i64 = 86400;

fn ext(name: &str) -> &str { name.rsplit_once('.').map(|e| e.1).unwrap_or("") }
fn program(name: &str) -> bool { matches!(ext(name), "php" | "phtml" | "phar" | "php3" | "php4" | "php5" | "php7" | "php8" | "inc") }
fn picture(name: &str) -> bool { matches!(ext(name), "jpg" | "jpeg" | "png" | "gif" | "ico" | "webp" | "bmp") }

/// Lower case, without spaces except between two words, without the "@" that hides errors, and without comments if wanted.
fn squeeze(text: &str, comments: bool) -> String {
    let (b, mut out, mut i, mut gap) = (text.as_bytes(), Vec::with_capacity(text.len()), 0, false);
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    while i < b.len() {
        if !comments && b[i..].starts_with(b"/*") {
            if let Some(n) = b[i + 2..].windows(2).position(|w| w == b"*/") { i += n + 4; gap = true; continue }
        }
        if b[i].is_ascii_whitespace() || b[i] == b'@' { gap = true } else {
            if gap && word(b[i]) && out.last().is_some_and(|c| word(*c)) { out.push(b' ') }
            gap = false;
            out.push(b[i].to_ascii_lowercase());
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
/// Is `word` a function of its own here, not the end of a longer name?
fn calls<'a>(s: &'a str, word: &'a str) -> impl Iterator<Item = &'a str> + 'a {
    s.match_indices(word).filter(move |(i, _)| { let b = &s.as_bytes()[..*i]; !b.last().is_some_and(|c| c.is_ascii_alphanumeric() || b"_$".contains(c)) && !b.ends_with(b"->") && !b.ends_with(b"::") }).map(move |(i, _)| &s[i + word.len()..])
}

/// What is wrong with a file: how sure that is, and why in plain words.
pub fn judge(path: &str, data: &[u8]) -> Option<(&'static str, &'static str)> {
    let path = path.to_lowercase();
    let name = path.rsplit('/').next().unwrap_or("");
    let has = |needle: &[u8]| data.windows(needle.len()).any(|w| w == needle);
    if picture(name) {
        return (has(b"<?php") && [&b"eval("[..], b"$_POST", b"$_GET", b"$_REQUEST", b"$_COOKIE", b"base64_decode"].iter().any(|n| has(n))).then_some(("bad", "A picture with a hidden program"));
    }
    if !program(name) { return None }
    // Both ways, because "/*" inside a text is no comment and could hide what follows.
    let text = String::from_utf8_lossy(data);
    patterns(&path, name, data, &squeeze(&text, false)).or_else(|| patterns(&path, name, data, &squeeze(&text, true)))
}
fn patterns(path: &str, name: &str, data: &[u8], s: &str) -> Option<(&'static str, &'static str)> {
    let visitor = ["$_post[", "$_get[", "$_request[", "$_cookie[", "$_server['http_", "$_server[\"http_", "file_get_contents('php://input", "file_get_contents(\"php://input"];
    let opened = |r: &str| visitor.iter().any(|v| r.trim_start_matches(['(', '"', '\'']).starts_with(v));
    if ["filesman", "wso_version", "c99shell", "c99sh_", "r57shell", "b374k", "weevely", "indoxploit", "phpspy", "alfateam", "marijuanashell", "0byt3m1n1"].iter().any(|n| s.contains(n)) {
        return Some(("bad", "A known tool of attackers"));
    }
    for f in ["eval(", "assert(", "system(", "exec(", "shell_exec(", "passthru(", "popen(", "proc_open(", "pcntl_exec(", "create_function('',"] {
        if calls(s, f).any(opened) { return Some(("bad", "Runs commands that a visitor sends")) }
    }
    for f in ["include(", "include_once(", "require(", "require_once(", "include$_", "require$_"] {
        if calls(s, f).any(|r| opened(r) || f.ends_with("$_") && visitor.iter().any(|v| format!("$_{r}").starts_with(v))) { return Some(("bad", "Loads a file that a visitor chooses")) }
    }
    // $_POST['a']($_POST['b'])
    for v in &visitor[..4] {
        if s.match_indices(v).any(|(i, _)| { let r = &s[i + v.len()..]; r.find(']').is_some_and(|e| e < 60 && r[e + 1..].starts_with('(')) }) { return Some(("bad", "Runs commands that a visitor sends")) }
    }
    let hidden = ["base64_decode(", "gzinflate(", "gzuncompress(", "gzdecode(", "str_rot13(", "strrev(", "hex2bin(", "convert_uudecode(", "urldecode(", "rawurldecode(", "pack("];
    if ["eval(", "assert("].iter().any(|f| calls(s, f).any(|r| { let r = r.trim_start_matches(['(', '"', '\'']); let r = r.strip_prefix("?>").map(|r| r.trim_start_matches(['"', '\'', '.'])).unwrap_or(r); hidden.iter().any(|h| r.starts_with(h)) })) {
        return Some(("bad", "Runs a program that is hidden in scrambled text"));
    }
    if calls(s, "eval(").next().is_some() {
        let mut run = 0;
        let long = data.iter().any(|c| { run = if c.is_ascii_alphanumeric() || b"+/=".contains(c) { run + 1 } else { 0 }; run > 1500 });
        if long || s.matches("\\x").count() > 300 { return Some(("warn", "Runs text as a program and holds a long scrambled text")) }
    }
    // Libraries installed by Composer ship such files on purpose: tool settings with a dot, pictures as PHP.
    let library = format!("/{path}").contains("/vendor/");
    let up = ["/wp-content/uploads/", "/uploads/", "/upload/", "/images/", "/img/"].iter().any(|d| format!("/{path}").contains(d));
    if up && !library && s.len() > 120 { return Some(("warn", "A program in a folder for pictures and uploads")) }
    if name.starts_with('.') && !library && s.len() > 40 { return Some(("warn", "A program with a hidden name")) }
    None
}

struct Hit { path: String, hash: String, level: &'static str, reason: &'static str, size: u64, changed: i64 }
/// Read the files of one account with its own rights.
fn walk(home: &Path) -> (u64, HashMap<String, String>, Vec<Hit>) {
    let (mut n, mut known, mut hits) = (0, HashMap::new(), vec![]);
    let all = walkdir::WalkDir::new(home).into_iter().filter_entry(|e| !(e.file_type().is_dir() && (SKIP.contains(&e.file_name().to_string_lossy().as_ref()) || e.depth() == 1 && e.file_name() == "tmp")));
    for e in all.filter_map(|e| e.ok()).filter(|e| e.file_type().is_file()).take(400_000) {
        n += 1;
        let name = e.file_name().to_string_lossy().to_lowercase();
        let Ok(m) = e.metadata() else { continue };
        if !(program(&name) || picture(&name)) || m.len() > BIG { continue }
        let mut data = vec![];
        if std::fs::File::open(e.path()).and_then(|f| f.take(BIG).read_to_end(&mut data)).is_err() { continue }
        let path = paths::rel(home, e.path());
        let found = judge(&path, &data);
        if !program(&name) && found.is_none() { continue }
        let hash = secret::sha256(&data);
        if let Some((level, reason)) = found {
            let changed = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
            hits.push(Hit { path: path.clone(), hash: hash.clone(), level, reason, size: m.len(), changed });
        }
        known.insert(path, hash[..16].to_string());
    }
    (n, known, hits)
}
fn book(app: &S, uid: i64) -> PathBuf { app.cfg.data_dir.join("scans").join(format!("{uid}.json")) }

pub fn forget(app: &S, uid: i64) {
    let _ = std::fs::remove_file(book(app, uid));
    for q in app.db.rows("SELECT id FROM quarantine WHERE user_id=?", [uid]).unwrap_or_default() { let _ = std::fs::remove_file(held(app, q.i("id"))); }
}

/// Files in quarantine are kept by the panel, where no website and no customer can reach them.
fn held(app: &S, id: i64) -> PathBuf { app.cfg.data_dir.join("quarantine").join(id.to_string()) }
/// Take a file out of a website and keep it, so it can come back if it was harmless after all.
pub fn quarantine(app: &S, uid: i64, owner: &str, rel: &str, reason: &str) -> Result<(), crate::error::E> {
    use crate::error::bad;
    let home = app.cfg.home(owner);
    // Opened, read and removed with the rights of the account. As root, a folder swapped for a link at the
    // right moment would have moved any file of the server.
    let (file, mut src) = os::by(uid, || {
        let p = paths::existing(&home, rel)?;
        if !std::fs::symlink_metadata(&p)?.is_file() { return Err(bad("Only files can be put in quarantine")) }
        let mut o = std::fs::File::options();
        o.read(true);
        // No link in the last step, and no waiting for a pipe that nobody writes to.
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::custom_flags(&mut o, libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let f = o.open(&p)?;
        Ok((p, f))
    })?;
    let meta = src.metadata()?;
    if !meta.is_file() { return Err(bad("Only files can be put in quarantine")) }
    let dir = app.cfg.data_dir.join("quarantine");
    std::fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?; }
    let id = app.db.insert("INSERT INTO quarantine(user_id,path,size,reason,at) VALUES(?,?,?,?,?)", params![uid, paths::rel(&home, &file), meta.len() as i64, reason, chrono::Utc::now().timestamp()])?;
    let to = held(app, id);
    let moved = std::fs::File::create(&to).and_then(|mut out| std::io::copy(&mut std::io::Read::take(&mut src, meta.len()), &mut out)).and_then(|_| os::by(uid, || std::fs::remove_file(&file)));
    if let Err(e) = moved { let _ = std::fs::remove_file(&to); app.db.exec("DELETE FROM quarantine WHERE id=?", [id])?; return Err(e.into()) }
    app.db.exec("DELETE FROM scan_hits WHERE user_id=? AND path=?", params![uid, rel])?;
    Ok(())
}
/// Put a file back where it was, owned by the account again.
pub fn restore(app: &S, q: &Value) -> Result<(), crate::error::E> {
    use crate::error::bad;
    let (uid, home) = (q.i("user_id"), app.cfg.home(&q.s("owner")));
    let from = held(app, q.i("id"));
    let mut src = std::fs::File::open(&from).map_err(|_| bad("The file in quarantine is missing"))?;
    os::by(uid, || {
        let target = paths::target(&home, &q.s("path"))?;
        if std::fs::symlink_metadata(&target).is_ok() { return Err(bad("A file with this name exists again. Rename or delete it first.")) }
        if let Some(p) = target.parent() { std::fs::create_dir_all(p)?; }
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&target)?;
        std::io::copy(&mut src, &mut f)?;
        #[cfg(unix)]
        { use std::os::unix::fs::PermissionsExt; f.set_permissions(std::fs::Permissions::from_mode(0o644))?; }
        Ok(())
    })?;
    let _ = std::fs::remove_file(&from);
    app.db.exec("DELETE FROM quarantine WHERE id=?", [q.i("id")])?;
    Ok(())
}
pub fn destroy(app: &S, id: i64) -> Result<(), crate::error::E> {
    let _ = std::fs::remove_file(held(app, id));
    app.db.exec("DELETE FROM quarantine WHERE id=?", [id])?;
    Ok(())
}

/// Check one account. Returns how many suspicious files were not known before.
pub async fn account(app: &S, uid: i64) -> anyhow::Result<usize> {
    let Some(u) = app.db.row("SELECT username FROM users WHERE id=?", [uid])? else { return Ok(0) };
    let home = app.cfg.home(&u.s("username"));
    let now = chrono::Utc::now().timestamp();
    app.db.exec("INSERT INTO scans(user_id,at,status) VALUES(?1,?2,'running') ON CONFLICT(user_id) DO UPDATE SET status='running'", params![uid, now])?;
    let (files, known, hits) = match os::work(uid, move || walk(&home)).await {
        Ok(v) => v,
        Err(e) => { app.db.exec("UPDATE scans SET status='failed' WHERE user_id=?", [uid])?; return Err(e.into()) }
    };
    let file = book(app, uid);
    let before: Option<HashMap<String, String>> = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok());
    let mut changed: Vec<Value> = vec![];
    if let Some(b) = &before {
        for (p, h) in &known { match b.get(p) { None => changed.push(json!({"path": p, "new": true})), Some(o) if o != h => changed.push(json!({"path": p, "new": false})), _ => {} } }
        changed.sort_by_key(|c| c.s("path"));
    }
    let total = changed.len();
    changed.truncate(200);
    std::fs::create_dir_all(file.parent().unwrap())?;
    std::fs::write(&file, serde_json::to_vec(&known)?)?;

    let old = app.db.rows("SELECT id,path,hash FROM scan_hits WHERE user_id=?", [uid])?;
    for o in &old { if !hits.iter().any(|h| h.path == o.s("path")) { app.db.exec("DELETE FROM scan_hits WHERE id=?", [o.i("id")])?; } }
    let mut fresh = 0;
    for h in hits.iter().take(1000) {
        match old.iter().find(|o| o.s("path") == h.path) {
            Some(o) if o.s("hash") == h.hash => continue,
            _ => {}
        }
        fresh += 1;
        // A file that was declared harmless and changes later has to be looked at again.
        app.db.exec("INSERT INTO scan_hits(user_id,path,hash,level,reason,size,changed) VALUES(?1,?2,?3,?4,?5,?6,?7)
            ON CONFLICT(user_id,path) DO UPDATE SET hash=?3,level=?4,reason=?5,size=?6,changed=?7,safe=0,found_at=CURRENT_TIMESTAMP", params![uid, h.path, h.hash, h.level, h.reason, h.size as i64, h.changed])?;
    }
    app.db.exec("UPDATE scans SET at=?,files=?,status='done',changed=? WHERE user_id=?", params![chrono::Utc::now().timestamp(), files as i64, json!({"first": before.is_none(), "total": total, "files": changed}).to_string(), uid])?;
    Ok(fresh)
}

fn turn() -> std::sync::Arc<tokio::sync::Mutex<()>> {
    static T: std::sync::OnceLock<std::sync::Arc<tokio::sync::Mutex<()>>> = std::sync::OnceLock::new();
    T.get_or_init(Default::default).clone()
}
/// Check accounts one after the other. False when a check is already running.
pub fn start(app: &S, ids: Vec<i64>, tell: bool) -> bool {
    let Ok(t) = turn().try_lock_owned() else { return false };
    for id in &ids { let _ = app.db.exec("INSERT INTO scans(user_id,at,status) VALUES(?1,0,'waiting') ON CONFLICT(user_id) DO UPDATE SET status='waiting'", [id]); }
    let app = app.clone();
    tokio::spawn(async move {
        let _t = t;
        let mut bad = vec![];
        for id in ids {
            match account(&app, id).await {
                Ok(0) => {}
                Ok(n) => {
                    let name = app.db.row("SELECT username FROM users WHERE id=?", [id]).ok().flatten().unwrap_or_default().s("username");
                    bad.push(format!("{name}: {n}"));
                    if tell { notify::user_at(&app, id, "Suspicious files on your website", &format!("The daily check found {n} new suspicious files. Open \"Security check\" in the panel to see them."), "security") }
                }
                Err(e) => tracing::warn!("scan of account {id}: {e:#}"),
            }
        }
        if tell && !bad.is_empty() { notify::admins_at(&app, "Suspicious files were found", &format!("New suspicious files per account:\n\n{}", bad.join("\n")), "security") }
    });
    true
}
/// Once a day, unless it is turned off.
pub fn tick(app: &S) {
    if app.db.setting("scan_daily") == "0" { return }
    let now = chrono::Utc::now().timestamp();
    let last = app.db.setting("scan_last").parse::<i64>().unwrap_or(0);
    if last == 0 { let _ = app.db.set_setting("scan_last", &(now - DAY + 900).to_string()); return }
    if now - last < DAY { return }
    let ids = app.db.rows("SELECT id FROM users WHERE status='active'", []).unwrap_or_default().iter().map(|u| u.i("id")).collect();
    if start(app, ids, true) { let _ = app.db.set_setting("scan_last", &now.to_string()); }
}

#[cfg(test)]
mod tests {
    use super::judge;
    #[test]
    fn finds_what_attackers_leave() {
        for (p, t) in [
            ("a/x.php", "<?php @eval($_POST['x']);"), ("a/x.php", "<?php eval /* hi */ (base64_decode('aGk='));"), ("a/x.php", "<?php eval(\"?>\".gzuncompress(base64_decode($a)));"),
            ("a/x.php", "<?php system($_GET[\"c\"]);"), ("a/x.php", "<?php $_POST['a']($_POST['b']);"), ("a/x.php", "<?php $a = ['b' => system($_GET['c'])]; return @ system ( $_GET['c'] );"), ("a/x.php", "<?php include $_GET['page'];"), ("a/x.PHP", "<?php $WSO_VERSION = 1;"),
            ("a/x.jpg", "GIF89a<?php eval($_POST[1]); ?>"),
        ] { assert_eq!(judge(p, t.as_bytes()).map(|j| j.0), Some("bad"), "{t}") }
        assert_eq!(judge("d/wp-content/uploads/2026/a.php", format!("<?php {}", "echo 1;".repeat(30)).as_bytes()).map(|j| j.0), Some("warn"));
    }
    #[test]
    fn leaves_honest_files_alone() {
        for (p, t) in [
            ("a/x.php", "<?php $r = curl_exec($ch); $x = base64_decode($_POST['d']); $s->exec($_POST['q']); $db->exec('x');"), ("a/x.php", "<?php function evaluate($x) { return $x; } evaluate($_POST['a']); retrieval(base64_decode('a'));"),
            ("a/x.php", "<?php include('header.php'); require_once __DIR__ . '/a.php'; $name = $_GET['name']; (strlen($name));"), ("w/wp-content/uploads/index.php", "<?php // Silence is golden."),
            ("a/x.html", "eval($_POST['x'])"), ("a/x.jpg", "just a picture <?php"), ("a/x.php", "<?php if (isset($_GET['a']) && ($_GET['a'])) { assert(is_string($x)); }"),
        ] { assert_eq!(judge(p, t.as_bytes()), None, "{t}") }
    }
}
