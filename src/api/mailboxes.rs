use crate::{auth::{self, Ctx}, db::J, error::*, secret, services::{imap, mail}, state::S};
use axum::{extract::{Path, Query, State}, response::Response, Json};
use mail_parser::{MessageParser, MimeHeaders};
use rusqlite::params;
use serde_json::{json, Value};

pub async fn list(State(app): State<S>, ctx: Ctx) -> R {
    let w = ctx.scope("d.user_id");
    Ok(Json(json!({
        "mailboxes": ctx.shared(app.db.rows(&format!("SELECT m.id,m.local,m.quota_mb,m.domain_id,d.name AS domain,u.username AS owner,
            (SELECT COALESCE(SUM(size),0) FROM mail_messages x WHERE x.mailbox_id=m.id) AS used, (SELECT COUNT(*) FROM mail_messages x WHERE x.mailbox_id=m.id AND seen=0 AND folder='inbox') AS unread
            FROM mailboxes m JOIN domains d ON d.id=m.domain_id JOIN users u ON u.id=d.user_id WHERE {w} ORDER BY d.name,m.local"), [])?, "domain_id"),
        "aliases": ctx.shared(app.db.rows(&format!("SELECT a.id,a.local,a.dest,a.domain_id,d.name AS domain,u.username AS owner FROM mail_aliases a JOIN domains d ON d.id=a.domain_id JOIN users u ON u.id=d.user_id WHERE {w} ORDER BY d.name,a.local"), [])?, "domain_id"),
    })))
}
fn local(app: &S, ctx: &Ctx, b: &Value) -> Result<(Value, String), E> {
    let d = ctx.own(app, "domains", b.i("domain_id"))?;
    let l = b.s("local").to_lowercase();
    if !mail::valid_local(&l) {
        return Err(bad("The part before @ may use letters, digits, dots, dashes and underscores"));
    }
    Ok((d, l))
}
fn quota(b: &Value) -> Result<i64, E> {
    let q = b.i("quota_mb");
    if (1..=102_400).contains(&q) { Ok(q) } else { Err(bad("Mailbox size is between 1 and 102400 MB")) }
}
pub async fn create(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    let (d, l) = local(&app, &ctx, &b)?;
    auth::check_limit(&app, d.i("user_id"), "mailboxes")?;
    let pass = b["password"].as_str().unwrap_or("");
    auth::valid_password(pass)?;
    if app.db.int("SELECT (SELECT COUNT(*) FROM mailboxes WHERE domain_id=?1 AND local=?2)+(SELECT COUNT(*) FROM mail_aliases WHERE domain_id=?1 AND local=?2)", params![d.i("id"), l])? > 0 {
        return Err(bad("This address already exists"));
    }
    app.db.exec("INSERT INTO mailboxes(domain_id,local,password,quota_mb) VALUES(?,?,?,?)", params![d.i("id"), l, secret::hash_password(pass), quota(&b)?])?;
    ctx.log(&app, "mailbox.create", format!("{l}@{}", d.s("name")));
    ok()
}
pub async fn update(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let m = ctx.own_via_domain(&app, "mailboxes", id)?;
    let pass = b["password"].as_str().unwrap_or("");
    if !pass.is_empty() {
        auth::valid_password(pass)?;
        app.db.exec("UPDATE mailboxes SET password=? WHERE id=?", params![secret::hash_password(pass), id])?;
    }
    app.db.exec("UPDATE mailboxes SET quota_mb=? WHERE id=?", params![quota(&b)?, id])?;
    ctx.log(&app, "mailbox.update", format!("{}@{}", m.s("local"), m.s("domain")));
    ok()
}
pub async fn remove(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let m = ctx.own_via_domain(&app, "mailboxes", id)?;
    let _ = std::fs::remove_dir_all(mail::folder(&app, &m));
    app.db.exec("DELETE FROM mailboxes WHERE id=?", [id])?;
    ctx.log(&app, "mailbox.delete", format!("{}@{}", m.s("local"), m.s("domain")));
    ok()
}
pub async fn create_alias(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    let (d, l) = local(&app, &ctx, &b)?;
    let dest = b.s("dest").to_lowercase();
    if !mail::valid_address(&dest) {
        return Err(bad("Enter the full address mail should go to"));
    }
    if dest == format!("{l}@{}", d.s("name")) {
        return Err(bad("An address cannot forward to itself"));
    }
    if app.db.int("SELECT COUNT(*) FROM mailboxes WHERE domain_id=? AND local=?", params![d.i("id"), l])? > 0 {
        return Err(bad("A mailbox with this address exists. Forwarding needs an address of its own."));
    }
    if app.db.int("SELECT COUNT(*) FROM mail_aliases WHERE domain_id=?", [d.i("id")])? >= 200 {
        return Err(bad("A domain can have 200 forwarders"));
    }
    app.db.exec("INSERT OR IGNORE INTO mail_aliases(domain_id,local,dest) VALUES(?,?,?)", params![d.i("id"), l, dest])?;
    ctx.log(&app, "forwarder.create", format!("{l}@{} to {dest}", d.s("name")));
    ok()
}
pub async fn remove_alias(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let a = ctx.own_via_domain(&app, "mail_aliases", id)?;
    app.db.exec("DELETE FROM mail_aliases WHERE id=?", [id])?;
    ctx.log(&app, "forwarder.delete", format!("{}@{}", a.s("local"), a.s("domain")));
    ok()
}

// ---- Webmail ----
/// Messages of one folder, newest first. `q` searches sender, recipients and subject.
pub async fn messages(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Query(q): Query<Value>) -> R {
    let m = ctx.own_via_domain(&app, "mailboxes", id)?;
    let all = imap::folders(&app, id);
    let folder = all.iter().find(|f| **f == q.s("folder")).cloned().unwrap_or("inbox".into());
    let unread = app.db.rows("SELECT folder,COUNT(*) AS n FROM mail_messages WHERE mailbox_id=? AND seen=0 GROUP BY folder", [id])?;
    let folders: Vec<Value> = all.iter().map(|f| json!({"id": f, "name": imap::readable(f), "unread": unread.iter().find(|u| u["folder"] == f.as_str()).map(|u| u.i("n")).unwrap_or(0)})).collect();
    let find = format!("%{}%", q.s("q").replace(['%', '_'], ""));
    let (limit, offset) = (q.i("limit").clamp(1, 200).max(if q.has("limit") { 1 } else { 100 }), q.i("offset").max(0));
    let filter = "mailbox_id=?1 AND folder=?2 AND (?3='%%' OR sender LIKE ?3 OR rcpt LIKE ?3 OR subject LIKE ?3) AND (?4=0 OR seen=0) AND (?5=0 OR flags LIKE '%\\Flagged%')";
    let yes = |k: &str| matches!(q.s(k).as_str(), "1" | "true") || q[k] == true;
    let args = params![id, folder, find, yes("unread"), yes("flagged")];
    Ok(Json(json!({
        "folders": folders, "folder": folder,
        "address": format!("{}@{}", m.s("local"), m.s("domain")),
        "total": app.db.int(&format!("SELECT COUNT(*) FROM mail_messages WHERE {filter}"), args)?,
        "messages": app.db.rows(&format!("SELECT id,sender,rcpt,subject,size,seen,flags LIKE '%\\Flagged%' AS flagged,flags LIKE '%\\Answered%' AS answered,created_at FROM mail_messages WHERE {filter} ORDER BY id DESC LIMIT {limit} OFFSET {offset}"), args)?,
    })))
}
fn load(app: &S, ctx: &Ctx, id: i64) -> Result<(Value, Value, Vec<u8>), E> {
    let x = app.db.row("SELECT * FROM mail_messages WHERE id=?", [id])?.ok_or_else(|| not_found("Message not found"))?;
    let m = ctx.own_via_domain(app, "mailboxes", x.i("mailbox_id"))?;
    let raw = std::fs::read(mail::folder(app, &m).join(x.s("file"))).unwrap_or_default();
    Ok((x, m, raw))
}
fn addrs(a: Option<&mail_parser::Address>) -> Vec<String> {
    a.map(|a| a.iter().filter_map(|x| x.address().map(|s| s.to_string())).collect()).unwrap_or_default()
}
/// One message. Opening it marks it read, unless `peek` is set.
pub async fn message(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Query(q): Query<Value>) -> R {
    let (x, _, raw) = load(&app, &ctx, id)?;
    if !(q.s("peek") == "1" || q["peek"] == true) { app.db.exec("UPDATE mail_messages SET seen=1 WHERE id=?", [id])?; }
    let p = MessageParser::default().parse(&raw);
    let text = p.as_ref().and_then(|p| p.body_text(0)).map(|t| t.into_owned()).unwrap_or_default();
    let html = p.as_ref().filter(|p| p.html_body.iter().any(|i| p.part(*i).map(|x| x.is_text_html()).unwrap_or(false))).and_then(|p| p.body_html(0)).map(|t| t.into_owned());
    let files: Vec<Value> = p.iter().flat_map(|p| p.attachments()).map(|a| json!({"name": a.attachment_name().unwrap_or("attachment"), "size": a.contents().len()})).collect();
    let flags = x.s("flags");
    Ok(Json(json!({"id": id, "folder": x["folder"], "from": x["sender"], "to": x["rcpt"], "subject": x["subject"], "date": x["created_at"],
        "cc": addrs(p.as_ref().and_then(|p| p.cc())), "bcc": addrs(p.as_ref().and_then(|p| p.bcc())), "reply_to": addrs(p.as_ref().and_then(|p| p.reply_to())),
        "message_id": p.as_ref().and_then(|p| p.message_id()), "seen": true, "flagged": flags.contains("\\Flagged"), "answered": flags.contains("\\Answered"), "draft": x["folder"] == "drafts",
        "text": text, "html": html, "attachments": files})))
}
pub async fn attachment(State(app): State<S>, ctx: Ctx, Path((id, n)): Path<(i64, usize)>) -> Result<Response, E> {
    let (_, _, raw) = load(&app, &ctx, id)?;
    let p = MessageParser::default().parse(&raw).ok_or_else(|| not_found("Attachment not found"))?;
    let a = p.attachments().nth(n).ok_or_else(|| not_found("Attachment not found"))?;
    Ok(super::attachment(a.attachment_name().unwrap_or("attachment")).body(a.contents().to_vec().into())?)
}
/// To the trash; from the trash, or with `forever`, gone for good.
pub async fn delete_message(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Query(q): Query<Value>) -> R {
    let (x, m, _) = load(&app, &ctx, id)?;
    if x["folder"] == "trash" || x["folder"] == "drafts" || q.s("forever") == "1" { mail::remove(&app, &m, &x) } else { imap::shift(&app, &m, id, "trash")?; }
    ok()
}
fn set_flag(flags: &str, flag: &str, on: bool) -> String {
    let mut v: Vec<&str> = flags.split_whitespace().filter(|f| !f.eq_ignore_ascii_case(flag)).collect();
    if on { v.push(flag) }
    v.join(" ")
}
/// Change a message: `seen`, `flagged`, and `folder` to move it.
pub async fn move_message(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let (x, m, _) = load(&app, &ctx, id)?;
    if let Some(s) = b["seen"].as_bool() { app.db.exec("UPDATE mail_messages SET seen=? WHERE id=?", params![s, id])?; }
    if let Some(f) = b["flagged"].as_bool() { app.db.exec("UPDATE mail_messages SET flags=? WHERE id=?", params![set_flag(&x.s("flags"), "\\Flagged", f), id])?; }
    let mut now = id;
    let to = b.s("folder");
    if !to.is_empty() && to != x.s("folder") {
        if !imap::folders(&app, m.i("id")).contains(&to) { return Err(bad("This folder does not exist")) }
        now = imap::shift(&app, &m, id, &to)?;
    }
    Ok(Json(json!({"ok": true, "id": now})))
}
/// Mark every message of a folder read.
pub async fn read_all(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    ctx.own_via_domain(&app, "mailboxes", id)?;
    app.db.exec("UPDATE mail_messages SET seen=1 WHERE mailbox_id=? AND folder=?", params![id, if b.s("folder").is_empty() { "inbox".into() } else { b.s("folder") }])?;
    ok()
}

fn addr_list(v: &Value) -> Vec<String> {
    let s = match v { Value::Array(a) => a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(","), _ => v.as_str().unwrap_or("").to_string() };
    s.split([',', ';', ' ', '\n']).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
}
/// Write a message, then send it or keep it as a draft.
/// Body: to, cc, bcc (lists or comma separated), subject, text, html, name, attachments
/// [{name, type, data (base64)}], reply_to (id of the message answered), draft (keep, do not send)
/// and draft_id (the draft this replaces).
pub async fn send(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    use base64::Engine;
    use lettre::message::{header::ContentType, Attachment, Mailbox, MultiPart, SinglePart};
    let m = ctx.own_via_domain(&app, "mailboxes", id)?;
    if !app.account_active(m.i("user_id")) {
        return Err(forbidden("This account is suspended"));
    }
    let draft = b.b("draft");
    let from = format!("{}@{}", m.s("local"), m.s("domain"));
    let (to, cc, bcc) = (addr_list(&b["to"]), addr_list(&b["cc"]), addr_list(&b["bcc"]));
    let everyone: Vec<String> = to.iter().chain(&cc).chain(&bcc).cloned().collect();
    if (!draft && to.is_empty() && cc.is_empty() && bcc.is_empty()) || everyone.len() > 50 || everyone.iter().any(|t| !mail::valid_address(t)) {
        return Err(bad("Enter up to 50 full email addresses"));
    }
    let name = b.s("name").replace(['"', '<', '>', '\r', '\n'], "");
    let me: Mailbox = if name.is_empty() { from.parse()? } else { format!("\"{name}\" <{from}>").parse()? };
    let mut msg = lettre::Message::builder().from(me).subject(b.s("subject").replace(['\r', '\n'], " ")).message_id(Some(format!("<{}@{}>", secret::random(24), m.s("domain"))));
    let parse = |t: &String| t.parse::<Mailbox>().map_err(|_| bad(format!("{t} is not a valid address")));
    for t in &to { msg = msg.to(parse(t)?) }
    for t in &cc { msg = msg.cc(parse(t)?) }
    if draft { for t in &bcc { msg = msg.bcc(parse(t)?) } }
    // A draft may have no recipient yet, but a message needs an envelope.
    if draft && to.is_empty() && cc.is_empty() && bcc.is_empty() {
        let a: lettre::Address = from.parse().map_err(|_| bad("This mailbox has no valid address"))?;
        msg = msg.envelope(lettre::address::Envelope::new(Some(a.clone()), vec![a]).map_err(|_| bad("This mailbox has no valid address"))?);
    }
    let answered = if b.i("reply_to") > 0 {
        let (x, _, raw) = load(&app, &ctx, b.i("reply_to"))?;
        if let Some(mid) = MessageParser::default().parse_headers(&raw).and_then(|p| p.message_id().map(|s| format!("<{s}>"))) {
            msg = msg.in_reply_to(mid.clone()).references(mid);
        }
        Some(x)
    } else { None };
    let text = b.s("text");
    let html = b.s("html");
    let body = if html.is_empty() { SinglePart::plain(text) } else { SinglePart::html(html) };
    let mut files = vec![];
    let mut total = 0usize;
    for a in b["attachments"].as_array().cloned().unwrap_or_default() {
        let data = base64::engine::general_purpose::STANDARD.decode(a.s("data").as_bytes()).map_err(|_| bad("An attachment is not valid base64"))?;
        total += data.len();
        if total > 20 << 20 { return Err(bad("Attachments may be 20 MB together")) }
        let kind = ContentType::parse(&a.s("type")).unwrap_or(ContentType::parse("application/octet-stream").unwrap());
        files.push(Attachment::new(a.s("name").replace(['/', '\\', '\r', '\n', '"'], "_")).body(data, kind));
    }
    let raw = if files.is_empty() { msg.singlepart(body)?.formatted() } else {
        let mut mp = MultiPart::mixed().singlepart(body);
        for f in files { mp = mp.singlepart(f) }
        msg.multipart(mp)?.formatted()
    };
    // A draft that is sent or saved again is replaced.
    if b.i("draft_id") > 0 {
        if let Ok((x, dm, _)) = load(&app, &ctx, b.i("draft_id")) { if x["folder"] == "drafts" && dm.i("id") == id { mail::remove(&app, &dm, &x) } }
    }
    if draft {
        let n = mail::store(&app, &m, "drafts", &from, &raw, true).map_err(|e| bad(format!("{e:#}")))?;
        app.db.exec("UPDATE mail_messages SET flags='\\Draft' WHERE id=?", [n])?;
        return Ok(Json(json!({"id": n, "draft": true})));
    }
    if !mail::allowance(&app, id, &everyone) {
        return Err(bad(format!("This mailbox has reached its limit of {} recipients per hour", mail::hourly())));
    }
    let mut failed = vec![];
    for t in &everyone {
        if let Err(e) = mail::deliver(&app, &from, t, &raw).await {
            failed.push(format!("{t}: {e:#}"));
        }
    }
    if failed.len() == everyone.len() {
        return Err(bad(format!("Not sent. {}", failed.join("; "))));
    }
    if let Some(x) = answered { app.db.exec("UPDATE mail_messages SET flags=? WHERE id=?", params![set_flag(&x.s("flags"), "\\Answered", true), x.i("id")])?; }
    let n = mail::store(&app, &m, "sent", &from, &raw, true).ok();
    Ok(Json(json!({"id": n, "warning": failed.join("; ")})))
}
