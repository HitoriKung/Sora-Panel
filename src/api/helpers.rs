//! People who help with websites: an owner invites them by link, ticks what they may do, and takes it
//! back at any time. They sign in with an account of their own, so no password is ever shared.
//! What an invited person may reach is decided in auth.rs (`Help`).
use super::{door, session};
use crate::{auth::{self, Ctx, Https, RIGHTS}, db::J, error::*, secret, services::{guard, notify, options}, state::S};
use axum::{extract::{ConnectInfo, Path, State}, http::{header, HeaderMap, StatusCode, Uri}, response::{IntoResponse, Response}, Extension, Json};
use rusqlite::params;
use serde_json::{json, Value};
use std::net::SocketAddr;

type Tls = Option<Extension<Https>>;
const LINK_LIFE: i64 = 7 * 86400;
const MOST: i64 = 30;

fn now() -> i64 { chrono::Utc::now().timestamp() }
fn ids(b: &Value, k: &str) -> Vec<i64> { let mut v: Vec<i64> = b[k].as_array().into_iter().flatten().filter_map(|x| x.as_i64()).collect(); v.sort(); v.dedup(); v }
/// Only the account itself decides who helps it: no API token, no AI, nobody who signed in as it.
fn mine(app: &S, ctx: &Ctx, id: i64) -> Result<Value, E> {
    ctx.in_person()?;
    app.db.row("SELECT * FROM helpers WHERE id=? AND owner_id=?", [id, ctx.id])?.ok_or_else(|| not_found("Not found"))
}
fn sites(app: &S, id: i64) -> Result<Vec<Value>, E> {
    Ok(app.db.rows("SELECT d.id,d.name,d.ssl_type FROM helper_sites s JOIN domains d ON d.id=s.domain_id WHERE s.helper_id=? AND d.kind<>'alias' ORDER BY d.name", [id])?)
}

pub async fn list(State(app): State<S>, ctx: Ctx) -> R {
    let mut v = app.db.rows("SELECT h.id,h.email,h.rights,h.user_id,h.expires,h.created_at,h.seen_at,u.username,u.name FROM helpers h LEFT JOIN users u ON u.id=h.user_id WHERE h.owner_id=? ORDER BY h.user_id IS NULL,h.id DESC", [ctx.id])?;
    for h in &mut v {
        let id = h.i("id");
        h["rights"] = json!(h.s("rights").split(',').filter(|r| !r.is_empty()).collect::<Vec<_>>());
        h["sites"] = json!(sites(&app, id)?);
        h["dbs"] = json!(app.db.rows("SELECT d.id,d.name FROM helper_dbs x JOIN databases d ON d.id=x.database_id WHERE x.helper_id=? ORDER BY d.name", [id])?);
        h["state"] = json!(if h.has("user_id") { "active" } else if h.i("expires") > now() { "waiting" } else { "expired" });
    }
    // What they did, as the activity log has it. "anna as bob" is how it names somebody who helps.
    let done = app.db.rows("SELECT a.at,a.actor,a.action,a.detail FROM audit a WHERE a.actor IN (SELECT u.username||' as '||?1 FROM helpers h JOIN users u ON u.id=h.user_id WHERE h.owner_id=?2) ORDER BY a.id DESC LIMIT 60", params![ctx.username, ctx.id])?;
    Ok(Json(json!({
        "helpers": v, "done": done,
        "sites": app.db.rows("SELECT id,name FROM domains WHERE user_id=? AND kind<>'alias' ORDER BY name", [ctx.id])?,
        "dbs": app.db.rows("SELECT id,name FROM databases WHERE user_id=? ORDER BY name", [ctx.id])?,
    })))
}

/// Does this address belong to the domain or to a name below it?
fn at(mail: &str, domain: &str) -> bool { mail.rsplit_once('@').is_some_and(|(_, d)| { let d = d.to_lowercase(); d == domain || d.ends_with(&format!(".{domain}")) }) }
/// May the account use this address, with the people who help it now?
pub fn safe_address(app: &S, uid: i64, mail: &str) -> Result<(), E> {
    for r in app.db.rows("SELECT d.name FROM helpers h JOIN helper_sites s ON s.helper_id=h.id JOIN domains d ON d.id=s.domain_id WHERE h.owner_id=? AND (h.rights LIKE '%email%' OR h.rights LIKE '%dns%')", [uid])? {
        if at(mail, &r.s("name")) { return Err(bad("One of your helpers looks after the email or DNS of this domain and could reset your password there. Choose another address.")) }
    }
    Ok(())
}

/// Keep what was ticked. Only things of this account can be given away.
fn give(app: &S, ctx: &Ctx, id: i64, b: &Value) -> Result<(), E> {
    let rights: Vec<&str> = RIGHTS.iter().copied().filter(|r| b["rights"].as_array().is_some_and(|a| a.iter().any(|x| x == r))).collect();
    let (s, d) = (ids(b, "sites"), if rights.contains(&"databases") { ids(b, "dbs") } else { vec![] });
    if s.is_empty() { return Err(bad("Choose at least one website")) }
    if rights.is_empty() { return Err(bad("Choose what this person may do")) }
    if rights.contains(&"databases") && d.is_empty() { return Err(bad("Choose at least one database, or leave databases out")) }
    for x in &s { if app.db.int("SELECT COUNT(*) FROM domains WHERE id=? AND user_id=? AND kind<>'alias'", [*x, ctx.id])? == 0 { return Err(not_found("Website not found")) } }
    for x in &d { if app.db.int("SELECT COUNT(*) FROM databases WHERE id=? AND user_id=?", [*x, ctx.id])? == 0 { return Err(not_found("Database not found")) } }
    // A forgotten password goes to the address of the account. Whoever looks after the mail there could take it.
    if rights.iter().any(|r| matches!(*r, "email" | "dns")) {
        let mail = ctx.user(app, ctx.id)?.s("email");
        for x in &s { if at(&mail, &app.db.row("SELECT name FROM domains WHERE id=?", [*x])?.unwrap_or_default().s("name")) { return Err(bad("Your own email address belongs to this website. Somebody with rights to its email or DNS could reset your password. Use another address on your profile page first, or leave Email and DNS out.")) } }
    }
    app.db.exec("UPDATE helpers SET rights=? WHERE id=?", params![rights.join(","), id])?;
    app.db.exec("DELETE FROM helper_sites WHERE helper_id=?", [id])?;
    app.db.exec("DELETE FROM helper_dbs WHERE helper_id=?", [id])?;
    for x in s { app.db.exec("INSERT INTO helper_sites VALUES(?,?)", [id, x])?; }
    for x in d { app.db.exec("INSERT INTO helper_dbs VALUES(?,?)", [id, x])?; }
    // Whoever is working there right now comes back in with the new rights.
    app.db.exec("DELETE FROM sessions WHERE help_id=?", [id])?;
    Ok(())
}
/// A new link for this invitation, sent by email when the panel can.
fn link(app: &S, ctx: &Ctx, id: i64, email: &str, base: Option<String>) -> Result<Value, E> {
    let base = base.ok_or_else(|| bad("The address of this panel is not set yet. Ask your hosting provider."))?;
    let t = secret::random(48);
    app.db.exec("UPDATE helpers SET token=?,expires=? WHERE id=?", params![secret::sha256(&t), now() + LINK_LIFE, id])?;
    let link = format!("{base}/#/invite/{t}");
    let names = sites(app, id)?.iter().map(|s| s.s("name")).collect::<Vec<_>>().join(", ");
    let mailed = notify::ready(app) && crate::services::mail::valid_address(email);
    if mailed {
        // The language of the owner is the best guess for somebody who has no account yet.
        let (s, body, button, small, text) = if notify::thai(app, ctx.id) {
            (format!("{} เชิญคุณช่วยดูแล {names}", ctx.username), format!("<p style=\"margin:0\"><b>{}</b> เชิญคุณช่วยดูแลเว็บไซต์ <b>{}</b> คุณจะเข้าสู่ระบบด้วยบัญชีของคุณเอง ไม่ต้องใช้รหัสผ่านร่วมกับใคร</p>", notify::esc(&ctx.username), notify::esc(&names)), "ดูคำเชิญ", "ลิงก์ใช้ได้ 7 วัน ถ้าคุณไม่รู้จักผู้เชิญ ไม่ต้องสนใจอีเมลนี้",
                format!("{} เชิญคุณช่วยดูแลเว็บไซต์ {names}\n\nเปิดลิงก์นี้ภายใน 7 วัน:\n{link}\n\nถ้าคุณไม่รู้จักผู้เชิญ ไม่ต้องสนใจอีเมลนี้\n", ctx.username))
        } else {
            (format!("{} asks you to help with {names}", ctx.username), format!("<p style=\"margin:0\"><b>{}</b> invites you to help with <b>{}</b>. You sign in with an account of your own, so nobody has to share a password.</p>", notify::esc(&ctx.username), notify::esc(&names)), "See the invitation", "The link works for 7 days. If you do not know who this is, leave this email alone.",
                format!("{} invites you to help with {names}.\n\nOpen this link within 7 days:\n{link}\n\nIf you do not know who this is, leave this email alone.\n", ctx.username))
        };
        notify::letter(app, ctx.id, email, &s, &body, Some((button, &link)), small, &text);
    }
    Ok(json!({"id": id, "link": link, "mailed": mailed}))
}
pub async fn invite(State(app): State<S>, ctx: Ctx, https: Tls, uri: Uri, h: HeaderMap, Json(b): Json<Value>) -> R {
    ctx.in_person()?;
    if !options::on(&app, "helpers_on") { return Err(forbidden("Inviting helpers is turned off on this server")) }
    let email = b.s("email").to_lowercase();
    if !crate::services::mail::valid_address(&email) { return Err(bad("Enter a full email address")) }
    if app.db.int("SELECT COUNT(*) FROM helpers WHERE owner_id=?", [ctx.id])? >= MOST { return Err(bad("An account can have 30 helpers")) }
    if app.db.int("SELECT COUNT(*) FROM helpers h LEFT JOIN users u ON u.id=h.user_id WHERE h.owner_id=?1 AND (h.email=?2 OR lower(u.email)=?2)", params![ctx.id, email])? > 0 { return Err(bad("This person is already on the list")) }
    // Invitations carry email to strangers, so there are not endless many of them.
    let key = format!("invite:{}", ctx.id);
    if app.failures_of(&key) >= 20 { return Err(E::Http(StatusCode::TOO_MANY_REQUESTS, "Too many invitations. Try again in 15 minutes.".into())) }
    app.failed(&key);
    let id = app.db.insert("INSERT INTO helpers(owner_id,email,created_at) VALUES(?,?,?)", params![ctx.id, email, now()])?;
    let r = give(&app, &ctx, id, &b).and_then(|_| link(&app, &ctx, id, &email, door::address(&app, &h, &uri, https.is_some())));
    if r.is_err() { app.db.exec("DELETE FROM helpers WHERE id=?", [id])?; }
    let r = r?;
    ctx.log(&app, "helper.invite", &email);
    Ok(Json(r))
}
pub async fn renew(State(app): State<S>, ctx: Ctx, https: Tls, uri: Uri, h: HeaderMap, Path(id): Path<i64>) -> R {
    let x = mine(&app, &ctx, id)?;
    if x.has("user_id") { return Err(bad("This person has already accepted")) }
    let key = format!("invite:{}", ctx.id);
    if app.failures_of(&key) >= 20 { return Err(E::Http(StatusCode::TOO_MANY_REQUESTS, "Too many invitations. Try again in 15 minutes.".into())) }
    app.failed(&key);
    Ok(Json(link(&app, &ctx, id, &x.s("email"), door::address(&app, &h, &uri, https.is_some()))?))
}
pub async fn change(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let x = mine(&app, &ctx, id)?;
    give(&app, &ctx, id, &b)?;
    ctx.log(&app, "helper.change", x.s("email"));
    ok()
}
pub async fn remove(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let x = mine(&app, &ctx, id)?;
    app.db.exec("DELETE FROM sessions WHERE help_id=?", [id])?;
    app.db.exec("DELETE FROM helpers WHERE id=?", [id])?;
    ctx.log(&app, "helper.remove", x.s("email"));
    ok()
}

// ---- For the person who helps ----
pub async fn shared(State(app): State<S>, ctx: Ctx) -> R {
    let mut v = app.db.rows("SELECT h.id,h.rights,h.owner_id,u.username AS owner,u.name AS owner_name FROM helpers h JOIN users u ON u.id=h.owner_id WHERE h.user_id=? ORDER BY u.username", [ctx.id])?;
    for h in &mut v {
        h["rights"] = json!(h.s("rights").split(',').filter(|r| !r.is_empty()).collect::<Vec<_>>());
        h["sites"] = json!(sites(&app, h.i("id"))?);
        h["open"] = json!(app.account_active(h.i("owner_id")));
    }
    Ok(Json(json!(v)))
}
/// Go to work on one website. The session is exchanged for one that can do nothing else.
pub async fn open(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> Result<Response, E> {
    ctx.in_person()?;
    let h = app.db.row("SELECT h.*,u.username AS owner FROM helpers h JOIN users u ON u.id=h.owner_id JOIN helper_sites s ON s.helper_id=h.id WHERE h.id=? AND h.user_id=? AND s.domain_id=?", [id, ctx.id, b.i("site")])?.ok_or_else(|| not_found("This website is no longer shared with you"))?;
    if !app.account_active(h.i("owner_id")) { return Err(forbidden("The account of this website is suspended")) }
    let t = session::open_session(&app, h.i("owner_id"), Some(ctx.id), Some((id, b.i("site"))), &ctx.ip, "")?;
    app.db.exec("DELETE FROM sessions WHERE token=?", [&ctx.session])?;
    app.db.exec("UPDATE helpers SET seen_at=? WHERE id=?", [now(), id])?;
    ctx.log(&app, "helper.open", h.s("owner"));
    Ok((session::set_cookie(&app, ctx.https, &t, 30 * 86400), Json(json!({"ok": true}))).into_response())
}
pub async fn leave(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    ctx.in_person()?;
    let h = app.db.row("SELECT * FROM helpers WHERE id=? AND user_id=?", [id, ctx.id])?.ok_or_else(|| not_found("Not found"))?;
    app.db.exec("DELETE FROM sessions WHERE help_id=?", [id])?;
    app.db.exec("DELETE FROM helpers WHERE id=?", [id])?;
    ctx.log(&app, "helper.leave", "");
    notify::note(&app, h.i("owner_id"), "info", &format!("{} no longer helps with your websites", ctx.username), "", "helpers");
    ok()
}

// ---- The invitation ----
fn open_invite(app: &S, net: &str, b: &Value) -> Result<Value, E> {
    let key = format!("invited:{net}");
    if app.throttled(&key) { return Err(E::Http(StatusCode::TOO_MANY_REQUESTS, "Too many attempts. Try again in 15 minutes.".into())) }
    let t = b.s("token");
    app.db.row("SELECT h.*,u.username AS owner,u.name AS owner_name FROM helpers h JOIN users u ON u.id=h.owner_id WHERE h.token=? AND h.user_id IS NULL AND h.expires>?", params![secret::sha256(&t), now()])?
        .filter(|h| t.len() == 48 && app.account_active(h.i("owner_id"))).ok_or_else(|| { app.failed(&key); not_found("This invitation has expired or was already used. Ask for a new one.") })
}
fn net(peer: SocketAddr, h: &HeaderMap) -> Result<(String, String), E> {
    if !h.contains_key("x-sora") { return Err(forbidden("Missing X-Sora header")) }
    let ip = peer.ip().to_canonical().to_string();
    Ok((guard::net_of(&ip), ip))
}
pub async fn look(State(app): State<S>, ConnectInfo(peer): ConnectInfo<SocketAddr>, h: HeaderMap, Json(b): Json<Value>) -> R {
    let x = open_invite(&app, &net(peer, &h)?.0, &b)?;
    Ok(Json(json!({"owner": x["owner"], "owner_name": x["owner_name"], "email": x["email"], "rights": x.s("rights").split(',').collect::<Vec<_>>(), "sites": sites(&app, x.i("id"))?.iter().map(|s| s.s("name")).collect::<Vec<_>>()})))
}
fn take(app: &S, x: &Value, uid: i64, name: &str) -> Result<(), E> {
    if x.i("owner_id") == uid { return Err(bad("This invitation is from your own account. Send the link to the person who should help.")) }
    if app.db.int("SELECT COUNT(*) FROM helpers WHERE owner_id=? AND user_id=?", [x.i("owner_id"), uid])? > 0 { return Err(bad("You already help this account. Ask its owner to add the website to your list.")) }
    // The link works once.
    if app.db.exec("UPDATE helpers SET user_id=?,token='',expires=0 WHERE id=? AND user_id IS NULL", params![uid, x.i("id")])? == 0 { return Err(not_found("This invitation has expired or was already used. Ask for a new one.")) }
    let owner = x.i("owner_id");
    let (s, t) = if notify::thai(app, owner) { (format!("{name} รับคำเชิญของคุณแล้ว"), format!("บัญชี {name} ({}) ช่วยดูแลเว็บไซต์ที่คุณเลือกได้แล้ว", x.s("email"))) } else { (format!("{name} accepted your invitation"), format!("The account {name} ({}) can now help with the websites you chose.", x.s("email"))) };
    notify::note(app, owner, "good", &s, &t, "helpers");
    Ok(())
}
/// With the account somebody already has.
pub async fn accept(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    ctx.in_person()?;
    let x = open_invite(&app, &guard::net_of(&ctx.ip), &b)?;
    take(&app, &x, ctx.id, &ctx.username)?;
    ctx.log(&app, "helper.accept", x.s("owner"));
    ok()
}
/// With a new account that has no hosting of its own.
pub async fn join(State(app): State<S>, ConnectInfo(peer): ConnectInfo<SocketAddr>, https: Tls, h: HeaderMap, Json(b): Json<Value>) -> Result<Response, E> {
    let (net, ip) = net(peer, &h)?;
    let x = open_invite(&app, &net, &b)?;
    let name = b.s("username").to_lowercase();
    auth::valid_username(&name)?;
    let pass = b["password"].as_str().unwrap_or("");
    auth::valid_password(pass)?;
    auth::valid_person(&b.s("name"), &x.s("email"))?;
    if app.db.int("SELECT COUNT(*) FROM users WHERE username=?", [&name])? > 0 || app.cfg.home(&name).exists() { return Err(bad("This username is already taken")) }
    let prefs = session::clean_prefs(&b["prefs"]).to_string();
    let uid = app.db.insert("INSERT INTO users(username,name,email,password,role,helper,prefs) VALUES(?,?,?,?,'user',1,?)", params![name, b.s("name"), x.s("email"), secret::hash_password(pass), prefs])?;
    if let Err(e) = take(&app, &x, uid, &name) { app.db.exec("DELETE FROM users WHERE id=?", [uid])?; return Err(e) }
    app.audit(&name, "helper.join", &x.s("owner"), &ip);
    let agent: String = h.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("").chars().take(200).collect();
    let u = app.db.row("SELECT * FROM users WHERE id=?", [uid])?.unwrap_or_default();
    session::welcome(&app, &u, &ip, &agent, https.is_some(), "")
}
