//! Looks for programs that attackers leave behind on websites, and for PHP files that have changed.
//! It judges by patterns that honest software hardly ever has. Nothing is deleted on its own.
use super::notify;
use crate::{db::J, os, paths, secret, state::S};
use rusqlite::params;
use serde_json::{json, Value};
use std::{collections::HashMap, io::Read, path::{Path, PathBuf}, sync::{Mutex, OnceLock}};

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

// ---- Files that have just arrived ----
struct Arrived { since: i64, last: i64 }
fn arrived() -> &'static Mutex<HashMap<i64, Arrived>> { static A: OnceLock<Mutex<HashMap<i64, Arrived>>> = OnceLock::new(); A.get_or_init(Default::default) }
/// Something may have been written in this account. It is looked at within a minute or two.
pub fn mark(uid: i64) {
    let now = chrono::Utc::now().timestamp();
    let mut m = arrived().lock().unwrap();
    let a = m.entry(uid).or_insert(Arrived { since: 0, last: 0 });
    if a.since == 0 { a.since = now - 5 }
}
fn turned_on(app: &S) -> bool { app.db.setting("scan_upload") != "0" }
/// Look at everything that was written since the account was marked, one account after the other.
pub fn fresh(app: &S) {
    static BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    use std::sync::atomic::Ordering::SeqCst;
    let now = chrono::Utc::now().timestamp();
    let due: Vec<(i64, i64)> = {
        let mut m = arrived().lock().unwrap();
        if !turned_on(app) { m.clear(); return }
        if BUSY.swap(true, SeqCst) { return }
        m.retain(|_, a| a.since > 0 || now - a.last < 3600);
        // A large account is not walked through again and again while somebody works in it.
        m.iter_mut().filter(|(_, a)| a.since > 0 && now - a.last >= 55).map(|(u, a)| { let s = a.since; a.since = 0; a.last = now; (*u, s) }).collect()
    };
    if due.is_empty() { BUSY.store(false, SeqCst); return }
    let app = app.clone();
    tokio::spawn(async move {
        for (uid, since) in due {
            let Some(u) = app.db.row("SELECT username FROM users WHERE id=?", [uid]).ok().flatten() else { continue };
            let home = app.cfg.home(&u.s("username"));
            match os::work(uid, move || walk(&home, since).2).await {
                Ok(h) => { found(&app, uid, &u.s("username"), h); }
                Err(e) => tracing::warn!("new files of account {uid}: {e}"),
            }
        }
        BUSY.store(false, SeqCst);
    });
}
/// Look at files right after they were uploaded. Returns the dangerous ones.
pub async fn look_at(app: &S, uid: i64, list: Vec<String>) -> Vec<String> {
    if !turned_on(app) { return vec![] }
    let Some(u) = app.db.row("SELECT username FROM users WHERE id=?", [uid]).ok().flatten() else { return vec![] };
    let home = app.cfg.home(&u.s("username"));
    let hits = os::work(uid, move || list.iter().filter_map(|p| one(&home, &paths::existing(&home, p).ok()?).1).collect()).await.unwrap_or_default();
    found(app, uid, &u.s("username"), hits)
}
/// Write down what was found in new files, and take dangerous ones away when that is wanted.
fn found(app: &S, uid: i64, owner: &str, hits: Vec<Hit>) -> Vec<String> {
    let auto = app.db.setting("scan_auto") == "1";
    let (mut names, mut gone) = (vec![], 0);
    for h in hits.iter().take(500) {
        if app.db.int("SELECT COUNT(*) FROM scan_hits WHERE user_id=? AND path=? AND hash=?", params![uid, h.path, h.hash]).unwrap_or(1) > 0 { continue }
        if keep(app, uid, h).is_err() || h.level != "bad" { continue }
        let away = auto && quarantine(app, uid, owner, &h.path, h.reason).is_ok();
        gone += away as usize;
        super::shield::note(app, uid, site_of(app, uid, &h.path), "", "file", h.reason, &h.path, if away { "quarantine" } else { "found" }, 1, chrono::Utc::now().timestamp());
        names.push(h.path.clone());
    }
    if !names.is_empty() {
        let first = if gone == names.len() { "They are in quarantine now:" } else { "Clean them or put them in quarantine:" };
        notify::user_at(app, uid, "Dangerous files have arrived on your website", &format!("{first}\n\n{}", names.iter().take(20).cloned().collect::<Vec<_>>().join("\n")), "security/files");
    }
    names
}
fn site_of(app: &S, uid: i64, path: &str) -> i64 {
    app.db.rows("SELECT id,docroot FROM domains WHERE user_id=? AND kind<>'alias'", [uid]).unwrap_or_default().iter()
        .filter(|d| path.starts_with(&format!("{}/", d.s("docroot")))).max_by_key(|d| d.s("docroot").len()).map(|d| d.i("id")).unwrap_or(0)
}
fn keep(app: &S, uid: i64, h: &Hit) -> rusqlite::Result<()> {
    // A file that was declared harmless and changes later has to be looked at again.
    app.db.exec("INSERT INTO scan_hits(user_id,path,hash,level,reason,size,changed) VALUES(?1,?2,?3,?4,?5,?6,?7)
        ON CONFLICT(user_id,path) DO UPDATE SET hash=?3,level=?4,reason=?5,size=?6,changed=?7,safe=0,found_at=CURRENT_TIMESTAMP", params![uid, h.path, h.hash, h.level, h.reason, h.size as i64, h.changed]).map(|_| ())
}

struct Hit { path: String, hash: String, level: &'static str, reason: &'static str, size: u64, changed: i64 }
/// Read the files of one account with its own rights.
fn walk(home: &Path, since: i64) -> (u64, HashMap<String, String>, Vec<Hit>) {
    let (mut n, mut known, mut hits) = (0, HashMap::new(), vec![]);
    let all = walkdir::WalkDir::new(home).into_iter().filter_entry(|e| !(e.file_type().is_dir() && (SKIP.contains(&e.file_name().to_string_lossy().as_ref()) || e.depth() == 1 && e.file_name() == "tmp")));
    for e in all.filter_map(|e| e.ok()).filter(|e| e.file_type().is_file()).take(400_000) {
        n += 1;
        let name = e.file_name().to_string_lossy().to_lowercase();
        if !(program(&name) || picture(&name)) { continue }
        // The time of the last change of any kind, which nobody can set back.
        #[cfg(unix)]
        if since > 0 && e.metadata().is_ok_and(|m| std::os::unix::fs::MetadataExt::ctime(&m) < since) { continue }
        let (hash, hit) = one(home, e.path());
        if let Some(h) = hash.filter(|_| program(&name)) { known.insert(paths::rel(home, e.path()), h[..16].to_string()); }
        hits.extend(hit);
    }
    let _ = since;
    (n, known, hits)
}
fn one(home: &Path, file: &Path) -> (Option<String>, Option<Hit>) {
    let mut data = vec![];
    let Ok(m) = std::fs::symlink_metadata(file) else { return (None, None) };
    if !m.is_file() || m.len() > BIG || std::fs::File::open(file).and_then(|f| f.take(BIG).read_to_end(&mut data)).is_err() { return (None, None) }
    let (path, hash) = (paths::rel(home, file), secret::sha256(&data));
    let time = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
    let hit = judge(&path, &data).map(|(level, reason)| Hit { path, hash: hash.clone(), level, reason, size: m.len(), changed: time });
    (Some(hash), hit)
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
// ---- Cleaning ----
/// The statements of a PHP program at the outermost level: where each begins and ends.
/// None when the text ends in the middle of something, because then nothing about it is certain.
fn statements(b: &[u8]) -> Option<Vec<(usize, usize)>> {
    let (mut out, mut i) = (vec![], 0);
    let at = |i: usize, w: &[u8]| b.len() >= i + w.len() && b[i..i + w.len()].eq_ignore_ascii_case(w);
    let blank = |r: &[u8]| r.iter().all(|c| c.is_ascii_whitespace());
    while i < b.len() {
        if !(at(i, b"<?php") || at(i, b"<?=")) { i += 1; continue }
        i += if at(i, b"<?=") { 3 } else { 5 };
        let (mut depth, mut begin) = (0i32, i);
        loop {
            if i >= b.len() {
                if depth != 0 { return None }
                if !blank(&b[begin..]) { out.push((begin, b.len())) }
                break;
            }
            match b[i] {
                q @ (b'\'' | b'"' | b'`') => { i += 1; while *b.get(i)? != q { i += if b[i] == b'\\' { 2 } else { 1 } } i += 1; }
                b'/' if at(i, b"/*") => i += 2 + b[i + 2..].windows(2).position(|w| w == b"*/")? + 2,
                b'/' | b'#' if at(i, b"//") || b[i] == b'#' && !at(i, b"#[") => while i < b.len() && b[i] != b'\n' && !at(i, b"?>") { i += 1 },
                b'<' if at(i, b"<<<") => {
                    let line = i + b[i..].iter().position(|c| *c == b'\n')?;
                    let id: Vec<u8> = b[i + 3..line].iter().copied().filter(|c| c.is_ascii_alphanumeric() || *c == b'_').collect();
                    if id.is_empty() { i += 3; continue }
                    let mut l = line + 1;
                    loop {
                        if l >= b.len() { return None }
                        let s = l + b[l..].iter().position(|c| !matches!(c, b' ' | b'\t'))?;
                        if b[s..].starts_with(&id) && !b.get(s + id.len()).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_') { i = s + id.len(); break }
                        l += b[l..].iter().position(|c| *c == b'\n')? + 1;
                    }
                }
                b'(' | b'[' | b'{' => { depth += 1; i += 1 }
                c @ (b')' | b']' | b'}') => {
                    depth -= 1;
                    i += 1;
                    if depth < 0 { return None }
                    if c == b'}' && depth == 0 {
                        let n = i + b[i..].iter().position(|c| !c.is_ascii_whitespace()).unwrap_or(b.len() - i);
                        let goes_on = [&b"else"[..], b"catch", b"finally", b"while"].iter().any(|w| at(n, w)) || b.get(n).is_some_and(|c| b";),.([-?".contains(c)) && !at(n, b"?>");
                        if !goes_on { out.push((begin, i)); begin = i }
                    }
                }
                b';' if depth == 0 => { i += 1; out.push((begin, i)); begin = i }
                b'?' if at(i, b"?>") => {
                    if depth > 0 {
                        // HTML in the middle of a loop or condition belongs to it.
                        while i < b.len() && !(at(i, b"<?php") || at(i, b"<?=")) { i += 1 }
                        if i >= b.len() { return None }
                        i += if at(i, b"<?=") { 3 } else { 5 };
                        continue;
                    }
                    if !blank(&b[begin..i]) { out.push((begin, i)) }
                    i += 2;
                    break;
                }
                _ => i += 1,
            }
        }
    }
    Some(out)
}
/// The file without the foreign code in it, and what was taken out. None when the two cannot be told apart.
pub fn clean(path: &str, data: &[u8]) -> Option<(Vec<u8>, Vec<String>)> {
    if !program(&path.to_lowercase()) { return None }
    let all = statements(data)?;
    let wrong = |s: &(usize, usize)| { let mut t = b"<?php ".to_vec(); t.extend(&data[s.0..s.1]); judge("x/x.php", &t).is_some() };
    // Foreign code inside a function or class of the website itself needs a person.
    let own = |s: &str| { let w = s.trim_start().to_lowercase(); ["function ", "class ", "final ", "abstract ", "interface ", "trait ", "enum ", "namespace ", "readonly ", "return "].iter().any(|k| w.starts_with(k)) };
    let (mut out, mut from, mut gone, mut left) = (Vec::with_capacity(data.len()), 0, vec![], 0);
    for s in &all {
        if !wrong(s) { left += data[s.0..s.1].iter().filter(|c| !c.is_ascii_whitespace()).count(); continue }
        let text = String::from_utf8_lossy(&data[s.0..s.1]).into_owned();
        if own(&text) { return None }
        out.extend(&data[from..s.0]);
        // Words must not grow together: "<?php" and what follows.
        out.push(b' ');
        from = s.1;
        gone.push(text.trim().to_string());
    }
    out.extend(&data[from..]);
    // A program that consists of nothing else is foreign as a whole.
    if gone.is_empty() || left < 30 || judge(path, &out).is_some() || statements(&out).is_none() { return None }
    Some((out, gone))
}
fn open(app: &S, uid: i64, owner: &str, rel: &str) -> Result<(PathBuf, Vec<u8>, std::fs::Metadata), crate::error::E> {
    use crate::error::bad;
    let home = app.cfg.home(owner);
    os::by(uid, || {
        let p = paths::existing(&home, rel)?;
        let mut o = std::fs::File::options();
        o.read(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::custom_flags(&mut o, libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let f = o.open(&p)?;
        let m = f.metadata()?;
        if !m.is_file() || m.len() > BIG { return Err(bad("This file cannot be cleaned")) }
        let mut d = vec![];
        f.take(BIG).read_to_end(&mut d)?;
        Ok((p, d, m))
    })
}
/// What cleaning would take out of a file.
pub fn preview(app: &S, uid: i64, owner: &str, rel: &str) -> Result<Vec<String>, crate::error::E> {
    let (_, d, _) = open(app, uid, owner, rel)?;
    Ok(clean(rel, &d).map(|c| c.1).unwrap_or_default())
}
/// Take the foreign code out of a file. The file as it was stays in quarantine.
pub fn wash(app: &S, uid: i64, owner: &str, rel: &str, reason: &str) -> Result<(), crate::error::E> {
    use crate::error::bad;
    let (p, d, m) = open(app, uid, owner, rel)?;
    let (new, _) = clean(rel, &d).ok_or_else(|| bad("The foreign code cannot be told apart from the rest of this file. Put it in quarantine, or bring the file back from a backup."))?;
    let dir = app.cfg.data_dir.join("quarantine");
    std::fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?; }
    let id = app.db.insert("INSERT INTO quarantine(user_id,path,size,reason,at,cleaned) VALUES(?,?,?,?,?,1)", params![uid, rel, d.len() as i64, reason, chrono::Utc::now().timestamp()])?;
    let r = std::fs::write(held(app, id), &d).and_then(|_| os::by(uid, || {
        use std::io::Write;
        let tmp = p.with_file_name(format!(".{}.tmp", secret::random(10)));
        let r = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp).and_then(|mut f| { f.write_all(&new)?; f.set_permissions(m.permissions()) }).and_then(|_| std::fs::rename(&tmp, &p));
        if r.is_err() { let _ = std::fs::remove_file(&tmp); }
        r
    }));
    if let Err(e) = r { let _ = std::fs::remove_file(held(app, id)); app.db.exec("DELETE FROM quarantine WHERE id=?", [id])?; return Err(e.into()) }
    app.db.exec("DELETE FROM scan_hits WHERE user_id=? AND path=?", params![uid, rel])?;
    super::shield::note(app, uid, site_of(app, uid, rel), "", "file", reason, rel, "cleaned", 1, chrono::Utc::now().timestamp());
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
        // The original of a cleaned file takes the place of the cleaned one.
        if q.b("cleaned") && std::fs::symlink_metadata(&target).is_ok_and(|m| m.is_file()) { std::fs::remove_file(&target)?; }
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
    let (files, known, hits) = match os::work(uid, move || walk(&home, 0)).await {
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
        keep(app, uid, h)?;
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
                    if tell { notify::user_at(&app, id, "Suspicious files on your website", &format!("The daily check found {n} new suspicious files. Open \"File check\" in the panel to see them."), "security/files") }
                }
                Err(e) => tracing::warn!("scan of account {id}: {e:#}"),
            }
        }
        if tell && !bad.is_empty() { notify::admins_at(&app, "Suspicious files were found", &format!("New suspicious files per account:\n\n{}", bad.join("\n")), "security/files") }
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
    let ids = app.db.rows("SELECT id FROM users WHERE status='active' AND helper=0", []).unwrap_or_default().iter().map(|u| u.i("id")).collect();
    if start(app, ids, true) { let _ = app.db.set_setting("scan_last", &now.to_string()); }
}

#[cfg(test)]
mod tests {
    use super::{clean, judge, statements};
    #[test]
    fn cleans() {
        let honest = "<?php\n/** Loads WordPress; { */\ndefine('WP_USE_THEMES', true);\nif ($a) { echo \"}\"; } else { echo 'x;'; }\nrequire __DIR__ . '/wp-blog-header.php';\n";
        let c = |t: &str| clean("d/index.php", t.as_bytes()).map(|c| (String::from_utf8(c.0).unwrap(), c.1));
        let x = c(&format!("<?php @eval(base64_decode('aGk=')); ?>{honest}")).unwrap();
        assert!(x.0.ends_with(honest) && !x.0.contains("eval") && x.1.len() == 1);
        let x = c(&honest.replace("if (", "@eval(base64_decode('aGk=;}')); if (")).unwrap().0;
        assert_eq!(x.split_whitespace().collect::<Vec<_>>(), honest.split_whitespace().collect::<Vec<_>>());
        assert!(c(&format!("{honest}if(isset($_POST['z'])){{ system($_POST['z']); }}\n")).unwrap().0.trim_end().ends_with("header.php';"));
        assert!(c(honest).is_none(), "nothing to clean");
        assert!(c("<?php eval($_POST['x']);").is_none(), "nothing else in it");
        assert!(c(&format!("{honest}function a() {{ echo 1; eval($_POST['x']); }}")).is_none(), "inside of its own code");
        assert!(c(&format!("{honest}eval($_POST['x']); echo 'open")).is_none(), "cut off");
        assert!(clean("a/b.jpg", b"GIF89a<?php eval($_POST[1]); ?>").is_none());
    }
    #[test]
    fn splits() {
        let n = |t: &str| statements(t.as_bytes()).map(|v| v.len());
        assert_eq!(n("<?php $a = <<<EOT\n ; } {\nEOT;\n$b = 1; // x; }\n?>html; {<?= $a ?>"), Some(4), "with the comment as its own");
        assert_eq!(n("<?php if ($a) { ?>x<?php } else { ?>y<?php } echo 1;"), Some(2));
        assert_eq!(n("<?php $f = function() { return 1; }; #[A]\nclass B {}"), Some(2));
        assert_eq!(n("<?php }"), None);
    }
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
