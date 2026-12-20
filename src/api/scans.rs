//! The security check of files.
use crate::{auth::Ctx, db::J, error::*, os, paths, services::{scan, shield}, state::S};
use axum::{extract::{Path, State}, Json};
use serde_json::{json, Value};

pub async fn list(State(app): State<S>, ctx: Ctx) -> R {
    let mut v = app.db.rows(&format!("SELECT u.id AS user_id,u.username AS owner,s.at,s.files,s.status,s.changed FROM users u LEFT JOIN scans s ON s.user_id=u.id WHERE u.helper=0 AND {} ORDER BY u.username", ctx.scope("u.id")), [])?;
    for a in &mut v { a["changed"] = serde_json::from_str(&a.s("changed")).unwrap_or(Value::Null); }
    let hits = super::hosting::all(&app, &ctx, "scan_hits", "t.id,t.path,t.level,t.reason,t.size,t.changed,t.safe,t.found_at", "t.safe,t.level,u.username,t.path")?;
    let held = super::hosting::all(&app, &ctx, "quarantine", "t.id,t.path,t.size,t.reason,t.at,t.cleaned", "t.at DESC")?;
    Ok(Json(json!({"accounts": v, "hits": hits, "quarantine": held, "daily": app.db.setting("scan_daily") != "0", "shield": shield::look(&app)})))
}
pub async fn start(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    let ids = if b.b("all") { app.db.rows(&format!("SELECT id FROM users u WHERE u.helper=0 AND {}", ctx.scope("u.id")), [])?.iter().map(|u| u.i("id")).collect() } else { vec![ctx.owner(&app, &b)?.i("id")] };
    if !scan::start(&app, ids, false) { return Err(bad("A check is already running. Try again in a moment.")) }
    ctx.log(&app, "scan.start", "");
    ok()
}
pub async fn settings(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    ctx.admin()?;
    for (k, n) in [("scan_daily", "daily"), ("scan_upload", "upload"), ("scan_auto", "auto")] { if b.has(n) { app.db.set_setting(k, if b.b(n) { "1" } else { "0" })?; } }
    if b.has("shield") {
        ctx.in_person()?;
        let m = b.s("shield");
        if !["on", "watch", "off"].contains(&m.as_str()) { return Err(bad("Unknown value")) }
        app.db.set_setting("shield", &m)?;
        shield::reload(&app);
        ctx.log(&app, "shield.settings", &m);
    }
    ok()
}
/// What cleaning would take out, to look at before.
pub async fn preview(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let h = ctx.own(&app, "scan_hits", id)?;
    let v: Vec<String> = scan::preview(&app, h.i("user_id"), &h.s("owner"), &h.s("path"))?.into_iter().map(|t| if t.chars().count() > 3000 { format!("{} …", t.chars().take(3000).collect::<String>()) } else { t }).collect();
    Ok(Json(json!({"removes": v})))
}
/// What was stopped and found, for the accounts somebody looks after.
pub async fn incidents(State(app): State<S>, ctx: Ctx) -> R {
    shield::flush(&app);
    let (scope, now) = (ctx.scope("u.id"), chrono::Utc::now().timestamp());
    let rows = app.db.rows(&format!("SELECT i.*,u.username AS owner,d.name AS site FROM incidents i JOIN users u ON u.id=i.user_id LEFT JOIN domains d ON d.id=i.domain_id WHERE {scope} ORDER BY i.at DESC LIMIT 500"), [])?;
    let days = app.db.rows(&format!("SELECT date(i.at,'unixepoch') AS day,SUM(CASE WHEN i.kind='request' THEN i.n ELSE 0 END) AS requests,SUM(CASE WHEN i.kind='file' THEN 1 ELSE 0 END) AS files FROM incidents i JOIN users u ON u.id=i.user_id WHERE {scope} AND i.at>? GROUP BY 1 ORDER BY 1"), [now - 14 * 86400])?;
    let mut sites = app.db.rows(&format!("SELECT d.id,d.name,d.shield,u.username AS owner,(SELECT COALESCE(SUM(n),0) FROM incidents i WHERE i.domain_id=d.id AND i.kind='request' AND i.at>{}) AS stopped FROM domains d JOIN users u ON u.id=d.user_id WHERE {scope} AND d.kind<>'alias' ORDER BY stopped DESC,d.name", now - 7 * 86400), [])?;
    for s in &mut sites { s["shield"] = serde_json::from_str(&s.s("shield")).unwrap_or_default(); }
    let open = app.db.int(&format!("SELECT COUNT(*) FROM scan_hits h JOIN users u ON u.id=h.user_id WHERE {scope} AND h.safe=0"), [])?;
    let blocked = if ctx.is_admin() { crate::services::guard::status(&app)["total"].clone() } else { Value::Null };
    Ok(Json(json!({"rows": rows, "days": days, "sites": sites, "files": open, "settings": shield::look(&app), "blocked": blocked})))
}
/// The filter of one website: off, or paths that are left alone because the website needs them.
pub async fn shield_save(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    ctx.in_person()?;
    let d = ctx.own(&app, "domains", id)?;
    let mut skip = vec![];
    for s in b["skip"].as_array().into_iter().flatten().filter_map(|s| s.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
        if !s.starts_with('/') || s == "/" || s.len() > 300 || s.chars().any(|c| c.is_control() || c == '?') { return Err(bad("Write paths such as /api/search, or /tools/ for a whole folder")) }
        skip.push(s.to_string());
    }
    if skip.len() > 50 { return Err(bad("The list is too long")) }
    app.db.exec("UPDATE domains SET shield=? WHERE id=?", rusqlite::params![json!({"off": b.b("off"), "skip": skip}).to_string(), id])?;
    crate::services::web::reload(&app);
    ctx.log(&app, "shield.site", format!("{}{}", d.s("name"), if b.b("off") { ": off" } else { "" }));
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
        "clean" => scan::wash(&app, h.i("user_id"), &h.s("owner"), &path, &h.s("reason"))?,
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
