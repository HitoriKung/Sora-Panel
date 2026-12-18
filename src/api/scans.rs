//! The security check of files.
use crate::{auth::Ctx, db::J, error::*, os, paths, services::scan, state::S};
use axum::{extract::{Path, State}, Json};
use serde_json::{json, Value};

pub async fn list(State(app): State<S>, ctx: Ctx) -> R {
    let mut v = app.db.rows(&format!("SELECT u.id AS user_id,u.username AS owner,s.at,s.files,s.status,s.changed FROM users u LEFT JOIN scans s ON s.user_id=u.id WHERE {} ORDER BY u.username", ctx.scope("u.id")), [])?;
    for a in &mut v { a["changed"] = serde_json::from_str(&a.s("changed")).unwrap_or(Value::Null); }
    let hits = super::hosting::all(&app, &ctx, "scan_hits", "t.id,t.path,t.level,t.reason,t.size,t.changed,t.safe,t.found_at", "t.safe,t.level,u.username,t.path")?;
    let held = super::hosting::all(&app, &ctx, "quarantine", "t.id,t.path,t.size,t.reason,t.at", "t.at DESC")?;
    Ok(Json(json!({"accounts": v, "hits": hits, "quarantine": held, "daily": app.db.setting("scan_daily") != "0"})))
}
pub async fn start(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    let ids = if b.b("all") { app.db.rows(&format!("SELECT id FROM users u WHERE {}", ctx.scope("u.id")), [])?.iter().map(|u| u.i("id")).collect() } else { vec![ctx.owner(&app, &b)?.i("id")] };
    if !scan::start(&app, ids, false) { return Err(bad("A check is already running. Try again in a moment.")) }
    ctx.log(&app, "scan.start", "");
    ok()
}
pub async fn settings(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    ctx.admin()?;
    app.db.set_setting("scan_daily", if b.b("daily") { "1" } else { "0" })?;
    ok()
}
/// Every dangerous file that nobody declared harmless.
pub async fn quarantine_all(State(app): State<S>, ctx: Ctx) -> R {
    let list = super::hosting::all(&app, &ctx, "scan_hits", "t.id,t.path,t.reason", "t.id")?;
    let (mut n, mut failed) = (0, 0);
    for h in list.iter().filter(|h| app.db.int("SELECT COUNT(*) FROM scan_hits WHERE id=? AND level='bad' AND safe=0", [h.i("id")]).unwrap_or(0) > 0) {
        match scan::quarantine(&app, h.i("user_id"), &h.s("owner"), &h.s("path"), &h.s("reason")) { Ok(_) => n += 1, Err(_) => failed += 1 }
    }
    ctx.log(&app, "scan.quarantine", format!("{n} files"));
    Ok(Json(json!({"moved": n, "failed": failed})))
}
pub async fn held(State(app): State<S>, ctx: Ctx, Path((id, action)): Path<(i64, String)>) -> R {
    let q = ctx.own(&app, "quarantine", id)?;
    match action.as_str() {
        "restore" => scan::restore(&app, &q)?,
        "delete" => scan::destroy(&app, id)?,
        _ => return Err(not_found("Unknown action")),
    }
    ctx.log(&app, &format!("quarantine.{action}"), format!("{}:/{}", q.s("owner"), q.s("path")));
    ok()
}
pub async fn action(State(app): State<S>, ctx: Ctx, Path((id, action)): Path<(i64, String)>) -> R {
    let h = ctx.own(&app, "scan_hits", id)?;
    let path = h.s("path");
    match action.as_str() {
        "safe" => { app.db.exec("UPDATE scan_hits SET safe=1 WHERE id=?", [id])?; }
        "unsafe" => { app.db.exec("UPDATE scan_hits SET safe=0 WHERE id=?", [id])?; }
        "quarantine" => scan::quarantine(&app, h.i("user_id"), &h.s("owner"), &path, &h.s("reason"))?,
        "trash" => {
            let home = app.cfg.home(&h.s("owner"));
            let (dir, name) = path.rsplit_once('/').map(|(d, n)| (d.to_string(), n.to_string())).unwrap_or((String::new(), path.clone()));
            if !paths::valid_name(&name) { return Err(bad("This file cannot be moved")) }
            match os::work(h.i("user_id"), move || super::files::to_trash(&home, &dir, vec![name])).await? {
                // Already gone is as good as moved.
                Err(E::Http(axum::http::StatusCode::NOT_FOUND, _)) | Ok(_) => {}
                Err(e) => return Err(e),
            }
            app.db.exec("DELETE FROM scan_hits WHERE id=?", [id])?;
        }
        _ => return Err(not_found("Unknown action")),
    }
    ctx.log(&app, &format!("scan.{action}"), format!("{}:/{path}", h.s("owner")));
    ok()
}
