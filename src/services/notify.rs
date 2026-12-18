//! Telling people: a notification under the bell of the panel, on their devices if they allowed it,
//! and by email once an administrator has set a sender address.
use super::mail;
use crate::{db::J, state::S};

pub fn send(app: &S, to: &str, subject: &str, text: &str) {
    let from = app.db.setting("mail_from");
    if !mail::valid_address(&from) || !mail::valid_address(to) { return }
    let (app, to, subject, text) = (app.clone(), to.to_string(), subject.replace(['\r', '\n'], " "), text.to_string());
    tokio::spawn(async move {
        let name = super::brand::name(&app).replace(['"', '<', '>'], "");
        let msg = (|| anyhow::Ok(lettre::Message::builder().from(format!("\"{name}\" <{from}>").parse()?).to(to.parse()?).subject(subject).body(text)?.formatted()))();
        if let Ok(raw) = msg { let _ = mail::deliver(&app, &from, &to, &raw).await; }
    });
}
/// Kinds of notification: good news, plain news, something to look at, something that went wrong, a message from a person.
pub const KINDS: &[&str] = &["good", "info", "warn", "bad", "message"];
/// A notification under the bell, also sent to the devices of the account. No email.
pub fn note(app: &S, uid: i64, kind: &str, title: &str, body: &str, link: &str) { note_from(app, uid, kind, title, body, link, "") }
pub fn note_from(app: &S, uid: i64, kind: &str, title: &str, body: &str, link: &str, sender: &str) {
    let kind = if KINDS.contains(&kind) { kind } else { "info" };
    let body: String = body.chars().take(600).collect();
    let ok = app.db.exec("INSERT INTO notes(user_id,kind,title,body,link,sender,created_at) VALUES(?,?,?,?,?,?,?)",
        rusqlite::params![uid, kind, title, &body, link, sender, chrono::Utc::now().timestamp()]);
    if ok.is_err() { return }
    // The newest 200 are kept.
    let _ = app.db.exec("DELETE FROM notes WHERE user_id=?1 AND id NOT IN (SELECT id FROM notes WHERE user_id=?1 ORDER BY id DESC LIMIT 200)", [uid]);
    super::push::send(app, uid, title, &body, link);
}
/// The same to every active administrator.
pub fn note_admins(app: &S, kind: &str, title: &str, body: &str, link: &str) {
    for u in app.db.rows("SELECT id FROM users WHERE role='admin' AND status='active'", []).unwrap_or_default() { note(app, u.i("id"), kind, title, body, link) }
}
/// Bad news reads as bad news, also when it was written for email.
fn kind_of(subject: &str) -> &'static str {
    let s = subject.to_lowercase();
    if s.starts_with("ticket #") { return "message" }
    if ["fail", "could not", "เต็มแล้ว", "หมดแล้ว"].iter().any(|w| s.contains(w)) { "bad" }
    else if ["suspicious", "almost", "full", "used up", "new sign in", "ใกล้"].iter().any(|w| s.contains(w)) { "warn" }
    else { "info" }
}
/// A notification and an email.
pub fn user(app: &S, uid: i64, subject: &str, text: &str) { user_at(app, uid, subject, text, "") }
pub fn user_at(app: &S, uid: i64, subject: &str, text: &str, link: &str) {
    note(app, uid, kind_of(subject), subject, text, link);
    if let Ok(Some(u)) = app.db.row("SELECT email FROM users WHERE id=?", [uid]) { send(app, &u.s("email"), subject, text) }
}
pub fn admins_at(app: &S, subject: &str, text: &str, link: &str) {
    for u in app.db.rows("SELECT id,email FROM users WHERE role='admin' AND status='active'", []).unwrap_or_default() {
        note(app, u.i("id"), kind_of(subject), subject, text, link);
        send(app, &u.s("email"), subject, text);
    }
}
