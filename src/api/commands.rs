//! One command in the folder of a website or an application.
use crate::{auth::Ctx, db::J, error::*, services::{commands, laravel}, state::S};
use axum::{extract::{Query, State}, Json};
use serde_json::{json, Value};

pub async fn get(State(app): State<S>, ctx: Ctx, Query(q): Query<Value>) -> R {
    let uid = if q.i("user_id") > 0 { ctx.user(&app, q.i("user_id"))?.i("id") } else { ctx.id };
    Ok(Json(json!({"job": app.job_json(&commands::job(uid)), "text": super::domains::tail(&commands::log_file(&app, uid))})))
}
pub async fn start(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    let (x, mut place) = if b.i("app") > 0 {
        let a = ctx.own(&app, "apps", b.i("app"))?;
        let p = commands::Place { cwd: a.s("cwd"), php: String::new(), runtime: a.s("runtime"), env: a.s("env"), room: crate::services::apps::room(&a) };
        (a, p)
    } else {
        let d = ctx.own(&app, "domains", b.i("domain"))?;
        if d["kind"] == "alias" { return Err(bad("An alias follows the settings of its main domain")) }
        if app.job_running(&laravel::job(&d)) { return Err(bad("A command is still running for this website")) }
        let p = commands::Place { cwd: laravel::project(&app, &d).unwrap_or(d.s("docroot")), php: d.s("php_version"), runtime: String::new(), env: String::new(), room: String::new() };
        (d, p)
    };
    let (uid, owner) = (x.i("user_id"), x.s("owner"));
    if !b.s("folder").is_empty() { place.cwd = super::hosting::folder(&app, uid, &owner, &b.s("folder"))?; }
    let u = app.db.row("SELECT * FROM users WHERE id=?", [uid])?.ok_or_else(|| not_found("Not found"))?;
    let (cwd, line) = (place.cwd.clone(), b.s("command"));
    commands::start(&app, &u, place, &line)?;
    // Without its options, which may hold a password.
    ctx.log(&app, "command.run", format!("{}: {}", x.s("name"), brief(&line)));
    Ok(Json(json!({"ok": true, "folder": cwd, "user_id": uid})))
}
pub async fn stop(State(app): State<S>, ctx: Ctx, Query(q): Query<Value>) -> R {
    let uid = if q.i("user_id") > 0 { ctx.user(&app, q.i("user_id"))?.i("id") } else { ctx.id };
    commands::stop(&app, uid)?;
    ctx.log(&app, "command.stop", "");
    ok()
}
/// The beginning of a command, enough to know what it was.
pub fn brief(line: &str) -> String {
    line.split_whitespace().take(3).take_while(|w| !w.starts_with('-') && !w.contains(['=', '"', '\'', '@'])).collect::<Vec<_>>().join(" ")
}
