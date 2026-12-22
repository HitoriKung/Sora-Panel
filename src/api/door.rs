//! Ways into an account besides the password: a passkey, and a new password for somebody who forgot it,
//! by email or with the code of two-step sign in.
use super::session;
use crate::{auth::{self, Ctx, Https}, db::J, error::*, secret, services::{brand, guard, notify, options, passkey, web}, state::S};
use axum::{extract::{ConnectInfo, Path, State}, http::{header, HeaderMap, StatusCode, Uri}, response::Response, Extension, Json};
use rusqlite::params;
use serde_json::{json, Value};
use std::net::SocketAddr;

type Tls = Option<Extension<Https>>;
const LINK_LIFE: i64 = 1800;
/// Wrong codes for a forgotten password that an account takes in a day. Six digits are few, so it is strict.
const CODES: i64 = 5;
/// And in a month, so that patience does not help either.
const CODES_MONTH: i64 = 15;

fn now() -> i64 { chrono::Utc::now().timestamp() }
fn slow() -> E { E::Http(StatusCode::TOO_MANY_REQUESTS, "Too many attempts. Try again in 15 minutes.".into()) }
/// Who is asking, for requests before anyone has signed in.
struct Visitor { ip: String, net: String, agent: String, https: bool }
fn visitor(peer: SocketAddr, h: &HeaderMap, https: bool) -> Result<Visitor, E> {
    if !h.contains_key("x-sora") { return Err(forbidden("Missing X-Sora header")) }
    let ip = peer.ip().to_canonical().to_string();
    let net = guard::net_of(&ip).to_string();
    Ok(Visitor { ip, net, agent: h.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("").chars().take(200).collect(), https })
}

// ---- The address of the panel ----
/// For links in emails. Whatever a request claims as its host is used only when it is an address of this panel,
/// so nobody can have a link sent that leads somewhere else.
pub fn address(app: &S, h: &HeaderMap, uri: &Uri, https: bool) -> Option<String> {
    let asked = super::ai::base(h, uri, https);
    let (scheme, host) = asked.split_once("://")?;
    let name = web::host_only(host);
    let port = host.rsplit_once(':').filter(|(_, p)| p.bytes().all(|b| b.is_ascii_digit())).and_then(|(_, p)| p.parse::<u16>().ok());
    let c = &app.cfg;
    let (set, ip) = (app.db.setting("hostname").to_lowercase(), app.db.setting("server_ip"));
    let mine = (!set.is_empty() && name == set) || (!ip.is_empty() && name == ip) || app.brands.read().unwrap().contains_key(&name) || (c.bind == "127.0.0.1" && matches!(name.as_str(), "localhost" | "127.0.0.1"));
    if mine && port.is_none_or(|p| [c.panel_port, c.http_port, c.https_port].contains(&p)) { return Some(format!("{scheme}://{host}")) }
    if let Some(b) = brand::row(app, brand::root(app)).map(|b| b.s("domain")).filter(|d| !d.is_empty()) { return Some(format!("https://{b}")) }
    let name = if !set.is_empty() { set } else { ip };
    (!name.is_empty()).then(|| format!("http{}://{}:{}", if c.panel_tls { "s" } else { "" }, if name.contains(':') { format!("[{name}]") } else { name }, c.panel_port))
}

// ---- Forgotten password ----
/// Send a link. The answer is the same whether the account exists or not.
pub async fn forgot(State(app): State<S>, ConnectInfo(peer): ConnectInfo<SocketAddr>, https: Tls, uri: Uri, h: HeaderMap, Json(b): Json<Value>) -> R {
    let v = visitor(peer, &h, https.is_some())?;
    if !notify::ready(&app) || !options::on(&app, "reset_mail") { return Err(bad("This panel does not send email. Use the code of two-step sign in, or ask your hosting provider.")) }
    let key = format!("forgot:{}", v.net);
    if app.throttled(&key) { return Err(slow()) }
    app.failed(&key);
    let who = b.s("who").to_lowercase();
    if who.is_empty() || who.len() > 250 { return Err(bad("Enter your username or email address")) }
    let Some(base) = address(&app, &h, &uri, v.https) else { return Err(bad("The address of this panel is not set yet. Ask your hosting provider.")) };
    // Looked up afterwards, so the time of the answer says nothing either.
    tokio::spawn(async move {
        let list = app.db.rows("SELECT id,username,email FROM users WHERE email<>'' AND (username=?1 OR lower(email)=?1) ORDER BY id LIMIT 5", [&who]).unwrap_or_default();
        let _ = app.db.exec("DELETE FROM resets WHERE expires<?", [now()]);
        for u in list {
            let uid = u.i("id");
            if !app.account_active(uid) || !super::safety::load(&app, uid).b("reset_mail") || app.db.int("SELECT COUNT(*) FROM resets WHERE user_id=?", [uid]).unwrap_or(9) >= 3 { continue }
            let t = secret::random(48);
            if app.db.exec("INSERT INTO resets VALUES(?,?,?)", params![secret::sha256(&t), uid, now() + LINK_LIFE]).is_err() { continue }
            app.audit(&u.s("username"), "password.forgot", "", &v.ip);
            let link = format!("{base}/#/reset/{t}");
            let name = u.s("username");
            if notify::thai(&app, uid) {
                notify::letter(&app, uid, &u.s("email"), "ตั้งรหัสผ่านใหม่", &format!("<p style=\"margin:0\">มีการขอตั้งรหัสผ่านใหม่ของบัญชี <b>{}</b> กดปุ่มด้านล่างเพื่อเลือกรหัสผ่านใหม่ ลิงก์ใช้ได้ครั้งเดียวภายใน 30 นาที</p>", notify::esc(&name)), Some(("ตั้งรหัสผ่านใหม่", &link)),
                    &format!("ขอมาจากที่อยู่ IP {} ถ้าคุณไม่ได้เป็นคนขอ ไม่ต้องทำอะไร รหัสผ่านเดิมยังใช้ได้ตามปกติ", v.ip), &format!("มีการขอตั้งรหัสผ่านใหม่ของบัญชี {name}\n\nเปิดลิงก์นี้ภายใน 30 นาที ใช้ได้ครั้งเดียว:\n{link}\n\nขอมาจากที่อยู่ IP {} ถ้าคุณไม่ได้เป็นคนขอ ไม่ต้องทำอะไร รหัสผ่านเดิมยังใช้ได้ตามปกติ\n", v.ip));
            } else {
                notify::letter(&app, uid, &u.s("email"), "Choose a new password", &format!("<p style=\"margin:0\">Somebody asked for a new password for the account <b>{}</b>. Press the button to choose one. The link works once, within 30 minutes.</p>", notify::esc(&name)), Some(("Choose a new password", &link)),
                    &format!("Asked from the IP address {}. If it was not you, there is nothing to do: your password stays as it is.", v.ip), &format!("Somebody asked for a new password for the account {name}.\n\nOpen this link within 30 minutes. It works once:\n{link}\n\nAsked from the IP address {}. If it was not you, there is nothing to do: your password stays as it is.\n", v.ip));
            }
        }
    });
    ok()
}
/// The account behind a link, if it still works.
fn behind(app: &S, v: &Visitor, b: &Value) -> Result<Value, E> {
    let key = format!("reset:{}", v.net);
    if app.throttled(&key) { return Err(slow()) }
    app.db.row("SELECT u.* FROM resets r JOIN users u ON u.id=r.user_id WHERE r.token=? AND r.expires>?", params![secret::sha256(b.s("token")), now()])?
        .filter(|u| app.account_active(u.i("id"))).ok_or_else(|| { app.failed(&key); bad("This link has expired or was already used. Ask for a new one.") })
}
pub async fn reset_look(State(app): State<S>, ConnectInfo(peer): ConnectInfo<SocketAddr>, https: Tls, h: HeaderMap, Json(b): Json<Value>) -> R {
    let u = behind(&app, &visitor(peer, &h, https.is_some())?, &b)?;
    Ok(Json(json!({"username": u["username"]})))
}
pub async fn reset(State(app): State<S>, ConnectInfo(peer): ConnectInfo<SocketAddr>, https: Tls, h: HeaderMap, Json(b): Json<Value>) -> R {
    let v = visitor(peer, &h, https.is_some())?;
    let u = behind(&app, &v, &b)?;
    let new = b["password"].as_str().unwrap_or("");
    auth::valid_password(new)?;
    // Taken first, so two requests with one link cannot both win.
    if app.db.exec("DELETE FROM resets WHERE token=?", [secret::sha256(b.s("token"))])? == 0 { return Err(bad("This link has expired or was already used. Ask for a new one.")) }
    change(&app, &u, new, &v, "by email")?;
    // Two-step sign in is still asked for: an open mailbox alone does not open the account.
    Ok(Json(json!({"ok": true, "username": u["username"]})))
}
/// With the code of two-step sign in, for somebody who no longer has the mailbox.
pub async fn reset_code(State(app): State<S>, ConnectInfo(peer): ConnectInfo<SocketAddr>, https: Tls, h: HeaderMap, Json(b): Json<Value>) -> Result<Response, E> {
    let v = visitor(peer, &h, https.is_some())?;
    if !options::on(&app, "reset_code") { return Err(bad("This way is turned off on this server. Use your email address, or ask your hosting provider.")) }
    let key = format!("reset:{}", v.net);
    if app.throttled(&key) { return Err(slow()) }
    let new = b["password"].as_str().unwrap_or("");
    auth::valid_password(new)?;
    let name = b.s("username").to_lowercase();
    let u = app.db.row("SELECT * FROM users WHERE username=?", [&name])?;
    // One answer for every reason: no such account, no two-step sign in, a wrong code, or too many of them today.
    let wrong = || { app.failed(&key); guard::wrong(&app, &v.ip); Err(E::Http(StatusCode::UNAUTHORIZED, "The username and the code do not fit together. After 5 wrong codes this way stays closed for a day.".into())) };
    let Some(u) = u.filter(|u| u.b("totp_enabled") && super::safety::of(u).b("reset_code") && app.account_active(u.i("id"))) else { return wrong() };
    let uid = u.i("id");
    let tried = |days: i64| app.db.int("SELECT COUNT(*) FROM logins WHERE user_id=? AND why='reset' AND ok=0 AND at>?", params![uid, now() - days * 86400]);
    if tried(1)? >= CODES || tried(30)? >= CODES_MONTH { return wrong() }
    let step = secret::totp_check(&app.vault.unseal(&u.s("totp_secret")), &b.s("code"), u.i("totp_last"));
    // The code counts once, also when two requests bring it at the same moment.
    let taken = match step { Some(s) => app.db.exec("UPDATE users SET totp_last=?1 WHERE id=?2 AND totp_last<?1", params![s, uid])? == 1, None => false };
    if !taken {
        session::attempt(&app, uid, &v.ip, &v.agent, false, "reset");
        app.audit(&name, "login.failed", "reset code", &v.ip);
        if tried(1)? == CODES {
            let (s, t) = if notify::thai(&app, uid) { ("มีคนพยายามตั้งรหัสผ่านใหม่ของคุณ", "มีการใส่รหัส 2 ขั้นตอนผิด 5 ครั้งในหน้าลืมรหัสผ่าน ช่องทางนี้จึงปิดไว้หนึ่งวัน รหัสผ่านของคุณยังเหมือนเดิม") } else { ("Somebody tried to change your password", "The two-step code was wrong 5 times on the page for a forgotten password, so this way is closed for a day. Your password is as it was.") };
            notify::note(&app, uid, "warn", s, t, "profile/security");
            notify::send(&app, uid, &u.s("email"), s, t);
        }
        return wrong();
    }
    super::safety::gate(&app, &u, &v.ip, &v.agent, "reset")?;
    change(&app, &u, new, &v, "with a two-step code")?;
    session::welcome(&app, &u, &v.ip, &v.agent, v.https, "reset")
}
fn change(app: &S, u: &Value, new: &str, v: &Visitor, how: &str) -> Result<(), E> {
    let uid = u.i("id");
    app.db.exec("UPDATE users SET password=?,must_change=0,pass_at=unixepoch(),safety=json_set(safety,'$.only_keys',json('false')) WHERE id=?", params![secret::hash_password(new), uid])?;
    app.db.exec("DELETE FROM sessions WHERE user_id=?1 OR real_user_id=?1", [uid])?;
    app.db.exec("DELETE FROM resets WHERE user_id=?", [uid])?;
    if u["role"] == "admin" { let _ = std::fs::remove_file(app.cfg.data_dir.join("initial-admin-password.txt")); }
    for k in [format!("panel-name:{}", u.s("username").to_lowercase()), format!("panel:{}:{}", v.net, u.s("username").to_lowercase()), format!("confirm:{uid}")] { app.cleared(&k) }
    app.audit(&u.s("username"), "password.reset", how, &v.ip);
    let keys = app.db.int("SELECT COUNT(*) FROM passkeys WHERE user_id=?", [uid])?;
    let (subject, text) = if notify::thai(app, uid) {
        ("รหัสผ่านของคุณถูกเปลี่ยนแล้ว", format!("รหัสผ่านของบัญชี {} ถูกตั้งใหม่จากที่อยู่ IP {} และทุกอุปกรณ์ถูกออกจากระบบแล้ว{} ถ้าไม่ใช่คุณ ให้ติดต่อผู้ให้บริการโฮสติ้งทันที", u.s("username"), v.ip, if keys > 0 { " พาสคีย์ของคุณยังใช้ได้ ตรวจสอบรายการได้ที่หน้าโปรไฟล์" } else { "" }))
    } else {
        ("Your password was changed", format!("The password of {} was set anew from the IP address {}, and all devices were signed out.{} If this was not you, contact your hosting provider at once.", u.s("username"), v.ip, if keys > 0 { " Your passkeys still work. Check them on your profile page." } else { "" }))
    };
    notify::note(app, uid, "warn", subject, &text, "profile/security");
    notify::send(app, uid, &u.s("email"), subject, &text);
    Ok(())
}

// ---- Passkeys ----
/// The page that asks, and the name its keys belong to. Keys need a name; an IP address cannot have any.
fn place(h: &HeaderMap, uri: &Uri, https: bool) -> Result<(String, String), E> {
    let origin = super::ai::base(h, uri, https);
    let name = web::host_only(origin.split_once("://").map(|x| x.1).unwrap_or(""));
    if name.is_empty() || name.parse::<std::net::IpAddr>().is_ok() || name.contains(':') { return Err(bad("Passkeys need a panel address with a name, such as panel.example.com")) }
    if !https && name != "localhost" { return Err(bad("Passkeys need HTTPS")) }
    Ok((origin.strip_suffix(if https { ":443" } else { ":80" }).map(String::from).unwrap_or(origin), name))
}
fn allowed(app: &S) -> Result<(), E> { if options::on(app, "passkeys_on") { Ok(()) } else { Err(bad("Passkeys are turned off on this server")) } }
pub async fn key_ask(State(app): State<S>, ConnectInfo(peer): ConnectInfo<SocketAddr>, https: Tls, uri: Uri, h: HeaderMap) -> R {
    let v = visitor(peer, &h, https.is_some())?;
    allowed(&app)?;
    let (_, rp) = place(&h, &uri, v.https)?;
    Ok(Json(json!({"challenge": passkey::challenge("enter"), "rp": rp})))
}
pub async fn key_enter(State(app): State<S>, ConnectInfo(peer): ConnectInfo<SocketAddr>, https: Tls, uri: Uri, h: HeaderMap, Json(b): Json<Value>) -> Result<Response, E> {
    let v = visitor(peer, &h, https.is_some())?;
    allowed(&app)?;
    let (origin, rp) = place(&h, &uri, v.https)?;
    let key = format!("passkey:{}", v.net);
    if app.throttled(&key) { return Err(slow()) }
    let part = |k: &str| passkey::decode(&b.s(k)).filter(|x| x.len() <= 8192).unwrap_or_default();
    let no = |m: &str| { app.failed(&key); guard::wrong(&app, &v.ip); Err(E::Http(StatusCode::UNAUTHORIZED, m.into())) };
    let Some(k) = app.db.row("SELECT * FROM passkeys WHERE cred=? AND rp=?", params![b.s("id").trim_end_matches('='), rp])? else { return no("This passkey does not belong to an account here. It may have been removed.") };
    let Some(u) = app.db.row("SELECT * FROM users WHERE id=?", [k.i("user_id")])? else { return no("This passkey does not belong to an account here. It may have been removed.") };
    let uid = u.i("id");
    let Some(n) = passkey::proven(&k.s("key"), &part("client"), &part("auth"), &part("sig"), "enter", &origin, &rp) else {
        session::attempt(&app, uid, &v.ip, &v.agent, false, "passkey");
        return no("The passkey could not be checked. Please try again.");
    };
    // A counter that stands still or goes back means there is a copy of the key. Many devices always say 0.
    if (n > 0 || k.i("count") > 0) && n as i64 <= k.i("count") {
        session::attempt(&app, uid, &v.ip, &v.agent, false, "passkey");
        app.audit(&u.s("username"), "login.failed", "passkey counter", &v.ip);
        return no("The passkey could not be checked. Please try again.");
    }
    if !app.account_active(uid) { return Err(forbidden("This account is suspended")) }
    super::safety::gate(&app, &u, &v.ip, &v.agent, "passkey")?;
    app.db.exec("UPDATE passkeys SET count=?,used_at=? WHERE id=?", params![n, now(), k.i("id")])?;
    app.cleared(&key);
    session::welcome(&app, &u, &v.ip, &v.agent, v.https, "passkey")
}

pub async fn keys(State(app): State<S>, ctx: Ctx) -> R {
    Ok(Json(json!(app.db.rows("SELECT id,name,rp,created_at,used_at FROM passkeys WHERE user_id=? ORDER BY id", [ctx.id])?)))
}
/// What the browser needs to make a key. The password is asked for once more.
pub async fn key_begin(State(app): State<S>, ctx: Ctx, uri: Uri, h: HeaderMap, Json(b): Json<Value>) -> R {
    session::confirm(&app, &ctx, &b).await?;
    let (_, rp) = place(&h, &uri, ctx.https)?;
    let have = app.db.rows("SELECT cred FROM passkeys WHERE user_id=? AND rp=?", params![ctx.id, rp])?;
    if app.db.int("SELECT COUNT(*) FROM passkeys WHERE user_id=?", [ctx.id])? >= 20 { return Err(bad("An account can have 20 passkeys")) }
    Ok(Json(json!({"challenge": passkey::challenge(&format!("add:{}", ctx.session)), "rp": rp, "name": brand::name_for(&app, ctx.id), "user": {"id": passkey::encode(&ctx.id.to_be_bytes()), "name": ctx.username}, "have": have.iter().map(|k| k.s("cred")).collect::<Vec<_>>()})))
}
pub async fn key_add(State(app): State<S>, ctx: Ctx, uri: Uri, h: HeaderMap, Json(b): Json<Value>) -> R {
    ctx.in_person()?;
    let (origin, rp) = place(&h, &uri, ctx.https)?;
    let name: String = b.s("name").chars().filter(|c| !c.is_control()).take(60).collect();
    let part = |k: &str| passkey::decode(&b.s(k)).filter(|x| x.len() <= 65536).unwrap_or_default();
    let (id, key, n) = passkey::made(&part("client"), &part("attestation"), &format!("add:{}", ctx.session), &origin, &rp).ok_or_else(|| bad("The passkey could not be checked. Please try again."))?;
    if app.db.int("SELECT COUNT(*) FROM passkeys WHERE cred=?", [&id])? > 0 { return Err(bad("This passkey is already here")) }
    app.db.exec("INSERT INTO passkeys(user_id,cred,key,rp,count,name,created_at) VALUES(?,?,?,?,?,?,?)", params![ctx.id, id, key, rp, n, if name.is_empty() { "Passkey".into() } else { name }, now()])?;
    ctx.log(&app, "passkey.add", "");
    let (s, t) = if notify::thai(&app, ctx.id) { ("เพิ่มพาสคีย์แล้ว", format!("มีการเพิ่มพาสคีย์ใหม่ให้บัญชี {} จากที่อยู่ IP {} ถ้าไม่ใช่คุณ ให้ลบออกที่หน้าโปรไฟล์และเปลี่ยนรหัสผ่านทันที", ctx.username, ctx.ip)) }
        else { ("A passkey was added", format!("A new passkey was added to the account {} from the IP address {}. If this was not you, remove it on your profile page and change your password at once.", ctx.username, ctx.ip)) };
    notify::note(&app, ctx.id, "info", s, &t, "profile/security");
    if let Some(u) = app.db.row("SELECT email FROM users WHERE id=?", [ctx.id])? { notify::send(&app, ctx.id, &u.s("email"), s, &t) }
    ok()
}
pub async fn key_rename(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    ctx.in_person()?;
    let name: String = b.s("name").chars().filter(|c| !c.is_control()).take(60).collect();
    if name.is_empty() { return Err(bad("Give the passkey a name")) }
    if app.db.exec("UPDATE passkeys SET name=? WHERE id=? AND user_id=?", params![name, id, ctx.id])? == 0 { return Err(not_found("Not found")) }
    ok()
}
pub async fn key_remove(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    ctx.in_person()?;
    if app.db.exec("DELETE FROM passkeys WHERE id=? AND user_id=?", params![id, ctx.id])? == 0 { return Err(not_found("Not found")) }
    ctx.log(&app, "passkey.remove", "");
    ok()
}
