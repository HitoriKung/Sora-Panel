//! Name, logo, colour and address of the panel as customers see it. A reseller's brand is shown to
//! their customers; the administrator's brand to everyone else.
use crate::{db::J, state::S};
use serde_json::{json, Value};
use std::{collections::HashMap, path::PathBuf};

/// The account that holds the brand of the server itself.
pub fn root(app: &S) -> i64 { app.db.int("SELECT MIN(id) FROM users WHERE role='admin'", []).unwrap_or(0) }

pub fn row(app: &S, uid: i64) -> Option<Value> { app.db.row("SELECT * FROM brands WHERE user_id=?", [uid]).ok().flatten() }

/// The brand an account sees.
pub fn of_user(app: &S, uid: i64) -> Value {
    let u = app.db.row("SELECT u.role,u.id,p.id AS pid,p.role AS prole FROM users u LEFT JOIN users p ON p.id=u.parent_id WHERE u.id=?", [uid]).ok().flatten().unwrap_or(Value::Null);
    let seller = if u["role"] == "reseller" { u.i("id") } else if u["prole"] == "reseller" { u.i("pid") } else { 0 };
    show(row(app, seller).or_else(|| row(app, root(app))))
}
/// The brand behind an address, before anyone has signed in.
pub fn of_host(app: &S, host: &str) -> Value {
    let id = app.brands.read().unwrap().get(host).copied();
    show(id.and_then(|i| row(app, i)).or_else(|| row(app, root(app))))
}
fn show(b: Option<Value>) -> Value {
    let Some(b) = b else { return json!({"name": "", "color": "", "logo": "", "support": "", "look": {}}) };
    let logo = b.s("logo").split_once(':').map(|(_, v)| format!("/api/brand/logo/{}?v={v}", b.i("user_id"))).unwrap_or_default();
    json!({"name": b["name"], "color": b["color"], "logo": logo, "support": b["support"], "look": serde_json::from_str::<Value>(&b.s("look_user")).unwrap_or_else(|_| json!({}))})
}
pub fn name(app: &S) -> String {
    row(app, root(app)).map(|b| b.s("name")).filter(|n| !n.is_empty()).unwrap_or("SORA PANEL".into())
}
pub fn logo_file(app: &S, uid: i64, ext: &str) -> PathBuf { app.cfg.data_dir.join("brands").join(format!("{uid}.{ext}")) }

/// The look for accounts that have not chosen one: that of their reseller, else that of the server.
pub fn look(app: &S, uid: i64) -> Value {
    let u = app.db.row("SELECT u.role,p.id AS pid,p.role AS prole FROM users u LEFT JOIN users p ON p.id=u.parent_id WHERE u.id=?", [uid]).ok().flatten().unwrap_or(Value::Null);
    let of = |id: i64, k: &str| row(app, id).and_then(|b| serde_json::from_str::<Value>(&b.s(k)).ok()).filter(|v| v.as_object().is_some_and(|o| !o.is_empty()));
    let found = match u["role"].as_str() {
        Some("reseller") => of(root(app), "look_reseller"),
        Some("user") => if u["prole"] == "reseller" { of(u.i("pid"), "look_user") } else { None }.or_else(|| of(root(app), "look_user")),
        _ => None,
    };
    found.unwrap_or_else(|| json!({}))
}

/// Which addresses lead to the panel instead of a website.
pub fn reload(app: &S) {
    let m: HashMap<String, i64> = app.db.rows("SELECT domain,user_id FROM brands WHERE domain<>''", []).unwrap_or_default().iter().map(|b| (b.s("domain").to_lowercase(), b.i("user_id"))).collect();
    *app.brands.write().unwrap() = m;
}
