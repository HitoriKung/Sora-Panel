//! Single commands such as "npm run build" or "php artisan migrate", in a folder of an account.
//! They run as the owner with the limits of the plan, never through a shell, one at a time per account.
use super::{apps, laravel, web};
use crate::{auth, db::J, error::*, os, paths, state::S};
use serde_json::Value;
use std::{collections::HashMap, path::PathBuf, sync::Mutex};

pub fn job(uid: i64) -> String { format!("command-{uid}") }
/// Beside the logs of the applications, where the size is kept in check.
pub fn log_file(app: &S, uid: i64) -> PathBuf { app.cfg.logs().join("apps").join(format!("command-{uid}.log")) }

static RUNNING: Mutex<Option<HashMap<i64, tokio::task::AbortHandle>>> = Mutex::new(None);

/// Where a command runs and with which versions.
pub struct Place { pub cwd: String, pub php: String, pub runtime: String, pub env: String, pub room: String }

/// What a shell would understand and nothing here does.
fn shell_part(args: &[String]) -> Option<&String> {
    args.iter().find(|a| matches!(a.as_str(), "&&" | "||" | "|" | ";" | "&" | ">" | ">>" | "<" | "2>" | "2>&1") || a.ends_with(';'))
}

pub fn start(app: &S, user: &Value, place: Place, line: &str) -> Result<(), E> {
    let uid = user.i("id");
    if line.trim().is_empty() || line.len() > 2000 || line.chars().any(|c| c.is_control()) { return Err(bad("Enter one command of up to 2000 characters")) }
    let mut args = apps::split(line);
    if args.is_empty() { return Err(bad("Enter a command")) }
    if let Some(x) = shell_part(&args) { return Err(bad(format!("There is no shell here, so {x} does not work. Run one command after the other."))) }
    if args[0] == "./artisan" { args[0] = "artisan".into() }
    let php = matches!(args[0].as_str(), "php" | "composer" | "artisan" | "wp");
    if !(if php { laravel::allowed(app, uid) } else { auth::apps_allowed(app, uid) }) { return Err(forbidden("This plan does not allow running programs")) }
    if !app.account_active(uid) { return Err(forbidden("This account is suspended")) }
    let (log, name) = (log_file(app, uid), args[0].clone());
    std::fs::create_dir_all(log.parent().unwrap())?;
    let full = { let _as = os::act(uid); paths::existing(&app.cfg.home(&user.s("username")), &place.cwd)? };
    let c = if php { None } else {
        Some(apps::build(app, uid, &user.s("username"), &place.cwd, line, &place.env, &place.runtime, &place.room).map_err(|e| bad(format!("{e:#}")))?)
    };
    let mut all = RUNNING.lock().unwrap();
    // Looking and claiming happen under one lock, so two calls cannot both begin.
    if app.job_running(&job(uid)) { return Err(bad("Another command of this account is still running")) }
    let _ = std::fs::write(&log, "");
    web::append(&log, format!("$ {line}").as_bytes());
    app.job(&job(uid), "running", 0, format!("Running {name}"));
    let (a, u) = (app.clone(), user.clone());
    let task = tokio::spawn(async move {
        let r = match c {
            Some(c) => laravel::finish(&a, uid, c, &log, &name).await,
            // The state of a job is seen more widely than its output, so the options stay out of it.
            None => laravel::run(&a, &u, &place.php, &full, &args, &log).await.map_err(|e| anyhow::anyhow!("{}", format!("{e:#}").replace(&args.join(" "), &name))),
        };
        match r {
            Ok(_) => a.job(&job(uid), "done", 100, "Finished"),
            Err(e) => { web::append(&log, format!("--- {e:#} ---").as_bytes()); a.job(&job(uid), "failed", 0, format!("{e:#}")) }
        }
    });
    all.get_or_insert_default().insert(uid, task.abort_handle());
    Ok(())
}
/// Ending the task ends the command with everything it has started.
pub fn stop(app: &S, uid: i64) -> Result<(), E> {
    let mut all = RUNNING.lock().unwrap();
    if !app.job_running(&job(uid)) { return Err(bad("No command is running")) }
    if let Some(t) = all.get_or_insert_default().remove(&uid) { t.abort() }
    web::append(&log_file(app, uid), b"--- stopped ---");
    app.job(&job(uid), "failed", 0, "Stopped");
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn no_shell() {
        let f = |s: &str| super::shell_part(&super::apps::split(s)).is_some();
        assert!(f("cd x && ls") && f("ls | wc") && f("npm i; ls") && f("echo a > b"));
        assert!(!f("npm run build") && !f(r#"wp option update blogname "A & B""#) && !f("composer require a/b:^2.0"));
    }
}
