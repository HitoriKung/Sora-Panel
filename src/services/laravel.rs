//! Laravel without a terminal: a new project in one click, an uploaded one made ready,
//! artisan and Composer commands, and the scheduler. Everything runs as the owner of the website.
use super::php;
use crate::{auth::{self, Ctx}, db::J, error::*, os, paths, secret, state::S};
use anyhow::Context;
use rusqlite::params;
use serde_json::{json, Value};
use std::{path::{Path, PathBuf}, time::Duration};

const COMPOSER: &str = "https://getcomposer.org/download/latest-stable/composer.phar";
const WP_CLI: &str = "https://raw.githubusercontent.com/wp-cli/builds/gh-pages/phar/wp-cli.phar";

pub fn job(d: &Value) -> String { format!("laravel-{}", d.i("id")) }
fn log_file(app: &S, d: &Value) -> PathBuf { app.cfg.logs().join(d.i("id").to_string()).join("laravel.log") }
fn composer_file(app: &S) -> PathBuf { app.cfg.runtime().join("composer").join("composer.phar") }

/// Composer from getcomposer.org, checked against its published SHA-256.
async fn composer(app: &S) -> anyhow::Result<PathBuf> {
    phar(app, composer_file(app), COMPOSER, &format!("{COMPOSER}.sha256sum"), |b| secret::sha256(b)).await
}
/// WP-CLI from its makers, checked against its published SHA-512.
async fn wp_cli(app: &S) -> anyhow::Result<PathBuf> {
    use sha2::Digest;
    phar(app, app.cfg.runtime().join("wp-cli").join("wp-cli.phar"), WP_CLI, &format!("{WP_CLI}.sha512"), |b| hex::encode(sha2::Sha512::digest(b))).await
}
/// A PHP program in one file, fetched again after a month.
async fn phar(app: &S, f: PathBuf, url: &str, sums: &str, digest: fn(&[u8]) -> String) -> anyhow::Result<PathBuf> {
    let fresh = std::fs::metadata(&f).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|e| e < Duration::from_secs(30 * 86400));
    if fresh { return Ok(f) }
    let sum = app.http.get(sums).send().await?.error_for_status()?.text().await?;
    let want = sum.split_whitespace().next().unwrap_or("").to_lowercase();
    anyhow::ensure!(want.len() >= 64 && want.bytes().all(|b| b.is_ascii_hexdigit()), "the download has no usable checksum");
    let data = app.http.get(url).send().await?.error_for_status()?.bytes().await?;
    anyhow::ensure!(digest(&data) == want, "the download does not match its checksum");
    let dir = f.parent().context("no folder")?;
    std::fs::create_dir_all(dir)?;
    // Two accounts may ask at the same moment, so each writes a file of its own first.
    let tmp = dir.join(format!("{}.new", secret::random(8)));
    std::fs::write(&tmp, &data)?;
    std::fs::rename(&tmp, &f)?;
    #[cfg(unix)]
    os::publish(dir)?;
    Ok(f)
}

/// The folder that holds `artisan`, relative to the account folder.
pub fn project(app: &S, d: &Value) -> Option<String> {
    let home = app.cfg.home(&d.s("owner"));
    let doc = d.s("docroot");
    let base = doc.strip_suffix("/public_html").or_else(|| doc.strip_suffix("/public")).unwrap_or(&doc).to_string();
    let mut look = vec![doc.clone(), doc.strip_suffix("/public").unwrap_or(&doc).to_string(), base.clone()];
    os::by(d.i("user_id"), || {
        if let Ok(dir) = paths::target(&home, &base) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                if e.file_type().is_ok_and(|t| t.is_dir()) { look.push(format!("{base}/{}", e.file_name().to_string_lossy())) }
            }
        }
        Ok::<_, E>(look.into_iter().find(|p| paths::target(&home, p).is_ok_and(|f| f.join("artisan").is_file())))
    }).ok().flatten()
}
/// Where a new project goes: beside public_html, in the folder of the domain.
fn new_folder(d: &Value) -> String {
    let doc = d.s("docroot");
    format!("{}/laravel", doc.strip_suffix("/public_html").unwrap_or(doc.rsplit_once('/').map(|x| x.0).unwrap_or(&doc)))
}
fn read(app: &S, d: &Value, rel: &str) -> Option<String> {
    let home = app.cfg.home(&d.s("owner"));
    os::by(d.i("user_id"), || Ok::<_, E>(paths::target(&home, rel).ok().and_then(|f| std::fs::read_to_string(f).ok()))).ok().flatten()
}

pub fn describe(app: &S, d: &Value) -> Value {
    let p = project(app, d);
    let log = std::fs::read(log_file(app, d)).map(|b| { let s = String::from_utf8_lossy(&b[b.len().saturating_sub(24_000)..]).to_string(); s }).unwrap_or_default();
    let mut out = json!({"project": p, "folder": new_folder(d), "job": app.job_json(&job(d)), "log": log, "allowed": allowed(app, d.i("user_id"))});
    if let Some(p) = &p {
        let env = read(app, d, &format!("{p}/.env"));
        let version = read(app, d, &format!("{p}/vendor/laravel/framework/src/Illuminate/Foundation/Application.php"))
            .and_then(|t| t.lines().find_map(|l| l.trim().strip_prefix("const VERSION = '").and_then(|v| v.split('\'').next()).map(String::from)));
        out["docroot_ok"] = json!(d.s("docroot") == format!("{p}/public"));
        out["vendor"] = json!(read(app, d, &format!("{p}/vendor/autoload.php")).is_some());
        out["env"] = json!(env.is_some());
        out["key"] = json!(env.as_deref().is_some_and(|e| e.lines().any(|l| l.strip_prefix("APP_KEY=").is_some_and(|k| k.trim().len() > 8))));
        out["debug"] = json!(env.as_deref().is_some_and(|e| e.lines().any(|l| l.trim() == "APP_DEBUG=true")));
        out["version"] = json!(version);
        out["scheduler"] = json!(app.db.int("SELECT COUNT(*) FROM cron_jobs WHERE user_id=? AND command=?", params![d.i("user_id"), format!("{p}/artisan schedule:run")]).unwrap_or(0) > 0);
    }
    out
}

/// Composer and artisan start other programs, which the plan must allow.
pub fn allowed(app: &S, uid: i64) -> bool { auth::apps_allowed(app, uid) || php::may_run_programs(app, uid) }

pub async fn act(app: &S, ctx: &Ctx, d: &Value, b: &Value) -> Result<(), E> {
    let uid = d.i("user_id");
    let (action, j) = (b.s("action"), job(d));
    if action == "scheduler" { return scheduler(app, d, b.b("on")) }
    if action == "docroot" {
        let p = project(app, d).ok_or_else(|| bad("No Laravel project was found"))?;
        app.db.exec("UPDATE domains SET docroot=?,rewrite=1 WHERE id=?", params![format!("{p}/public"), d.i("id")])?;
        app.php.reset(d.i("id"));
        super::web::reload(app);
        return Ok(());
    }
    if !allowed(app, uid) { return Err(forbidden("This plan does not allow running programs, which Composer and artisan need. Ask your hosting provider.")) }
    if app.job_running(&j) || app.job_running(&super::commands::job(uid)) { return Err(bad("A command is still running for this website")) }
    if action == "database" { return database(app, ctx, d).await }
    let home = app.cfg.home(&d.s("owner"));
    let mut steps: Vec<Vec<String>> = vec![];
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    let (cwd, after_docroot) = match action.as_str() {
        "create" => {
            let folder = if b.s("folder").is_empty() { new_folder(d) } else { b.s("folder") };
            let full = { let _as = os::act(uid); paths::target(&home, &folder)? };
            let busy = os::by(uid, || Ok::<_, E>(std::fs::read_dir(&full).map(|mut r| r.next().is_some()).unwrap_or(false)))?;
            if busy { return Err(bad(format!("{folder} is not empty. Choose another folder."))) }
            let parent = full.parent().ok_or_else(|| bad("Choose a folder inside the account"))?.to_path_buf();
            os::by(uid, || std::fs::create_dir_all(&parent).map_err(E::from))?;
            let name = full.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            steps.push(s(&["composer", "create-project", "laravel/laravel", &name, "--prefer-dist", "--no-interaction", "--no-progress"]));
            (parent, Some(format!("{folder}/public")))
        }
        "prepare" => {
            let p = project(app, d).ok_or_else(|| bad("No Laravel project was found. Upload it first, with the artisan file."))?;
            let dir = { let _as = os::act(uid); paths::target(&home, &p)? };
            let has = |f: &str| os::by(uid, || Ok::<_, E>(dir.join(f).exists())).unwrap_or(false);
            if has("composer.json") { steps.push(s(&["composer", "install", "--no-dev", "--optimize-autoloader", "--no-interaction", "--no-progress"])) }
            if !has(".env") && has(".env.example") { steps.push(s(&["copy-env"])) }
            let key = read(app, d, &format!("{p}/.env")).is_some_and(|e| e.lines().any(|l| l.strip_prefix("APP_KEY=").is_some_and(|k| k.trim().len() > 8)));
            if !key { steps.push(s(&["artisan", "key:generate", "--force"])) }
            if !has("public/storage") { steps.push(s(&["artisan", "storage:link"])) }
            steps.push(s(&["artisan", "optimize"]));
            (dir, Some(format!("{p}/public")))
        }
        "artisan" | "composer" => {
            let p = project(app, d).ok_or_else(|| bad("No Laravel project was found"))?;
            let line = b.s("args");
            if line.trim().is_empty() || line.len() > 300 || line.contains(['\n', '\r']) { return Err(bad("Enter a command such as migrate --force")) }
            let mut v = vec![action.clone()];
            v.extend(super::apps::split(&line));
            steps.push(v);
            ({ let _as = os::act(uid); paths::target(&home, &p)? }, None)
        }
        _ => return Err(bad("Unknown action")),
    };
    let user = app.db.row("SELECT * FROM users WHERE id=?", [uid])?.ok_or_else(|| not_found("Not found"))?;
    let (app2, d2, version) = (app.clone(), d.clone(), d.s("php_version"));
    let log = log_file(app, d);
    std::fs::create_dir_all(log.parent().unwrap())?;
    let _ = std::fs::write(&log, "");
    app.job(&j, "running", 5, "Starting");
    tokio::spawn(async move {
        let r = async {
            let total = steps.len();
            for (i, st) in steps.into_iter().enumerate() {
                app2.job(&j, "running", (5 + i * 90 / total.max(1)) as u8, st.join(" "));
                super::web::append(&log, format!("$ {}", st.join(" ")).as_bytes());
                if st[0] == "copy-env" {
                    let dir = cwd.clone();
                    os::by(d2.i("user_id"), || std::fs::copy(dir.join(".env.example"), dir.join(".env")).map(|_| ()).map_err(E::from)).map_err(|e| anyhow::anyhow!(e.message()))?;
                    continue;
                }
                run(&app2, &user, &version, &cwd, &st, &log).await?;
            }
            if let Some(doc) = &after_docroot {
                app2.db.exec("UPDATE domains SET docroot=?,rewrite=1 WHERE id=?", params![doc, d2.i("id")])?;
                app2.php.reset(d2.i("id"));
                super::web::reload(&app2);
            }
            anyhow::Ok(())
        }.await;
        match r {
            Ok(_) => { app2.job(&j, "done", 100, "Finished"); super::notify::note(&app2, d2.i("user_id"), "good", &format!("Laravel finished on {}", d2.s("name")), "", &format!("site/{}/addons", d2.i("id"))) }
            Err(e) => { super::web::append(&log, format!("--- {e:#} ---").as_bytes()); super::notify::note(&app2, d2.i("user_id"), "bad", &format!("Laravel stopped with an error on {}", d2.s("name")), &format!("{e:#}"), &format!("site/{}/addons", d2.i("id"))); app2.job(&j, "failed", 0, format!("{e:#}")) }
        }
    });
    Ok(())
}

/// One command of Composer, artisan, WP-CLI or PHP itself, with the account's limits, at most 30 minutes.
pub async fn run(app: &S, user: &Value, version: &str, cwd: &Path, args: &[String], log: &Path) -> anyhow::Result<()> {
    let mut a: Vec<String> = vec![];
    match args[0].as_str() {
        "composer" => a.push(composer(app).await?.to_string_lossy().to_string()),
        "wp" => a.push(wp_cli(app).await?.to_string_lossy().to_string()),
        "artisan" => a.push("artisan".into()),
        "php" => {}
        _ => anyhow::bail!("unknown program"),
    }
    a.extend(args[1..].iter().cloned());
    let c = command(app, user, version, cwd, &a)?;
    finish(app, user.i("id"), c, log, &args.join(" ")).await
}
/// Wait for a command. Whatever it started ends with it.
pub async fn finish(app: &S, uid: i64, mut c: tokio::process::Command, log: &Path, label: &str) -> anyhow::Result<()> {
    let f = std::fs::OpenOptions::new().create(true).append(true).open(log)?;
    c.stdout(f.try_clone()?).stderr(f).stdin(std::process::Stdio::null());
    let _cell = super::limits::cell(app, uid, &mut c)?;
    let mut child = c.spawn()?;
    let _all = os::Group::of(&child);
    super::limits::hold(app, uid, &child)?;
    let s = tokio::time::timeout(Duration::from_secs(1800), child.wait()).await.map_err(|_| anyhow::anyhow!("the command took more than 30 minutes"))??;
    anyhow::ensure!(s.success(), "{label} ended with {s}");
    Ok(())
}

/// Lines of an .env file with new values. A line that is commented out is used again.
fn set_env(text: &str, values: &[(&str, String)]) -> String {
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    for (k, v) in values {
        let at = |l: &String, mark: &str| l.trim_start().strip_prefix(mark).is_some_and(|r| r.trim_start().strip_prefix(k).is_some_and(|r| r.trim_start().starts_with('=')));
        let line = format!("{k}={v}");
        match lines.iter().position(|l| at(l, "")).or_else(|| lines.iter().position(|l| at(l, "#"))) { Some(i) => lines[i] = line, None => lines.push(line) }
    }
    lines.join("\n") + "\n"
}
/// A new MariaDB database for the project, entered into its .env. Nobody has to see the password.
async fn database(app: &S, ctx: &Ctx, d: &Value) -> Result<(), E> {
    let uid = d.i("user_id");
    let p = project(app, d).ok_or_else(|| bad("No Laravel project was found"))?;
    let env = read(app, d, &format!("{p}/.env")).ok_or_else(|| bad("The project has no .env file yet. Prepare it first."))?;
    let value = |k: &str| env.lines().find_map(|l| l.trim().strip_prefix(k)?.trim_start().strip_prefix('=').map(|v| v.trim().trim_matches('"').to_string())).unwrap_or_default();
    if ["mysql", "mariadb"].contains(&value("DB_CONNECTION").as_str()) && !value("DB_PASSWORD").is_empty() { return Err(bad("This project is connected to a database already")) }
    auth::check_limit(app, uid, "databases")?;
    let (name, pass) = (format!("{}_lv{}", d.s("owner"), secret::random(5).to_lowercase()), secret::random(24));
    let id = crate::api::make_database(app, uid, &name).await?;
    super::mysql::create_user(app, &name, &name, &pass).await?;
    app.db.exec("INSERT INTO db_users(database_id,username) VALUES(?,?)", params![id, name])?;
    let (h, port) = super::mysql::address(app);
    let text = set_env(&env, &[("DB_CONNECTION", "mysql".into()), ("DB_HOST", h.to_string()), ("DB_PORT", port.to_string()), ("DB_DATABASE", name.clone()), ("DB_USERNAME", name.clone()), ("DB_PASSWORD", pass)]);
    let home = app.cfg.home(&d.s("owner"));
    os::by(uid, || {
        std::fs::write(paths::target(&home, &format!("{p}/.env"))?, text)?;
        // Settings that were cached would hide the new ones.
        let _ = std::fs::remove_file(paths::target(&home, &format!("{p}/bootstrap/cache/config.php"))?);
        Ok::<_, E>(())
    })?;
    ctx.log(app, "database.create", &name);
    Ok(())
}

/// PHP on the command line as the owner, with the functions Composer and artisan need.
pub fn command(app: &S, user: &Value, version: &str, cwd: &Path, args: &[String]) -> anyhow::Result<tokio::process::Command> {
    let v = php::pick(app, version).context("PHP is not installed")?;
    let (uid, name) = (user.i("id"), user.s("username"));
    let home = app.cfg.home(&name);
    let key = format!("u{uid}-tools");
    let ini = php::write_ini(app, uid, &key, &v, &home, &json!({"memory_limit": "1G", "max_execution_time": "1800", "tools": allowed(app, uid)}), &app.cfg.logs().join(&key).join("php-error.log"))?;
    let mut c = super::command(&php::program(app, &v, false));
    if cfg!(unix) {
        c.env("HOME", &home).env("USER", &name).env("LOGNAME", &name).env("TMPDIR", home.join("tmp")).env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .env("COMPOSER_HOME", home.join(".config").join("composer")).env("COMPOSER_NO_INTERACTION", "1").env("COMPOSER_PROCESS_TIMEOUT", "1800");
        if let Some(d) = ini.parent() { c.env("PHP_INI_SCAN_DIR", d.join("conf.d")); }
    }
    os::run_as(&mut c, uid);
    let logs = app.cfg.logs().join(&key);
    crate::jail::shut(app, &mut c, crate::jail::Room { own: vec![home.clone(), logs], look: vec![app.cfg.runtime(), ini.parent().map(PathBuf::from).unwrap_or_default()] })?;
    c.arg("-c").arg(&ini).args(args).current_dir(cwd);
    Ok(c)
}

fn scheduler(app: &S, d: &Value, on: bool) -> Result<(), E> {
    let p = project(app, d).ok_or_else(|| bad("No Laravel project was found"))?;
    let cmd = format!("{p}/artisan schedule:run");
    let uid = d.i("user_id");
    if on {
        if app.db.int("SELECT COUNT(*) FROM cron_jobs WHERE user_id=? AND command=?", params![uid, cmd])? == 0 {
            auth::check_limit(app, uid, "cron")?;
            app.db.exec("INSERT INTO cron_jobs(user_id,name,schedule,kind,command,php_version) VALUES(?,?,'* * * * *','php',?,?)", params![uid, format!("Laravel scheduler of {}", d.s("name")), cmd, d.s("php_version")])?;
        }
    } else {
        app.db.exec("DELETE FROM cron_jobs WHERE user_id=? AND command=?", params![uid, cmd])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn env_lines() {
        let t = super::set_env("APP_KEY=x\nDB_CONNECTION=sqlite\n# DB_HOST=127.0.0.1\nDB_HOSTNAME=keep", &[("DB_CONNECTION", "mysql".into()), ("DB_HOST", "h".into()), ("DB_PORT", "1".into())]);
        assert_eq!(t, "APP_KEY=x\nDB_CONNECTION=mysql\nDB_HOST=h\nDB_HOSTNAME=keep\nDB_PORT=1\n");
    }
}
