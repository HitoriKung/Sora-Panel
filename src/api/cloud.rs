//! Google Drive: connecting it, and the copies of backups that are there.
use crate::{auth::Ctx, db::J, error::*, services::{drive, schedule}, state::S};
use axum::{extract::{Path, State}, Json};
use serde_json::{json, Value};

pub async fn status(State(app): State<S>, ctx: Ctx) -> R {
    ctx.admin()?;
    let set = |k: &str| app.db.setting(k);
    Ok(Json(json!({
        "connected": drive::connected(&app), "client_id": set("drive_client_id"), "has_secret": !set("drive_client_secret").is_empty(), "error": set("drive_error"),
        "on": set("drive_on") == "1", "keep": set("drive_keep").parse::<i64>().unwrap_or(14), "backup_at": set("backup_at"), "job": app.job_json("drive"), "has_key": !set("drive_key").is_empty(),
    })))
}
pub async fn connect(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    ctx.admin()?;
    ctx.in_person()?;
    let id = b.s("client_id");
    let secret = if b.s("client_secret").is_empty() { app.vault.unseal(&app.db.setting("drive_client_secret")) } else { b.s("client_secret") };
    if id.is_empty() || secret.is_empty() || id.len() > 300 || secret.len() > 300 {
        return Err(bad("Enter the client ID and the client secret"));
    }
    ctx.log(&app, "drive.start", "");
    Ok(Json(drive::connect(&app, &id, &secret).await?))
}
pub async fn disconnect(State(app): State<S>, ctx: Ctx) -> R {
    ctx.admin()?;
    drive::disconnect(&app).await?;
    ctx.log(&app, "drive.disconnect", "");
    ok()
}
pub async fn save(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    ctx.admin()?;
    let at = b.s("backup_at");
    if !at.is_empty() && chrono::NaiveTime::parse_from_str(&at, "%H:%M").is_err() {
        return Err(bad("Enter a time such as 03:00"));
    }
    if b.has("backup_at") {
        let p = schedule::server(&app);
        let (every, day, zone) = p.map(|p| (p.every, p.day as i64, p.zone)).unwrap_or(("day".into(), 1, schedule::here()));
        schedule::set_server(&app, schedule::Plan::read(&every, &at, day, zone).as_ref())?;
    }
    app.db.set_setting("drive_on", if b.b("on") { "1" } else { "0" })?;
    app.db.set_setting("drive_keep", &b.i("keep").clamp(1, 1000).to_string())?;
    ctx.log(&app, "drive.settings", "");
    ok()
}
/// Show the recovery key, or put in the key of an earlier installation.
pub async fn key(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    ctx.admin()?;
    super::session::confirm(&app, &ctx, &b).await?;
    let new = b.s("key");
    if !new.is_empty() {
        if !drive::valid_key(&new) {
            return Err(bad("This is not a valid recovery key"));
        }
        app.db.set_setting("drive_key", &app.vault.seal(&new))?;
        ctx.log(&app, "drive.key.replace", "");
        return ok();
    }
    ctx.log(&app, "drive.key.show", "");
    Ok(Json(json!({"key": drive::key(&app)?})))
}
pub async fn scan(State(app): State<S>, ctx: Ctx) -> R {
    ctx.admin()?;
    Ok(Json(json!({"found": drive::scan(&app).await.map_err(|e| bad(format!("{e:#}")))?})))
}

pub async fn list(State(app): State<S>, ctx: Ctx) -> R {
    let mut v = app.db.rows(&format!("SELECT c.id,c.file,c.size,c.status,c.note,c.created_at,u.username AS owner FROM cloud_backups c JOIN users u ON u.id=c.user_id WHERE {} ORDER BY c.file DESC", ctx.scope("c.user_id")), [])?;
    for b in &mut v {
        b["job"] = app.job_json(&format!("cloud-{}", b.i("id")));
    }
    Ok(Json(json!({"connected": drive::connected(&app), "list": v})))
}
pub async fn restore(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let b = ctx.own(&app, "cloud_backups", id)?;
    let job = format!("cloud-{id}");
    if b["status"] != "ready" || app.job_running(&job) {
        return Err(bad("This copy is not ready"));
    }
    let u = ctx.user(&app, b.i("user_id"))?;
    ctx.log(&app, "drive.restore", b.s("file"));
    app.job(&job, "running", 0, "Downloading");
    tokio::spawn(async move {
        match drive::restore(&app, &u, &b).await {
            Ok(m) => app.job(&job, "done", 100, m),
            Err(e) => app.job(&job, "failed", 0, e.message()),
        }
        app.refresh_usage().await;
    });
    ok()
}
pub async fn remove(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let b = ctx.own(&app, "cloud_backups", id)?;
    if b["status"] == "uploading" {
        return Err(bad("Wait until this upload has finished"));
    }
    drive::delete(&app, &b).await.map_err(|e| bad(format!("{e:#}")))?;
    ctx.log(&app, "drive.delete", b.s("file"));
    ok()
}
