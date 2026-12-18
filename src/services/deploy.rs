//! Websites and applications that follow a repository on GitHub.
//!
//! The files come as an archive over HTTPS. No git runs here, so nothing in a repository or in a
//! customer's folder can start a program while the files are being brought in.
use super::{apps as sup, components, runtimes as rt};
use crate::{db::J, error::*, os, paths, secret, state::S};
use rusqlite::params;
use serde_json::{json, Value};
use std::{collections::HashSet, path::{Path, PathBuf}, sync::Mutex, time::Duration};
use tokio::io::AsyncWriteExt;

const MOST: u64 = 1 << 30;

fn url(path: &str) -> String {
    // The test stands in for GitHub; release builds always talk to GitHub itself.
    #[cfg(debug_assertions)]
    if let Ok(b) = std::env::var("SORA_TEST_GITHUB") { return format!("{b}{path}") }
    format!("https://api.github.com{path}")
}

/// "https://github.com/owner/name.git" and "owner/name" both become "owner/name".
pub fn repository(text: &str) -> Option<String> {
    let t = text.trim().trim_end_matches('/');
    let t = ["https://github.com/", "http://github.com/", "https://www.github.com/", "github.com/", "git@github.com:"].iter().find_map(|p| t.strip_prefix(p)).unwrap_or(t);
    let v: Vec<&str> = t.trim_end_matches(".git").split('/').collect();
    let part = |s: &str| !s.is_empty() && s.len() <= 100 && s != "." && s != ".." && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
    // A link to a branch or a file still names the repository.
    (v.len() >= 2 && part(v[0]) && part(v[1]) && (v.len() == 2 || ["tree", "blob", "commits"].contains(&v[2]))).then(|| format!("{}/{}", v[0], v[1]))
}
pub fn valid_branch(b: &str) -> bool {
    !b.is_empty() && b.len() <= 200 && !b.contains("..") && !b.contains("//") && !b.starts_with(['/', '-', '.']) && !b.ends_with(['/', '.']) && b.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_./+@#=".contains(&c))
}
fn valid_sha(s: &str) -> bool { s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit()) }
fn enc(s: &str) -> String { percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string() }

async fn ask(app: &S, path: &str, token: &str) -> Result<reqwest::Response, E> {
    let mut q = app.http.get(url(path)).header("accept", "application/vnd.github+json").header("x-github-api-version", "2022-11-28");
    if !token.is_empty() { q = q.bearer_auth(token) }
    let r = tokio::time::timeout(Duration::from_secs(30), q.send()).await.ok().and_then(|r| r.ok()).ok_or_else(|| bad("GitHub could not be reached"))?;
    let left = r.headers().get("x-ratelimit-remaining").and_then(|v| v.to_str().ok()) == Some("0");
    match r.status().as_u16() {
        200..=299 => Ok(r),
        401 => Err(bad("GitHub did not accept the access token. It may have expired.")),
        403 | 429 if left => Err(bad("GitHub allows no more requests for now. Try again in an hour, or add an access token.")),
        404 | 403 => Err(bad(if token.is_empty() { "This repository was not found. A private one needs an access token." } else { "The access token cannot read this repository" })),
        409 | 422 => Err(bad("This branch was not found, or the repository is still empty")),
        n => Err(bad(format!("GitHub answered with an error ({n})"))),
    }
}
async fn read(r: reqwest::Response) -> Result<Value, E> {
    let b = tokio::time::timeout(Duration::from_secs(30), r.bytes()).await.ok().and_then(|b| b.ok()).ok_or_else(|| bad("GitHub could not be reached"))?;
    serde_json::from_slice(&b).map_err(|_| bad("GitHub sent an answer that could not be read"))
}
pub async fn default_branch(app: &S, repo: &str, token: &str) -> Result<String, E> {
    let b = read(ask(app, &format!("/repos/{repo}"), token).await?).await?.s("default_branch");
    if valid_branch(&b) { Ok(b) } else { Err(bad("Enter the name of the branch")) }
}
pub struct Commit { pub sha: String, pub message: String, pub author: String }
pub async fn commit(app: &S, repo: &str, branch: &str, token: &str) -> Result<Commit, E> {
    let c = read(ask(app, &format!("/repos/{repo}/commits/{}", enc(branch)), token).await?).await?;
    let sha = c.s("sha");
    if !valid_sha(&sha) { return Err(bad("GitHub sent an answer that could not be read")) }
    let line = |s: String, n: usize| s.lines().next().unwrap_or("").chars().take(n).collect::<String>();
    Ok(Commit { sha, message: line(c["commit"].s("message"), 200), author: line(c["commit"]["author"].s("name"), 80) })
}

/// Asked to run again while it was still busy.
static AGAIN: Mutex<Option<HashSet<i64>>> = Mutex::new(None);
pub fn job(id: i64) -> String { format!("deploy-{id}") }

/// Bring a version onto the server in the background: the newest of the branch, or an earlier one.
pub fn start(app: &S, id: i64, sha: Option<String>, starter: String, admin: bool) -> Result<(), E> {
    if sha.as_ref().is_some_and(|s| !valid_sha(s)) { return Err(bad("Unknown version")) }
    {
        // Looking and claiming happen under one lock, so two calls cannot both begin.
        let mut again = AGAIN.lock().unwrap();
        if app.job_running(&job(id)) {
            if sha.is_some() { return Err(bad("Wait until the current update has finished")) }
            again.get_or_insert_default().insert(id);
            return Ok(());
        }
        app.job(&job(id), "running", 5, "Asking GitHub");
    }
    let app = app.clone();
    tokio::spawn(async move {
        let mut sha = sha;
        loop {
            let r = once(&app, id, sha.take(), &starter, admin).await;
            let mut again = AGAIN.lock().unwrap();
            if again.get_or_insert_default().remove(&id) { continue }
            let who = app.db.row("SELECT d.user_id,d.repo FROM deploys d WHERE d.id=?", [id]).ok().flatten();
            match r {
                Ok(_) => { app.job(&job(id), "done", 100, "The newest files are in place"); if let Some(w) = &who { super::notify::note(&app, w.i("user_id"), "good", &format!("{} was deployed", w.s("repo")), "The newest files are in place.", "") } }
                Err(e) => { if let Some(w) = &who { super::notify::note(&app, w.i("user_id"), "bad", &format!("{} could not be deployed", w.s("repo")), &e.message(), "") } app.job(&job(id), "failed", 0, e.message()) }
            }
            break;
        }
    });
    Ok(())
}

async fn once(app: &S, id: i64, sha: Option<String>, starter: &str, admin: bool) -> Result<(), E> {
    let run = app.db.insert("INSERT INTO deploy_runs(deploy_id,starter) VALUES(?,?)", params![id, starter])?;
    let r = bring(app, id, run, sha, admin).await;
    let (status, note) = match &r { Ok(n) => ("done", n.clone()), Err(e) => ("failed", e.message()) };
    app.db.exec("UPDATE deploy_runs SET status=?,note=? WHERE id=?", params![status, note, run])?;
    app.db.exec("DELETE FROM deploy_runs WHERE deploy_id=?1 AND id NOT IN (SELECT id FROM deploy_runs WHERE deploy_id=?1 ORDER BY id DESC LIMIT 20)", [id])?;
    if let Err(E::Internal(e)) = &r { tracing::warn!("deploy {id}: {e:#}") }
    r.map(|_| ())
}

async fn bring(app: &S, id: i64, run: i64, sha: Option<String>, admin: bool) -> Result<String, E> {
    let d = app.db.row("SELECT d.*,u.username AS owner FROM deploys d JOIN users u ON u.id=d.user_id WHERE d.id=?", [id])?.ok_or_else(|| not_found("Not found"))?;
    let (uid, owner, repo, token) = (d.i("user_id"), d.s("owner"), d.s("repo"), app.vault.unseal(&d.s("token")));
    if !app.account_active(uid) { return Err(forbidden("This account is suspended")) }
    let of_app = if d.i("app_id") > 0 { app.db.row("SELECT * FROM apps WHERE id=?", [d.i("app_id")])? } else { None };
    if of_app.is_some() && !crate::auth::apps_allowed(app, uid) { return Err(forbidden("This plan does not allow running programs")) }
    let place = match &of_app { Some(a) => a.s("cwd"), None => {
        let mut x = app.db.row("SELECT * FROM domains WHERE id=?", [d.i("domain_id")])?.ok_or_else(|| not_found("Not found"))?;
        x["owner"] = json!(owner);
        // Visitors of a Laravel project see its public folder. The repository belongs one above.
        super::laravel::project(app, &x).filter(|p| d.s("folder").is_empty() && x.s("docroot") == format!("{p}/public")).unwrap_or(x.s("docroot"))
    } };

    let c = commit(app, &repo, sha.as_deref().unwrap_or(&d.s("branch")), &token).await?;
    app.db.exec("UPDATE deploy_runs SET sha=?,message=?,author=? WHERE id=?", params![c.sha, c.message, c.author, run])?;
    app.job(&job(id), "running", 15, "Downloading the files");
    let tmp = app.cfg.data_dir.join("cache").join(format!("ex-{}.zip", secret::random(12)));
    let r = async {
        let room = app.room(uid).min(MOST);
        load(app, &format!("/repos/{repo}/zipball/{}", c.sha), &token, &tmp, room).await?;
        app.job(&job(id), "running", 60, "Placing the files");
        let (zip, home, folder, place) = (std::fs::File::open(&tmp)?, app.cfg.home(&owner), d.s("folder"), place.clone());
        let list = app.cfg.data_dir.join("deploys").join(format!("{id}.json"));
        let before: Value = std::fs::read(&list).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let ours: Vec<String> = if before["place"] == json!(place) { before["files"].as_array().into_iter().flatten().filter_map(|f| f.as_str().map(String::from)).collect() } else { vec![] };
        let (at, files) = (place.clone(), os::work(uid, move || put(zip, &home, &folder, &place, &ours, room)).await??);
        std::fs::create_dir_all(list.parent().unwrap())?;
        std::fs::write(&list, json!({"place": at, "files": files}).to_string())?;
        Ok::<_, E>(files.len())
    }.await;
    let _ = std::fs::remove_file(&tmp);
    let n = r?;
    app.db.exec("UPDATE deploys SET sha=? WHERE id=?", params![c.sha, id])?;
    if let Some(a) = of_app {
        app.job(&job(id), "running", 85, "Starting the application");
        super::web::append(&sup::log_file(app, a.i("id")), format!("--- {} {} ---", &c.sha[..7], c.message).as_bytes());
        ready(app, a.i("id"), &owner, admin).await?;
    }
    Ok(format!("{n} files"))
}

async fn load(app: &S, path: &str, token: &str, to: &Path, most: u64) -> Result<(), E> {
    let mut r = ask(app, path, token).await?;
    let (mut f, mut n) = (tokio::fs::File::create(to).await?, 0u64);
    while let Some(c) = tokio::time::timeout(Duration::from_secs(60), r.chunk()).await.ok().and_then(|c| c.ok()).ok_or_else(|| bad("The download was interrupted"))? {
        n += c.len() as u64;
        if n > most { return Err(bad("The repository is larger than the space the account has left")) }
        f.write_all(&c).await?;
    }
    f.flush().await?;
    Ok(())
}

/// Unpack beside the target, then move file by file. Files that an earlier version brought and the
/// new one no longer has are removed. Everything else in the folder, such as uploads, stays.
fn put(zip: std::fs::File, home: &Path, folder: &str, place: &str, ours: &[String], room: u64) -> Result<Vec<String>, E> {
    let stage = paths::target(home, &format!("tmp/deploy-{}", secret::random(12)))?;
    let r = (|| {
        components::unzip(zip, &stage, true, room).map_err(|e| bad(format!("{e:#}")))?;
        let from = paths::existing(&stage, folder).ok().filter(|p| p.is_dir()).ok_or_else(|| bad("This folder is not in the repository"))?;
        let to = paths::target(home, place)?;
        std::fs::create_dir_all(&to)?;
        let mut files = vec![];
        for e in walkdir::WalkDir::new(&from).into_iter().filter_map(|e| e.ok()).filter(|e| e.file_type().is_file()) {
            let rel = paths::rel(&from, e.path());
            let dst = paths::target(&to, &rel)?;
            if dst.is_dir() { return Err(bad(format!("{rel} is a folder here, but a file in the repository"))) }
            std::fs::create_dir_all(dst.parent().unwrap_or(&to))?;
            std::fs::rename(e.path(), &dst)?;
            files.push(rel);
        }
        if files.is_empty() { return Err(bad("This folder of the repository is empty")) }
        let now: HashSet<&String> = files.iter().collect();
        let mut dirs: HashSet<PathBuf> = HashSet::new();
        for old in ours.iter().filter(|o| !now.contains(o)) {
            let Ok(p) = paths::target(&to, old) else { continue };
            let _ = std::fs::remove_file(&p);
            let mut up = p.parent();
            while let Some(d) = up.filter(|d| *d != to && d.starts_with(&to)) { dirs.insert(d.into()); up = d.parent(); }
        }
        // Deepest first. Only empty folders can be removed this way.
        let mut dirs: Vec<_> = dirs.into_iter().collect();
        dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
        for d in dirs { let _ = std::fs::remove_dir(d); }
        // The page that a new website starts with gives way to the real one.
        if !now.contains(&"index.html".to_string()) {
            let w = to.join("index.html");
            if std::fs::read_to_string(&w).is_ok_and(|s| s.contains("sora-welcome")) { let _ = std::fs::remove_file(w); }
        }
        Ok(files)
    })();
    let _ = std::fs::remove_dir_all(&stage);
    r
}

/// Find the commands of a new project, install its libraries and start it.
async fn ready(app: &S, id: i64, owner: &str, admin: bool) -> Result<(), E> {
    let a = app.db.row("SELECT * FROM apps WHERE id=?", [id])?.ok_or_else(|| not_found("Not found"))?;
    let (mut runtime, mut setup, mut command) = (a.s("runtime"), a.s("setup"), a.s("command"));
    if command.is_empty() {
        let (home, cwd) = (app.cfg.home(owner), a.s("cwd"));
        let (lang, s, c) = os::by(a.i("user_id"), || Ok::<_, E>(rt::detect(&paths::existing(&home, &cwd)?)))?;
        if c.is_empty() { return Err(bad("The files are in place, but no known project was found. Enter the start command in the settings.")) }
        (setup, command) = (s, c);
        runtime = if lang.is_empty() { String::new() } else { rt::choose(app, lang).await.ok_or_else(|| bad("The release list is not available. Check the internet connection of this server."))? };
    }
    if !runtime.is_empty() && rt::version(app, &runtime).is_none() && !app.job_running(&runtime) {
        if !admin { return Err(bad("This language is not installed on the server yet. Ask your hosting provider to add it.")) }
        components::spawn_install(app, runtime.clone());
    }
    app.db.exec("UPDATE apps SET runtime=?,setup=?,command=?,pending=?,enabled=1 WHERE id=?", params![runtime, setup, command, !setup.is_empty() || !runtime.is_empty(), id])?;
    sup::start(app, id);
    Ok(())
}

/// Does this message really come from GitHub? Both sides know the secret.
pub fn signed(secret: &str, body: &[u8], header: &str) -> bool {
    use hmac::{Hmac, Mac};
    let Some(sig) = header.strip_prefix("sha256=").and_then(|h| hex::decode(h).ok()) else { return false };
    let Ok(mut m) = Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes()) else { return false };
    m.update(body);
    !secret.is_empty() && m.verify_slice(&sig).is_ok()
}

pub fn forget(app: &S, id: i64) { let _ = std::fs::remove_file(app.cfg.data_dir.join("deploys").join(format!("{id}.json"))); }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names() {
        for t in ["octo/site", "https://github.com/octo/site", "https://github.com/octo/site.git", "git@github.com:octo/site.git", "https://github.com/octo/site/tree/main", "github.com/octo/site/"] {
            assert_eq!(repository(t).as_deref(), Some("octo/site"), "{t}");
        }
        for t in ["", "site", "https://example.com/octo/site", "octo/../x", "https://github.com/octo/si te", "octo/site/../../x"] { assert_eq!(repository(t), None, "{t}") }
        assert!(valid_branch("feature/new-1.2") && !valid_branch("../x") && !valid_branch("a b") && !valid_branch("-x"));
    }
    #[test]
    fn signatures() {
        // the example from GitHub's own documentation
        assert!(signed("It's a Secret to Everybody", b"Hello, World!", "sha256=757107ea0eb2509fc211221cce984b8a37570b6d7586c22c46f4379c8b043e17"));
        assert!(!signed("other", b"Hello, World!", "sha256=757107ea0eb2509fc211221cce984b8a37570b6d7586c22c46f4379c8b043e17") && !signed("", b"", "sha256=") && !signed("x", b"", ""));
    }
}
