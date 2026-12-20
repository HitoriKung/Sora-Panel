//! Support tickets. Customers write to whoever sold them the account: their reseller, or the administrator.
use crate::{auth::Ctx, db::J, error::*, services::notify, state::S};
use axum::{extract::{Path, State}, Json};
use rusqlite::params;
use serde_json::{json, Value};

/// Unread tickets for the badge in the menu.
pub fn unread(app: &S, ctx: &Ctx) -> i64 {
    let mine = app.db.int("SELECT COUNT(*) FROM tickets WHERE user_id=? AND owner_unread=1", [ctx.id]).unwrap_or(0);
    let q = match ctx.role.as_str() {
        // The administrator answers direct customers and resellers; a reseller answers their own customers.
        "admin" => "SELECT COUNT(*) FROM tickets t JOIN users u ON u.id=t.user_id LEFT JOIN users p ON p.id=u.parent_id WHERE t.staff_unread=1 AND t.user_id<>?1 AND (p.role IS NULL OR p.role='admin')",
        "reseller" => "SELECT COUNT(*) FROM tickets t JOIN users u ON u.id=t.user_id WHERE t.staff_unread=1 AND u.parent_id=?1",
        _ => return mine,
    };
    mine + app.db.int(q, [ctx.id]).unwrap_or(0)
}

pub async fn list(State(app): State<S>, ctx: Ctx) -> R {
    Ok(Json(json!(app.db.rows(
        &format!("SELECT t.id,t.subject,t.priority,t.status,t.created_at,t.updated_at,u.username AS owner,t.user_id, CASE WHEN t.user_id={} THEN t.owner_unread ELSE t.staff_unread END AS unread
                  FROM tickets t JOIN users u ON u.id=t.user_id WHERE {} ORDER BY t.status='closed', t.updated_at DESC LIMIT 500", ctx.id, ctx.scope("t.user_id")),
        [],
    )?)))
}
fn body(b: &Value) -> Result<String, E> {
    let t = b["text"].as_str().unwrap_or("").trim().to_string();
    if t.is_empty() { return Err(bad("Write a message first")) }
    if t.chars().count() > 20_000 { return Err(bad("A message can have 20000 characters")) }
    Ok(t)
}
/// The people who answer this account's tickets.
fn tell_staff(app: &S, uid: i64, subject: &str, text: &str, link: &str) {
    let boss = app.db.row("SELECT p.id,p.role FROM users u JOIN users p ON p.id=u.parent_id WHERE u.id=?", [uid]).ok().flatten();
    match boss.filter(|b| b["role"] == "reseller") { Some(b) => notify::user_at(app, b.i("id"), subject, text, link), None => notify::admins_at(app, subject, text, link) }
}

pub async fn create(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    let u = ctx.owner(&app, &b)?;
    let (uid, subject, text) = (u.i("id"), b.s("subject").chars().take(150).collect::<String>(), body(&b)?);
    if subject.is_empty() { return Err(bad("Give the ticket a subject")) }
    let priority = if ["low", "normal", "high"].contains(&b.s("priority").as_str()) { b.s("priority") } else { "normal".into() };
    if app.db.int("SELECT COUNT(*) FROM tickets WHERE user_id=? AND status<>'closed'", [uid])? >= 50 {
        return Err(bad("There are already 50 open tickets. Close some of them first."));
    }
    let staff = uid != ctx.id;
    if !staff && ctx.role == "user" && !crate::services::options::on(&app, "tickets_on") { return Err(forbidden("Support tickets are turned off on this server")) }
    let id = app.db.insert("INSERT INTO tickets(user_id,subject,priority,status,owner_unread,staff_unread) VALUES(?,?,?,?,?,?)", params![uid, subject, priority, if staff { "answered" } else { "open" }, staff, !staff])?;
    app.db.exec("INSERT INTO ticket_messages(ticket_id,author,staff,body) VALUES(?,?,?,?)", params![id, ctx.username, staff, text])?;
    ctx.log(&app, "ticket.create", format!("#{id} {subject}"));
    let title = format!("Ticket #{id}: {subject}");
    let link = format!("ticket/{id}");
    if staff { notify::user_at(&app, uid, &title, &text, &link) } else { tell_staff(&app, uid, &title, &format!("From {}:\n\n{text}", ctx.username), &link) }
    Ok(Json(json!({"id": id})))
}
pub async fn get(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let mut t = ctx.own(&app, "tickets", id)?;
    if ctx.real.is_none() && !ctx.session.is_empty() {
        app.db.exec(if t.i("user_id") == ctx.id { "UPDATE tickets SET owner_unread=0 WHERE id=?" } else { "UPDATE tickets SET staff_unread=0 WHERE id=?" }, [id])?;
    }
    t["mine"] = json!(t.i("user_id") == ctx.id);
    t["messages"] = json!(app.db.rows("SELECT id,author,staff,body,created_at FROM ticket_messages WHERE ticket_id=? ORDER BY id", [id])?);
    Ok(Json(t))
}
pub async fn reply(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let t = ctx.own(&app, "tickets", id)?;
    let text = body(&b)?;
    if app.db.int("SELECT COUNT(*) FROM ticket_messages WHERE ticket_id=?", [id])? >= 500 {
        return Err(bad("This ticket is full. Please open a new one."));
    }
    let staff = t.i("user_id") != ctx.id;
    app.db.exec("INSERT INTO ticket_messages(ticket_id,author,staff,body) VALUES(?,?,?,?)", params![id, ctx.username, staff, text])?;
    app.db.exec("UPDATE tickets SET status=?,owner_unread=?,staff_unread=?,updated_at=CURRENT_TIMESTAMP WHERE id=?", params![if staff { "answered" } else { "open" }, staff, !staff, id])?;
    ctx.log(&app, "ticket.reply", format!("#{id}"));
    let title = format!("Ticket #{id}: {}", t.s("subject"));
    let link = format!("ticket/{id}");
    if staff { notify::user_at(&app, t.i("user_id"), &title, &text, &link) } else { tell_staff(&app, ctx.id, &title, &format!("From {}:\n\n{text}", ctx.username), &link) }
    ok()
}
pub async fn update(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let t = ctx.own(&app, "tickets", id)?;
    let status = b.s("status");
    if !["open", "closed"].contains(&status.as_str()) { return Err(bad("Unknown status")) }
    app.db.exec("UPDATE tickets SET status=?,owner_unread=0,staff_unread=0,updated_at=CURRENT_TIMESTAMP WHERE id=?", params![status, id])?;
    ctx.log(&app, if status == "closed" { "ticket.close" } else { "ticket.reopen" }, format!("#{id} {}", t.s("subject")));
    ok()
}
pub async fn remove(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    ctx.staff()?;
    let t = ctx.own(&app, "tickets", id)?;
    app.db.exec("DELETE FROM tickets WHERE id=?", [id])?;
    ctx.log(&app, "ticket.delete", format!("#{id} {}", t.s("subject")));
    ok()
}
