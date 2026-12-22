//! Telling people: a notification under the bell of the panel, on their devices if they allowed it,
//! and by email once an administrator has set a sender address.
use super::mail;
use crate::{db::J, state::S};

/// Can the panel send email at all?
pub fn ready(app: &S) -> bool { mail::valid_address(&app.db.setting("mail_from")) }
/// `uid` is the account it is about: the letter comes in the name its owner knows the panel by.
pub fn send(app: &S, uid: i64, to: &str, subject: &str, text: &str) { post(app, uid, to, subject, text, None) }
fn post(app: &S, uid: i64, to: &str, subject: &str, text: &str, html: Option<String>) {
    let from = app.db.setting("mail_from");
    if !mail::valid_address(&from) || !mail::valid_address(to) { return }
    let (app, to, subject, text) = (app.clone(), to.to_string(), subject.replace(['\r', '\n'], " "), text.to_string());
    let name = super::brand::name_for(&app, uid).replace(['"', '<', '>', '\\'], "");
    tokio::spawn(async move {
        let msg = (|| {
            let m = lettre::Message::builder().from(format!("\"{name}\" <{from}>").parse()?).to(to.parse()?).subject(subject);
            anyhow::Ok(match html { Some(h) => m.multipart(lettre::message::MultiPart::alternative_plain_html(text, h))?, None => m.body(text)? }.formatted())
        })();
        if let Ok(raw) = msg { let _ = mail::deliver(&app, &from, &to, &raw).await; }
    });
}
pub fn esc(s: &str) -> String { s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;") }
/// An email with a heading, one button and the colours of the brand. `body` is HTML, `text` the same in words.
/// Nothing in it is loaded from anywhere.
#[allow(clippy::too_many_arguments)]
pub fn letter(app: &S, uid: i64, to: &str, subject: &str, body: &str, button: Option<(&str, &str)>, small: &str, text: &str) {
    let b = super::brand::of_user(app, uid);
    let name = Some(b.s("name")).filter(|n| !n.is_empty()).unwrap_or(super::brand::NAME.into());
    let color = Some(b.s("color")).filter(|c| c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|x| x.is_ascii_hexdigit())).unwrap_or("#6a3bd1".into());
    let button = button.map(|(l, to)| format!("<p style=\"margin:28px 0 8px\"><a href=\"{}\" style=\"background:{color};color:#ffffff;text-decoration:none;font-weight:bold;padding:13px 26px;border-radius:10px;display:inline-block\">{}</a></p>", esc(to), esc(l))).unwrap_or_default();
    let html = format!("<!doctype html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"></head><body style=\"margin:0;background:#f4f2fa;font-family:'LINE Seed Sans TH','Helvetica Neue',Arial,sans-serif;color:#221b36;font-size:15px;line-height:1.6\"><table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\"><tr><td align=\"center\" style=\"padding:32px 14px\"><table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\" style=\"max-width:560px;background:#ffffff;border-radius:18px;overflow:hidden\"><tr><td style=\"background:{color};color:#ffffff;padding:20px 32px;font-weight:bold;letter-spacing:.04em\">{}</td></tr><tr><td style=\"padding:30px 32px 34px\"><h1 style=\"font-size:21px;line-height:1.35;margin:0 0 14px\">{}</h1>{body}{button}<p style=\"color:#6d6683;font-size:13px;margin:22px 0 0\">{}</p></td></tr></table></td></tr></table></body></html>", esc(&name), esc(subject), esc(small));
    post(app, uid, to, subject, text, Some(html));
}
/// Does this account read Thai?
pub fn thai(app: &S, uid: i64) -> bool {
    app.db.row("SELECT prefs FROM users WHERE id=?", [uid]).ok().flatten().and_then(|u| serde_json::from_str::<serde_json::Value>(&u.s("prefs")).ok()).is_some_and(|p| p.s("lang") == "th")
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
    if let Ok(Some(u)) = app.db.row("SELECT email FROM users WHERE id=?", [uid]) { send(app, uid, &u.s("email"), subject, text) }
}
pub fn admins_at(app: &S, subject: &str, text: &str, link: &str) {
    for u in app.db.rows("SELECT id,email FROM users WHERE role='admin' AND status='active'", []).unwrap_or_default() {
        note(app, u.i("id"), kind_of(subject), subject, text, link);
        send(app, u.i("id"), &u.s("email"), subject, text);
    }
}
