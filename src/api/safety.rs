//! What people decide themselves about the safety of their account: where it opens, how, for how
//! long, what they are told, and what needs the password once more.
use super::session;
use crate::{auth::Ctx, db::J, error::*, secret, services::{notify, options}, state::{in_net, parse_cidr, S}};
use axum::{extract::State, http::{HeaderMap, Method}, Json};
use rusqlite::params;
use serde_json::{json, Value};

/// Minutes without anything done until the panel signs out. 0 is the limit of the server.
const IDLE: &[i64] = &[0, 15, 30, 60, 240, 480, 1440, 10080];
/// How long one answer with the password counts.
const SURE: i64 = 600;
const CODES: usize = 10;
/// Switches with the value they have until somebody decides.
const SWITCHES: &[(&str, bool)] = &[("one", false), ("only_keys", false), ("ask", false), ("reset_mail", true), ("reset_code", true),
    ("tell_device", true), ("tell_failed", true), ("tell_token", true), ("tell_staff", false), ("by_mail", true)];

fn now() -> i64 { chrono::Utc::now().timestamp() }
/// The choices of an account with the defaults filled in. `u` is a row with the column "safety".
pub fn of(u: &Value) -> Value {
    let kept: Value = serde_json::from_str(&u.s("safety")).unwrap_or_default();
    let mut out = json!({"idle": kept.i("idle"), "nets": kept["nets"].as_array().cloned().unwrap_or_default()});
    for (k, d) in SWITCHES { out[*k] = kept[*k].as_bool().unwrap_or(*d).into(); }
    out
}
pub fn load(app: &S, uid: i64) -> Value { of(&app.db.row("SELECT safety FROM users WHERE id=?", [uid]).ok().flatten().unwrap_or_default()) }
/// Is this address inside the networks the owner chose? Without a choice every address is.
pub fn from_here(set: &Value, ip: &str) -> bool {
    let nets = set["nets"].as_array().map(Vec::as_slice).unwrap_or_default();
    nets.is_empty() || ip.parse::<std::net::IpAddr>().is_ok_and(|ip| nets.iter().filter_map(|n| parse_cidr(n.as_str()?)).any(|(n, l)| in_net(ip, n, l)))
}
/// Has this session rested longer than its owner wants?
pub fn rested(set: &Value, seen: i64) -> bool { set.i("idle") > 0 && now() - seen > set.i("idle") * 60 }

/// The last question before somebody gets in. `how` is empty for a password.
pub fn gate(app: &S, u: &Value, ip: &str, agent: &str, how: &str) -> Result<(), E> {
    let (uid, set) = (u.i("id"), of(u));
    let no = |why: &str, text: &str| { session::attempt(app, uid, ip, agent, false, why); Err(forbidden(text)) };
    if !from_here(&set, ip) { return no("network", "This account can only be opened from the networks its owner chose") }
    if how.is_empty() && set.b("only_keys") && options::on(app, "passkeys_on") && app.db.int("SELECT COUNT(*) FROM passkeys WHERE user_id=?", [uid])? > 0 {
        return no("onlykey", "This account opens only with a passkey");
    }
    Ok(())
}
/// Things that cannot be undone, or that open another way in.
fn heavy(m: &Method, path: &str) -> bool {
    let p: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    match *m {
        Method::DELETE => matches!(p.as_slice(), ["domains" | "databases" | "db-users" | "mailboxes" | "backups" | "apps" | "ftp" | "users", _] | ["cloud", "backups", _] | ["me", "passkeys", _]),
        Method::POST => matches!(p.as_slice(), ["me", "tokens"] | ["helpers"] | ["login-as", _]),
        _ => false,
    }
}
fn unsure() -> E { E::Http(axum::http::StatusCode::PRECONDITION_REQUIRED, "Confirm with your password first".into()) }
/// Asked for every request of a browser session whose owner wants the password before such things.
pub fn ask(app: &S, set: &Value, m: &Method, path: &str, session: &str) -> Result<(), E> {
    if set.b("ask") && heavy(m, path) { sure(app, session) } else { Ok(()) }
}
/// Was the password given in this session a moment ago?
fn sure(app: &S, session: &str) -> Result<(), E> {
    if app.db.int("SELECT COUNT(*) FROM sessions WHERE token=? AND sure_at>?", params![session, now() - SURE])? == 1 { Ok(()) } else { Err(unsure()) }
}
pub async fn confirm(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    session::confirm(&app, &ctx, &b).await?;
    app.db.exec("UPDATE sessions SET sure_at=? WHERE token=?", params![now(), ctx.session])?;
    ok()
}

pub async fn get(State(app): State<S>, ctx: Ctx) -> R {
    ctx.in_person()?;
    let u = ctx.user(&app, ctx.id)?;
    let n = |q: &str| app.db.int(q, [ctx.id]);
    Ok(Json(json!({
        "set": of(&u), "ip": ctx.ip, "codes": codes(&u).len(), "pass_at": u["pass_at"],
        "keys": n("SELECT COUNT(*) FROM passkeys WHERE user_id=?")?, "tokens": n("SELECT COUNT(*) FROM api_tokens WHERE user_id=?")?, "forever": n("SELECT COUNT(*) FROM api_tokens WHERE user_id=? AND expires_at IS NULL")?,
        "devices": n("SELECT COUNT(*) FROM sessions WHERE user_id=? AND real_user_id IS NULL")?, "helpers": n("SELECT COUNT(*) FROM helpers WHERE owner_id=?")?, "ai": n("SELECT COUNT(*) FROM ai_links WHERE user_id=?")?,
        "server": {"hours": options::SESSION_HOURS.get(), "reset_mail": options::on(&app, "reset_mail") && notify::ready(&app), "reset_code": options::on(&app, "reset_code"), "keys": options::on(&app, "passkeys_on")},
    })))
}
pub async fn put(State(app): State<S>, ctx: Ctx, h: HeaderMap, Json(b): Json<Value>) -> R {
    ctx.in_person()?;
    sure(&app, &ctx.session)?;
    let old = load(&app, ctx.id);
    let mut set = old.clone();
    if b.has("idle") {
        let n = b["idle"].as_i64().or_else(|| b.s("idle").parse().ok()).filter(|n| IDLE.contains(n)).ok_or_else(|| bad("Choose a time from the list"))?;
        set["idle"] = n.into();
    }
    if let Some(t) = b["nets"].as_str() {
        let mut nets: Vec<String> = vec![];
        for x in t.split([',', '\n', ' ', '\r', '\t']).filter(|x| !x.is_empty()) {
            let (ip, len) = parse_cidr(x).filter(|(_, l)| *l >= 8).ok_or_else(|| bad("Enter an address such as 203.0.113.7 or a range such as 203.0.113.0/24"))?;
            let n = format!("{ip}/{len}");
            if !nets.contains(&n) { nets.push(n) }
        }
        if nets.len() > 20 { return Err(bad("An account can have 20 networks")) }
        set["nets"] = json!(nets);
        if !from_here(&set, &ctx.ip) { return Err(bad(format!("Your own address {} is not in this list, so saving it would lock you out", ctx.ip))) }
    }
    for (k, _) in SWITCHES { if let Some(v) = b[*k].as_bool() { set[*k] = v.into(); } }
    if set.b("only_keys") && !old.b("only_keys") {
        if !options::on(&app, "passkeys_on") { return Err(bad("Passkeys are turned off on this server")) }
        let here = crate::services::web::host_only(h.get("host").and_then(|v| v.to_str().ok()).unwrap_or(""));
        if app.db.int("SELECT COUNT(*) FROM passkeys WHERE user_id=? AND rp=? AND used_at>0", params![ctx.id, here])? == 0 { return Err(bad("Sign in once with a passkey at this address first, so you know that it works")) }
    }
    let changed: Vec<&str> = set.as_object().into_iter().flatten().filter(|(k, v)| old[k.as_str()] != **v).map(|(k, _)| k.as_str()).collect();
    if changed.is_empty() { return ok() }
    app.db.exec("UPDATE users SET safety=? WHERE id=?", params![set.to_string(), ctx.id])?;
    ctx.log(&app, "safety.change", changed.join(", "));
    // The letter goes out with the choice from before, so nobody can silence it on the way.
    let name = &ctx.username;
    tell(&app, ctx.id, None, old.b("by_mail") || set.b("by_mail"), ["Your security settings were changed", "การตั้งค่าความปลอดภัยของคุณถูกเปลี่ยน"], [
        format!("The security settings of {name} were changed from the IP address {}. If this was not you, change your password at once.", ctx.ip),
        format!("การตั้งค่าความปลอดภัยของบัญชี {name} ถูกเปลี่ยนจากที่อยู่ IP {} ถ้าไม่ใช่คุณ ให้เปลี่ยนรหัสผ่านทันที", ctx.ip)]);
    ok()
}

/// A note about the safety of an account, and an email if its owner wants one. `which` is the switch that turns it off.
pub fn tell(app: &S, uid: i64, which: Option<&str>, mail: bool, title: [&str; 2], text: [String; 2]) {
    let Ok(Some(u)) = app.db.row("SELECT email,safety FROM users WHERE id=?", [uid]) else { return };
    let (set, l) = (of(&u), notify::thai(app, uid) as usize);
    if which.is_some_and(|k| !set.b(k)) { return }
    notify::note(app, uid, "warn", title[l], &text[l], "profile/devices");
    if mail && set.b("by_mail") && !u.s("email").is_empty() { notify::send(app, uid, &u.s("email"), title[l], &text[l]) }
}
/// After five failed attempts within an hour the owner hears of it, once a day.
pub fn failed(app: &S, uid: i64, ip: &str, why: &str) {
    let n = app.db.int("SELECT COUNT(*) FROM logins WHERE user_id=? AND ok=0 AND at>?", params![uid, now() - 3600]).unwrap_or(0);
    // Whoever is stopped here knew the password.
    let known = matches!(why, "network" | "onlykey" | "code");
    let title = if known { ["Somebody knows your password", "มีคนรู้รหัสผ่านของคุณ"] } else { ["Failed attempts to sign in", "มีคนพยายามเข้าสู่ระบบหลายครั้ง"] };
    if n < if why == "code" { 3 } else if known { 1 } else { 5 } { return }
    if app.db.int("SELECT COUNT(*) FROM notes WHERE user_id=? AND title IN (?,?) AND created_at>?", params![uid, title[0], title[1], now() - 86400]).unwrap_or(1) > 0 { return }
    tell(app, uid, Some("tell_failed"), true, title, if known { [
        format!("The right password was used from the IP address {ip}, and your settings stopped it. If this was not you, change your password."),
        format!("มีการใส่รหัสผ่านที่ถูกต้องจากที่อยู่ IP {ip} แต่การตั้งค่าของคุณหยุดไว้ ถ้าไม่ใช่คุณ ให้เปลี่ยนรหัสผ่าน")]
    } else { [
        format!("{n} attempts to sign in to your account failed within an hour, the last one from the IP address {ip}. Two-step sign in keeps your account closed even if somebody guesses the password."),
        format!("มีการเข้าสู่ระบบไม่สำเร็จ {n} ครั้งภายในหนึ่งชั่วโมง ครั้งล่าสุดจากที่อยู่ IP {ip} การเข้าสู่ระบบสองขั้นตอนช่วยกันได้ แม้มีคนเดารหัสผ่านถูก")] });
}

// ---- Recovery codes ----
fn codes(u: &Value) -> Vec<String> { serde_json::from_str(&u.s("codes")).unwrap_or_default() }
const LETTERS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
/// Ten new codes; the earlier ones stop working. Only their traces are kept.
pub fn new_codes(app: &S, uid: i64) -> Result<Vec<String>, E> {
    use rand::Rng;
    let list: Vec<String> = (0..CODES).map(|_| (0..10).map(|_| LETTERS[rand::rng().random_range(0..LETTERS.len())] as char).collect()).collect();
    app.db.exec("UPDATE users SET codes=? WHERE id=?", params![json!(list.iter().map(|c| secret::sha256(c)).collect::<Vec<_>>()).to_string(), uid])?;
    Ok(list.iter().map(|c| format!("{}-{}", &c[..5], &c[5..])).collect())
}
/// Use one up. Returns how many are left.
pub fn use_code(app: &S, u: &Value, code: &str) -> Result<Option<usize>, E> {
    let c: String = code.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_uppercase();
    let (old, trace) = (codes(u), secret::sha256(&c));
    if c.len() != 10 || !old.contains(&trace) { return Ok(None) }
    let left: Vec<&String> = old.iter().filter(|x| **x != trace).collect();
    // Two requests with the same code at the same moment: only one finds the list as it was read.
    let taken = app.db.exec("UPDATE users SET codes=?1 WHERE id=?2 AND codes=?3", params![json!(left).to_string(), u.i("id"), u.s("codes")])?;
    Ok((taken == 1).then_some(left.len()))
}
pub async fn make_codes(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    if !session::confirm(&app, &ctx, &b).await?.b("totp_enabled") { return Err(bad("Turn on two-step sign in first")) }
    let list = new_codes(&app, ctx.id)?;
    ctx.log(&app, "codes.new", "");
    Ok(Json(json!({"codes": list})))
}

/// What happened in this account, and by whom.
pub async fn activity(State(app): State<S>, ctx: Ctx) -> R {
    ctx.in_person()?;
    let n = &ctx.username;
    let mut rows = app.db.rows("SELECT id,at,actor,action,detail,ip FROM audit WHERE at>=(SELECT created_at FROM users WHERE id=?1) AND (actor=?2 OR actor=?2||' via API' OR substr(actor,1,length(?2)+10)=?2||' with AI (' OR substr(actor,-length(?2)-4)=' as '||?2) ORDER BY id DESC LIMIT 200", params![ctx.id, n])?;
    for r in &mut rows {
        let a = r.s("actor");
        let by = if a == *n { "you" } else if a.ends_with(" via API") { "api" } else if a.starts_with(&format!("{n} with AI (")) { "ai" } else { "other" };
        // Who works for the provider, and from where, is not the customer's business; that they were here is.
        if by == "other" { r["ip"] = "".into(); }
        r["by"] = by.into();
        if let Some(o) = r.as_object_mut() { o.remove("actor"); }
    }
    Ok(Json(json!(rows)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn choices() {
        let s = of(&json!({"safety": "{\"idle\":15,\"nets\":[\"203.0.113.0/24\",\"2001:db8::/32\"],\"one\":true}"}));
        assert!(s.b("one") && s.b("reset_mail") && !s.b("ask"));
        assert!(from_here(&s, "203.0.113.9") && from_here(&s, "2001:db8::5") && !from_here(&s, "198.51.100.1") && !from_here(&s, ""));
        assert!(rested(&s, now() - 1000) && !rested(&s, now() - 800));
        let d = of(&json!({"safety": ""}));
        assert!(from_here(&d, "198.51.100.1") && !rested(&d, 0) && d.b("tell_failed"));
    }
    #[test]
    fn weighs() {
        assert!(heavy(&Method::DELETE, "/domains/4") && heavy(&Method::POST, "/me/tokens") && heavy(&Method::DELETE, "/cloud/backups/2"));
        assert!(!heavy(&Method::GET, "/domains/4") && !heavy(&Method::DELETE, "/notes/4") && !heavy(&Method::DELETE, "/databases/4/slow"));
    }
}
