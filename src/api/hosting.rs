//! FTP accounts, scheduled tasks and backups.
use axum::extract::Multipart;
use crate::{auth::{self, Ctx}, db::J, error::*, os, paths, secret, services::{apps as sup, backup, schedule, cron as sched, php}, state::S};
use axum::{extract::{Path, Query, State}, response::Response, Json};
use rusqlite::params;
use serde_json::{json, Value};

pub fn all(app: &S, ctx: &Ctx, table: &str, cols: &str, order: &str) -> Result<Vec<Value>, E> {
    Ok(app.db.rows(&format!("SELECT {cols},t.user_id,u.username AS owner FROM {table} t JOIN users u ON u.id=t.user_id WHERE {} ORDER BY {order}", ctx.scope("t.user_id")), [])?)
}

// ---- FTP ----
pub async fn ftp(State(app): State<S>, ctx: Ctx) -> R {
    Ok(Json(json!(all(&app, &ctx, "ftp_accounts", "t.id,t.username,t.path,t.created_at", "t.username")?)))
}
pub fn folder(app: &S, uid: i64, owner: &str, path: &str) -> Result<String, E> {
    let _as = os::act(uid);
    let home = app.cfg.home(owner);
    let d = paths::existing(&home, path)?;
    if !d.is_dir() {
        return Err(bad("This is not a folder"));
    }
    Ok(paths::rel(&home, &d))
}
pub async fn create_ftp(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    let u = ctx.owner(&app, &b)?;
    auth::check_limit(&app, u.i("id"), "ftp")?;
    let owner = u.s("username");
    let n = b.s("username").to_lowercase();
    let n = n.strip_prefix(&format!("{owner}_")).unwrap_or(&n);
    if n.is_empty() || n.len() > 24 || !n.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_') {
        return Err(bad("Use up to 24 lowercase letters, digits or underscores"));
    }
    let pass = b["password"].as_str().unwrap_or("");
    auth::valid_password(pass)?;
    let name = format!("{owner}_{n}");
    if app.db.int("SELECT COUNT(*) FROM ftp_accounts WHERE username=?", [&name])? > 0 {
        return Err(bad("This FTP account already exists"));
    }
    let path = folder(&app, u.i("id"), &owner, &b.s("path"))?;
    app.db.exec("INSERT INTO ftp_accounts(user_id,username,password,path) VALUES(?,?,?,?)", params![u.i("id"), name, secret::hash_password(pass), path])?;
    ctx.log(&app, "ftp.create", &name);
    ok()
}
pub async fn update_ftp(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let f = ctx.own(&app, "ftp_accounts", id)?;
    let path = folder(&app, f.i("user_id"), &f.s("owner"), &b.s("path"))?;
    let pass = b["password"].as_str().unwrap_or("");
    if !pass.is_empty() {
        auth::valid_password(pass)?;
        app.db.exec("UPDATE ftp_accounts SET password=? WHERE id=?", params![secret::hash_password(pass), id])?;
    }
    app.db.exec("UPDATE ftp_accounts SET path=? WHERE id=?", params![path, id])?;
    ctx.log(&app, "ftp.update", f.s("username"));
    ok()
}
pub async fn delete_ftp(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let f = ctx.own(&app, "ftp_accounts", id)?;
    app.db.exec("DELETE FROM ftp_accounts WHERE id=?", [id])?;
    ctx.log(&app, "ftp.delete", f.s("username"));
    ok()
}

// ---- Scheduled tasks ----
pub async fn cron(State(app): State<S>, ctx: Ctx) -> R {
    let mut v = all(&app, &ctx, "cron_jobs", "t.id,t.name,t.schedule,t.kind,t.command,t.php_version,t.enabled,t.last_run,t.last_status,t.last_output", "t.name")?;
    for j in &mut v { j["next"] = json!(if j.b("enabled") { sched::next(&j.s("schedule"), 1).and_then(|v| v.first().copied()) } else { None }); }
    Ok(Json(json!(v)))
}
/// When a schedule would be due, and the clock it follows.
pub async fn cron_times(_: Ctx, Query(q): Query<Value>) -> R {
    let next = sched::next(&q.s("schedule"), 3).ok_or_else(|| bad("The schedule needs five fields, such as 0 3 * * *"))?;
    let now = chrono::Local::now();
    Ok(Json(json!({"next": next, "clock": now.format("%H:%M").to_string(), "zone": now.format("%:z").to_string()})))
}
pub fn cron_values(app: &S, u: &Value, b: &Value) -> Result<(String, String, String, String, String), E> {
    let (name, schedule, kind, command, ver) = (b.s("name"), b.s("schedule"), b.s("kind"), b.s("command"), b.s("php_version"));
    if name.is_empty() {
        return Err(bad("Give the task a name"));
    }
    if sched::matches(&schedule, &chrono::Local::now()).is_none() {
        return Err(bad("The schedule needs five fields, such as 0 3 * * *"));
    }
    match kind.as_str() {
        "backup" => {}
        "php" => {
            // The script alone, or with its arguments: "site/artisan schedule:run".
            os::by(u.i("id"), || {
                let home = app.cfg.home(&u.s("username"));
                paths::existing(&home, &command).or_else(|e| command.split_once(' ').map_or(Err(e), |(p, _)| paths::existing(&home, p)))
            }).map_err(|_| bad("The script was not found in this account"))?;
            if !ver.is_empty() && php::pick(app, &ver).is_none() {
                return Err(bad("This PHP version is not installed"));
            }
        }
        "url" => {
            reqwest::Url::parse(&command).map_err(|_| bad("Enter a full address such as http://example.com/cron.php"))?;
        }
        "command" => {
            if !auth::apps_allowed(app, u.i("id")) {
                return Err(forbidden("This plan does not allow running programs"));
            }
            if sup::split(&command).is_empty() {
                return Err(bad("Enter a command"));
            }
        }
        _ => return Err(bad("Choose a task type")),
    }
    Ok((name, schedule, kind, command, ver))
}
pub async fn create_cron(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    let u = ctx.owner(&app, &b)?;
    auth::check_limit(&app, u.i("id"), "cron")?;
    let v = cron_values(&app, &u, &b)?;
    app.db.exec("INSERT INTO cron_jobs(user_id,name,schedule,kind,command,php_version) VALUES(?,?,?,?,?,?)", params![u.i("id"), v.0, v.1, v.2, v.3, v.4])?;
    ctx.log(&app, "task.create", v.0);
    ok()
}
pub async fn update_cron(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let j = ctx.own(&app, "cron_jobs", id)?;
    if b.has("enabled") && !b.has("schedule") {
        app.db.exec("UPDATE cron_jobs SET enabled=? WHERE id=?", params![b.b("enabled"), id])?;
    } else {
        let u = ctx.user(&app, j.i("user_id"))?;
        let v = cron_values(&app, &u, &b)?;
        app.db.exec("UPDATE cron_jobs SET name=?,schedule=?,kind=?,command=?,php_version=? WHERE id=?", params![v.0, v.1, v.2, v.3, v.4, id])?;
    }
    ctx.log(&app, "task.update", j.s("name"));
    ok()
}
pub async fn delete_cron(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let j = ctx.own(&app, "cron_jobs", id)?;
    app.db.exec("DELETE FROM cron_jobs WHERE id=?", [id])?;
    ctx.log(&app, "task.delete", j.s("name"));
    ok()
}
pub async fn run_cron(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let j = ctx.own(&app, "cron_jobs", id)?;
    if j["last_status"] == "running" {
        return Err(bad("This task is already running"));
    }
    tokio::spawn(sched::execute(app.clone(), j.clone()));
    ctx.log(&app, "task.run", j.s("name"));
    ok()
}

// ---- Backups ----
/// Automatic backups: the schedule of the server and those of the accounts.
pub async fn schedules(State(app): State<S>, ctx: Ctx) -> R {
    let rows: Vec<Value> = all(&app, &ctx, "backup_schedules", "t.*", "u.username")?.into_iter().map(|mut j| {
        if let Some(p) = schedule::of(&j) { j["next"] = p.json()["next"].clone(); }
        j
    }).collect();
    Ok(Json(json!({ "server": schedule::server(&app).map(|p| p.json()), "most": backup::keep(&app), "accounts": rows })))
}
pub async fn set_schedule(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    let off = b.s("every").is_empty();
    let plan = schedule::of(&b);
    if plan.is_none() && !off {
        return Err(bad("Choose how often, the day and a time such as 03:00"));
    }
    let keep = b.i("keep");
    if b.b("all") {
        ctx.admin()?;
        if !off {
            app.db.set_setting("backup_keep", &keep.clamp(1, 1000).to_string())?;
        }
        schedule::set_server(&app, plan.as_ref())?;
        ctx.log(&app, "backup.schedule", "");
        return ok();
    }
    let u = ctx.owner(&app, &b)?;
    match plan {
        None => { app.db.exec("DELETE FROM backup_schedules WHERE user_id=?", [u.i("id")])?; }
        Some(p) => {
            let most = backup::keep(&app);
            if !(1..=most).contains(&keep) {
                return Err(bad(format!("Between 1 and {most} backups can be kept")));
            }
            // A new time counts from now on, it does not start a backup at once.
            app.db.exec("INSERT INTO backup_schedules(user_id,every,at,day,keep,last,zone,kind) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)
                ON CONFLICT(user_id) DO UPDATE SET every=?2,at=?3,day=?4,keep=?5,last=?6,zone=?7,kind=?8,enabled=1", params![u.i("id"), p.every, p.at.format("%H:%M").to_string(), p.day, keep, chrono::Local::now().timestamp(), p.zone, kind_in(&b)?])?;
        }
    }
    ctx.log(&app, "backup.schedule", u.s("username"));
    ok()
}
pub async fn backups(State(app): State<S>, ctx: Ctx) -> R {
    Ok(Json(json!(all(&app, &ctx, "backups", "t.id,t.file,t.size,t.status,t.note,t.kind,t.created_at", "t.id DESC")?)))
}
/// The kind of backup somebody asks for. Nothing said means everything.
fn kind_in(b: &Value) -> Result<String, E> {
    match b.s("kind").as_str() { "" => Ok("all".into()), k if backup::KINDS.contains(&k) => Ok(k.into()), _ => Err(bad("Choose what to back up")) }
}
pub async fn create_backup(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    let u = ctx.owner(&app, &b)?;
    if app.busy_users.lock().unwrap().contains(&u.i("id")) {
        return Err(bad("A backup or restore is already running for this account"));
    }
    let (kind, only) = (kind_in(&b)?, b.s("database"));
    if kind == "sql" {
        let n = app.db.int("SELECT COUNT(*) FROM databases WHERE user_id=?1 AND (?2='' OR name=?2)", params![u.i("id"), only])?;
        if n == 0 { return Err(bad(if only.is_empty() { "This account has no databases yet" } else { "Database not found" })) }
        if !crate::services::mysql::running(&app) { return Err(bad("The database server is not running")) }
    }
    ctx.log(&app, "backup.create", u.s("username"));
    let app = app.clone();
    tokio::spawn(async move {
        if let Err(e) = backup::create(&app, &u, "Manual", &kind, (!only.is_empty()).then_some(only.as_str())).await {
            tracing::warn!("backup {}: {}", u.s("username"), e.message());
        }
    });
    ok()
}
fn file_of(app: &S, b: &Value) -> Result<std::path::PathBuf, E> {
    if b["status"] != "ready" {
        return Err(bad("This backup is not finished"));
    }
    paths::existing(&backup::dir(app, &b.s("owner")), &b.s("file"))
}
pub async fn download_backup(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> Result<Response, E> {
    let b = ctx.own(&app, "backups", id)?;
    ctx.log(&app, "backup.download", b.s("file"));
    super::send_file(&file_of(&app, &b)?, &b.s("file")).await
}
pub async fn backup_content(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Query(q): Query<Value>) -> R {
    let b = ctx.own(&app, "backups", id)?;
    let (f, dir) = (file_of(&app, &b)?, q.s("path"));
    let (items, mut dbs) = tokio::task::spawn_blocking(move || backup::content(&f, &dir)).await??;
    for d in &mut dbs { d["there"] = json!(app.db.int("SELECT COUNT(*) FROM databases WHERE user_id=? AND name=?", params![b.i("user_id"), d.s("name")])? > 0); }
    Ok(Json(json!({"items": items, "databases": dbs, "owner": b["owner"], "user_id": b["user_id"], "created_at": b["created_at"], "file": b["file"]})))
}
/// A zip from somewhere else. It is only stored and looked into here, nothing changes yet.
pub async fn import_backup(State(app): State<S>, ctx: Ctx, Query(q): Query<Value>, mut m: Multipart) -> R {
    let u = ctx.owner(&app, &q)?;
    let (uid, name) = (u.i("id"), u.s("username"));
    while let Some(f) = m.next_field().await.map_err(|_| bad("The upload was interrupted"))? {
        if f.file_name().is_none() { continue }
        let (tmp, from, size) = super::receive(&app, f, app.room(uid), None).await?;
        let look = { let t = tmp.clone(); tokio::task::spawn_blocking(move || backup::inspect(&t)).await? };
        let r = (|| {
            look?;
            let folder = backup::dir(&app, &name);
            std::fs::create_dir_all(&folder)?;
            let file = format!("{name}-{}-{}-import.zip", chrono::Local::now().format("%Y%m%d-%H%M%S"), secret::random(4).to_lowercase());
            std::fs::rename(&tmp, folder.join(&file))?;
            let id = app.db.insert("INSERT INTO backups(user_id,file,size,status,note,kind) VALUES(?,?,?,'ready',?,'import')", params![uid, file, size as i64, from.chars().take(200).collect::<String>()])?;
            backup::prune(&app, uid, &folder, "import");
            Ok::<_, E>(id)
        })();
        let _ = std::fs::remove_file(&tmp);
        let id = r?;
        ctx.log(&app, "backup.import", format!("{name}: {from}"));
        return Ok(Json(json!({"id": id})));
    }
    Err(bad("Choose a .zip file"))
}
/// What an uploaded zip holds, and where it could go.
pub async fn inside_backup(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let b = ctx.own(&app, "backups", id)?;
    let f = file_of(&app, &b)?;
    let mut x = tokio::task::spawn_blocking(move || backup::inspect(&f)).await??;
    let uid = b.i("user_id");
    x["owner"] = b["owner"].clone();
    x["name"] = b["note"].clone();
    x["sites"] = json!(app.db.rows("SELECT id,name,docroot FROM domains WHERE user_id=? AND kind<>'alias' ORDER BY kind<>'domain',name", [uid])?);
    x["databases"] = json!(app.db.rows("SELECT id,name FROM databases WHERE user_id=? ORDER BY name", [uid])?);
    Ok(Json(x))
}
pub async fn place_backup(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(q): Json<Value>) -> R {
    let b = ctx.own(&app, "backups", id)?;
    let (f, uid) = (file_of(&app, &b)?, b.i("user_id"));
    let u = ctx.user(&app, uid)?;
    let to = match q.s("to").as_str() {
        "home" => Some(String::new()),
        "site" => Some(app.db.row("SELECT docroot FROM domains WHERE id=? AND user_id=? AND kind<>'alias'", [q.i("domain_id"), uid])?.ok_or_else(|| not_found("Choose a website"))?.s("docroot")),
        _ => None,
    };
    let mut want = vec![];
    for d in q["databases"].as_array().into_iter().flatten() {
        let db = app.db.row("SELECT * FROM databases WHERE id=? AND user_id=?", [d.i("id"), uid])?.ok_or_else(|| not_found("Database not found"))?;
        if want.iter().any(|(_, x): &(String, Value)| x.i("id") == db.i("id")) { return Err(bad("Choose a different database for each file")) }
        want.push((d.s("path"), db));
    }
    if to.is_none() && want.is_empty() { return Err(bad("Choose files or databases")) }
    if q.b("safe") { backup::create(&app, &u, "Before an import", "all", None).await?; }
    ctx.log(&app, "backup.place", b.s("note"));
    let r = backup::place(&app, &u, &f, to, want).await;
    app.refresh_usage().await;
    r?;
    Ok(Json(json!({"message": "Import finished"})))
}
/// Some files and databases out of a backup.
async fn restore_some(app: &S, ctx: &Ctx, b: &Value, f: &std::path::Path, q: &Value) -> R {
    let list = |k: &str| q[k].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect::<Vec<_>>();
    let (files, dbs, uid) = (list("files"), list("databases"), b.i("user_id"));
    if files.is_empty() && dbs.is_empty() { return Err(bad("Choose files or databases")) }
    let u = ctx.user(app, uid)?;
    let at = f.to_path_buf();
    let (_, there) = tokio::task::spawn_blocking(move || backup::content(&at, "")).await??;
    for n in &dbs {
        if !there.iter().any(|d| d.s("name") == *n) { return Err(not_found("This database is not in the backup")) }
        // A database that was deleted meanwhile comes back, if the plan still has room for it.
        if app.db.int("SELECT COUNT(*) FROM databases WHERE name=?", [n])? == 0 {
            if !n.starts_with(&format!("{}_", u.s("username"))) || !crate::services::mysql::valid_ident(n) { return Err(bad("This database belongs to another account")) }
            auth::check_limit(app, uid, "databases")?;
            super::databases::make(app, uid, n).await?;
        }
    }
    let beside = q.b("beside").then(|| format!("restored-{}", chrono::Local::now().format("%Y%m%d-%H%M%S")));
    ctx.log(app, "backup.restore", b.s("file"));
    backup::restore_part(app, &u, f, files, dbs, beside.clone()).await?;
    app.refresh_usage().await;
    Ok(Json(json!({"message": "Restored", "folder": beside})))
}
pub async fn restore_backup(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(q): Json<Value>) -> R {
    let b = ctx.own(&app, "backups", id)?;
    let f = file_of(&app, &b)?;
    if b["kind"] == "import" { return Err(bad("Choose where the files of this import go")) }
    if q["files"].is_array() || q["databases"].is_array() { return restore_some(&app, &ctx, &b, &f, &q).await }
    ctx.log(&app, "backup.restore", b.s("file"));
    let msg = backup::restore(&app, &ctx.user(&app, b.i("user_id"))?, &f).await?;
    app.refresh_usage().await;
    Ok(Json(json!({"message": msg})))
}
pub async fn delete_backup(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let b = ctx.own(&app, "backups", id)?;
    if b["status"] == "running" {
        return Err(bad("Wait until this backup has finished"));
    }
    let _ = std::fs::remove_file(backup::dir(&app, &b.s("owner")).join(b.s("file")));
    app.db.exec("DELETE FROM backups WHERE id=?", [id])?;
    ctx.log(&app, "backup.delete", b.s("file"));
    ok()
}
