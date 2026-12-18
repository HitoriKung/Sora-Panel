//! Notices at the top of the panel: from the administrator to everybody, from a reseller to their customers.
use crate::{auth::Ctx, db::J, error::*, state::S};
use axum::{extract::{Path, State}, Json};
use rusqlite::params;
use serde_json::{json, Value};

pub async fn list(State(app): State<S>, ctx: Ctx) -> R {
    ctx.staff()?;
    let who = if ctx.is_admin() { "u.role='admin'".to_string() } else { format!("a.user_id={}", ctx.id) };
    Ok(Json(json!(app.db.rows(&format!("SELECT a.*,u.username AS author,(SELECT COUNT(*) FROM announcement_seen s WHERE s.announcement_id=a.id) AS seen FROM announcements a JOIN users u ON u.id=a.user_id WHERE {who} ORDER BY a.id DESC LIMIT 200"), [])?)))
}
/// What this account has to see at the moment.
pub async fn now(State(app): State<S>, ctx: Ctx) -> R {
    let at = chrono::Utc::now().timestamp();
    Ok(Json(json!(app.db.rows(
        "SELECT a.id,a.kind,a.title,a.body,a.starts,a.ends FROM announcements a JOIN users w ON w.id=a.user_id JOIN users u ON u.id=?1
         WHERE a.starts<=?2 AND (a.ends=0 OR a.ends>?2) AND NOT EXISTS(SELECT 1 FROM announcement_seen s WHERE s.user_id=u.id AND s.announcement_id=a.id)
         AND (a.user_id=u.id OR (w.role='admin' AND (a.audience='all' OR a.audience=u.role)) OR (w.role='reseller' AND u.parent_id=w.id))
         ORDER BY CASE a.kind WHEN 'urgent' THEN 0 WHEN 'maintenance' THEN 1 ELSE 2 END,a.id DESC LIMIT 5", params![ctx.id, at])?)))
}
struct Text { kind: String, title: String, body: String, audience: String, starts: i64, ends: i64 }
fn read(ctx: &Ctx, b: &Value) -> Result<Text, E> {
    let now = chrono::Utc::now().timestamp();
    let t = Text { kind: b.s("kind"), title: b.s("title"), body: b.s("body"), audience: if ctx.is_admin() && b.has("audience") { b.s("audience") } else { "all".into() }, starts: if b.i("starts") > 0 { b.i("starts") } else { now }, ends: b.i("ends").max(0) };
    if !["info", "maintenance", "urgent"].contains(&t.kind.as_str()) || !["all", "user", "reseller"].contains(&t.audience.as_str()) { return Err(bad("Choose a kind and who should see it")) }
    if t.title.is_empty() || t.title.chars().count() > 150 || t.body.chars().count() > 2000 { return Err(bad("The title can have 150 characters and the text 2000")) }
    if t.ends > 0 && t.ends <= t.starts { return Err(bad("The end must be after the beginning")) }
    Ok(t)
}
pub async fn create(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    ctx.staff()?;
    let t = read(&ctx, &b)?;
    let id = app.db.insert("INSERT INTO announcements(user_id,kind,title,body,audience,starts,ends) VALUES(?,?,?,?,?,?,?)", params![ctx.id, t.kind, t.title, t.body, t.audience, t.starts, t.ends])?;
    ctx.log(&app, "announcement.create", &t.title);
    Ok(Json(json!({"id": id})))
}
fn mine(app: &S, ctx: &Ctx, id: i64) -> Result<Value, E> {
    ctx.staff()?;
    let a = app.db.row("SELECT a.*,u.role AS by_role FROM announcements a JOIN users u ON u.id=a.user_id WHERE a.id=?", [id])?.ok_or_else(|| not_found("Not found"))?;
    if a.i("user_id") == ctx.id || ctx.is_admin() && a["by_role"] == "admin" { Ok(a) } else { Err(not_found("Not found")) }
}
pub async fn update(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    mine(&app, &ctx, id)?;
    let t = read(&ctx, &b)?;
    app.db.exec("UPDATE announcements SET kind=?,title=?,body=?,audience=?,starts=?,ends=? WHERE id=?", params![t.kind, t.title, t.body, t.audience, t.starts, t.ends, id])?;
    // Changed news are news again.
    app.db.exec("DELETE FROM announcement_seen WHERE announcement_id=?", [id])?;
    ctx.log(&app, "announcement.update", &t.title);
    ok()
}
pub async fn remove(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let a = mine(&app, &ctx, id)?;
    app.db.exec("DELETE FROM announcements WHERE id=?", [id])?;
    ctx.log(&app, "announcement.delete", a.s("title"));
    ok()
}
pub async fn seen(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    // Who only helps a customer must not read the news for them.
    if ctx.real.is_none() { app.db.exec("INSERT OR IGNORE INTO announcement_seen(user_id,announcement_id) SELECT ?,id FROM announcements WHERE id=? AND kind<>'urgent'", [ctx.id, id])?; }
    ok()
}
