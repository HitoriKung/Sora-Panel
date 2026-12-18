//! Updating the panel from its own pages, for administrators.
use crate::{auth::Ctx, db::J, error::*, services::update, state::S};
use axum::{extract::{Multipart, State}, Json};
use serde_json::{json, Value};

pub async fn get(State(app): State<S>, ctx: Ctx) -> R {
    ctx.admin()?;
    let latest: Value = serde_json::from_str(&app.db.setting("update_latest")).unwrap_or(Value::Null);
    let newer = latest.is_object() && update::newer(&latest.s("version"), update::VERSION);
    Ok(Json(json!({"version": update::VERSION, "problem": update::supported().err(), "url": app.db.setting("update_url"), "latest": latest, "newer": newer, "kept": update::kept(&app), "job": app.job_json("update")})))
}
pub async fn settings(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    ctx.admin()?;
    ctx.in_person()?;
    let url = b.s("url").trim().to_string();
    if !url.is_empty() && !url.starts_with("https://") { return Err(bad("The address must start with https://")) }
    app.db.set_setting("update_url", &url)?;
    ok()
}
pub async fn check(State(app): State<S>, ctx: Ctx) -> R {
    ctx.admin()?;
    let l = update::check(&app).await.map_err(|e| bad(format!("{e:#}")))?;
    Ok(Json(json!({"latest": l, "newer": update::newer(&l.s("version"), update::VERSION)})))
}
fn busy(app: &S) -> Result<(), E> {
    if app.job_running("update") { return Err(bad("An update is already running")) }
    update::supported().map_err(bad)
}
pub async fn install(State(app): State<S>, ctx: Ctx) -> R {
    ctx.admin()?;
    ctx.in_person()?;
    busy(&app)?;
    app.job("update", "running", 5, "Starting");
    let a = app.clone();
    tokio::spawn(async move { if let Err(e) = update::from_address(&a).await { a.job("update", "failed", 0, format!("{e:#}")) } });
    ctx.log(&app, "update.start", "");
    ok()
}
pub async fn upload(State(app): State<S>, ctx: Ctx, mut m: Multipart) -> R {
    ctx.admin()?;
    ctx.in_person()?;
    busy(&app)?;
    let f = m.next_field().await.ok().flatten().ok_or_else(|| bad("Choose the package"))?;
    let data = f.bytes().await.map_err(|_| bad("The package could not be received"))?;
    if data.len() > 300 << 20 { return Err(bad("The package is too large")) }
    app.job("update", "running", 5, "Starting");
    ctx.log(&app, "update.upload", "");
    update::install(&app, &data).await.map_err(|e| { app.job("update", "failed", 0, format!("{e:#}")); bad(format!("{e:#}")) })?;
    ok()
}
pub async fn rollback(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    ctx.admin()?;
    ctx.in_person()?;
    busy(&app)?;
    update::rollback(&app, &b.s("id")).map_err(|e| bad(format!("{e:#}")))?;
    ctx.log(&app, "update.rollback", b.s("id"));
    ok()
}
