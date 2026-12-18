//! Notifications under the bell: reading them, devices that get them, and messages from staff.
use crate::{auth::{self, Ctx}, db::J, error::*, services::{notify, push}, state::S};
use axum::{extract::{Path, Query, State}, http::{HeaderMap, Uri}, Extension, Json};
use rusqlite::params;
use serde_json::{json, Value};

type Tls = Option<Extension<auth::Https>>;
const COLS: &str = "id,kind,title,body,link,sender,seen,created_at";

/// The newest notifications, or only the ones after a given id when the bell looks again.
pub async fn list(State(app): State<S>, ctx: Ctx, Query(q): Query<Value>) -> R {
    let after = q.s("after").parse::<i64>().unwrap_or(0);
    let items = if after > 0 {
        app.db.rows(&format!("SELECT {COLS} FROM notes WHERE user_id=? AND id>? ORDER BY id DESC LIMIT 50"), params![ctx.id, after])?
    } else {
        app.db.rows(&format!("SELECT {COLS} FROM notes WHERE user_id=? ORDER BY id DESC LIMIT 200"), [ctx.id])?
    };
    Ok(Json(json!({"items": items, "unread": app.db.int("SELECT COUNT(*) FROM notes WHERE user_id=? AND seen=0", [ctx.id])?})))
}
pub async fn read(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    if b.b("all") {
        app.db.exec("UPDATE notes SET seen=1 WHERE user_id=? AND seen=0", [ctx.id])?;
    } else {
        for id in b["ids"].as_array().into_iter().flatten().filter_map(|v| v.as_i64()).take(200) {
            app.db.exec("UPDATE notes SET seen=1 WHERE id=? AND user_id=?", [id, ctx.id])?;
        }
    }
    ok()
}
pub async fn remove(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    app.db.exec("DELETE FROM notes WHERE id=? AND user_id=?", [id, ctx.id])?;
    ok()
}
/// Clear the list. Unread ones stay unless all are asked for.
pub async fn clear(State(app): State<S>, ctx: Ctx, Query(q): Query<Value>) -> R {
    let all = q.s("all") == "1";
    app.db.exec(if all { "DELETE FROM notes WHERE user_id=?" } else { "DELETE FROM notes WHERE user_id=? AND seen=1" }, [ctx.id])?;
    ok()
}

// ---- Devices ----
pub async fn push_key(State(app): State<S>, ctx: Ctx) -> R {
    Ok(Json(json!({"key": push::public_key(&app), "devices": app.db.int("SELECT COUNT(*) FROM push_subs WHERE user_id=?", [ctx.id])?})))
}
pub async fn push_on(State(app): State<S>, ctx: Ctx, https: Tls, uri: Uri, h: HeaderMap, Json(b): Json<Value>) -> R {
    ctx.in_person()?;
    let (end, p, a) = (b.s("endpoint"), b["keys"].s("p256dh"), b["keys"].s("auth"));
    if !push::allowed(&end) || end.len() > 1000 { return Err(bad("This browser uses a push service the panel does not know")) }
    let fine = |s: &str, n: std::ops::RangeInclusive<usize>| n.contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_=".contains(c));
    if !fine(&p, 80..=100) || !fine(&a, 16..=30) { return Err(bad("The browser sent incomplete keys")) }
    if app.db.int("SELECT COUNT(*) FROM push_subs WHERE user_id=?", [ctx.id])? >= 20 {
        app.db.exec("DELETE FROM push_subs WHERE id=(SELECT id FROM push_subs WHERE user_id=? ORDER BY id LIMIT 1)", [ctx.id])?;
    }
    let base = super::ai::base(&h, &uri, https.is_some());
    app.db.exec("INSERT INTO push_subs(user_id,endpoint,p256dh,auth,base,created_at) VALUES(?1,?2,?3,?4,?5,?6)
        ON CONFLICT(endpoint) DO UPDATE SET user_id=?1,p256dh=?3,auth=?4,base=?5", params![ctx.id, end, p, a, base, chrono::Utc::now().timestamp()])?;
    ctx.log(&app, "push.on", "");
    ok()
}
pub async fn push_off(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    app.db.exec("DELETE FROM push_subs WHERE endpoint=? AND user_id=?", params![b.s("endpoint"), ctx.id])?;
    ok()
}
pub async fn push_test(State(app): State<S>, ctx: Ctx) -> R {
    notify::note(&app, ctx.id, "good", "Notifications work", "This is how notifications from the panel look on this device.", "notifications");
    ok()
}

// ---- Messages from staff ----
/// Who a message can go to: one account, all customers, all resellers, or everybody below.
pub async fn send(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    ctx.staff()?;
    let clean = |s: String, n: usize| s.chars().filter(|c| !c.is_control() || *c == '\n').take(n).collect::<String>().trim().to_string();
    let (title, body) = (clean(b.s("title"), 120), clean(b.s("body"), 2000));
    if title.is_empty() { return Err(bad("Write a title")) }
    let kind = b.s("kind");
    let kind = if ["message", "info", "good", "warn", "bad"].contains(&kind.as_str()) { kind } else { "message".into() };
    let link = b.s("link");
    if link.len() > 100 || !link.chars().all(|c| c.is_ascii_alphanumeric() || "/-_".contains(c)) { return Err(bad("The page to open is not a page of the panel")) }
    let to = b.s("to");
    let ids: Vec<i64> = match (to.as_str(), ctx.is_admin()) {
        ("user", _) => vec![ctx.user(&app, b.i("user_id"))?.i("id")],
        ("customers", true) => ids(&app, "SELECT id FROM users WHERE role='user' AND status='active'", params![])?,
        ("customers", false) => ids(&app, "SELECT id FROM users WHERE parent_id=? AND status='active'", [ctx.id])?,
        ("resellers", true) => ids(&app, "SELECT id FROM users WHERE role='reseller' AND status='active'", params![])?,
        ("everyone", true) => ids(&app, "SELECT id FROM users WHERE role<>'admin' AND status='active'", params![])?,
        ("admins", true) => ids(&app, "SELECT id FROM users WHERE role='admin' AND status='active' AND id<>?", [ctx.id])?,
        _ => return Err(bad("Choose who gets the message")),
    };
    let ids: Vec<i64> = ids.into_iter().filter(|i| *i != ctx.id).collect();
    if ids.is_empty() { return Err(bad("Nobody gets this message: there is no active account in this group")) }
    let from = ctx.real.as_ref().map(|r| r.1.clone()).unwrap_or(ctx.username.clone());
    for id in &ids { notify::note_from(&app, *id, &kind, &title, &body, &link, &from) }
    ctx.log(&app, "note.send", format!("{to} ({}): {title}", ids.len()));
    Ok(Json(json!({"sent": ids.len()})))
}
fn ids<P: rusqlite::Params>(app: &S, sql: &str, p: P) -> Result<Vec<i64>, E> {
    Ok(app.db.rows(sql, p)?.iter().map(|r| r.i("id")).collect())
}
