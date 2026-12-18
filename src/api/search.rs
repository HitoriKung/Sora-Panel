//! One search over everything an account may open, for the quick search (Ctrl+K).
use crate::{auth::Ctx, db::J, error::*, state::S};
use axum::{extract::{Query, State}, Json};
use serde_json::{json, Value};

pub async fn find(State(app): State<S>, ctx: Ctx, Query(q): Query<Value>) -> R {
    let text = q.s("q").chars().take(80).collect::<String>().replace(['\\', '%', '_'], "");
    if text.is_empty() { return Ok(Json(json!([]))) }
    let like = format!("%{text}%");
    let mut out = vec![];
    let (d, u, t) = (ctx.scope("d.user_id"), ctx.scope("u.id"), ctx.scope("t.user_id"));
    for (kind, sql) in [
        ("site", format!("SELECT d.id,d.name,u.username AS note FROM domains d JOIN users u ON u.id=d.user_id WHERE {d} AND d.kind<>'alias' AND d.name LIKE ?1 ORDER BY LENGTH(d.name)")),
        ("account", format!("SELECT u.id,u.username AS name,u.name AS note FROM users u WHERE {u} AND (u.username LIKE ?1 OR u.name LIKE ?1 OR u.email LIKE ?1) ORDER BY u.username")),
        ("db", format!("SELECT d.id,d.name,u.username AS note FROM databases d JOIN users u ON u.id=d.user_id WHERE {d} AND d.name LIKE ?1 ORDER BY d.name")),
        ("mail", format!("SELECT m.id,m.local||'@'||d.name AS name,u.username AS note FROM mailboxes m JOIN domains d ON d.id=m.domain_id JOIN users u ON u.id=d.user_id WHERE {d} AND m.local||'@'||d.name LIKE ?1 ORDER BY 2")),
        ("ticket", format!("SELECT t.id,t.subject AS name,u.username AS note FROM tickets t JOIN users u ON u.id=t.user_id WHERE {t} AND t.subject LIKE ?1 ORDER BY t.id DESC")),
    ] {
        if kind == "account" && ctx.role == "user" { continue }
        for mut r in app.db.rows(&format!("{sql} LIMIT 6"), [&like])? {
            r["kind"] = json!(kind);
            out.push(r);
        }
    }
    Ok(Json(json!(out)))
}
