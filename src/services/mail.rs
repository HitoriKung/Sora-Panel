//! Mail: SMTP for incoming messages and for mail programs, POP3, and delivery for webmail.
//! Strangers can only send to local addresses, so this server can never be an open relay.
use super::{guard, wire::{self, Wire}};
use crate::{db::J, secret, state::S};
use anyhow::{bail, Context};
use serde_json::Value;
use std::{net::IpAddr, path::PathBuf, time::Duration};
use tokio::task::JoinHandle;

/// The largest message that is taken in.
pub fn most() -> usize { (super::options::MAIL_MB.get() as usize) << 20 }
/// Time for one whole message to arrive, and how many large ones may do so together.
const DATA_TIME: Duration = Duration::from_secs(600);
static LARGE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(10);
/// Recipients outside this server that one mailbox may reach per hour.
pub fn hourly() -> usize { super::options::MAIL_HOURLY.get() as usize }

pub fn valid_local(l: &str) -> bool {
    !l.is_empty() && l.len() <= 64 && !l.starts_with('.') && !l.ends_with('.') && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b".-_+".contains(&b))
}
pub fn valid_address(a: &str) -> bool {
    a.split_once('@').map(|(l, d)| valid_local(&l.to_lowercase()) && super::dns::valid_name(d) && d.contains('.')).unwrap_or(false)
}

pub async fn start_smtp(app: &S) -> anyhow::Result<Vec<JoinHandle<()>>> {
    let c = &app.cfg;
    wire::listen(app, &[(c.smtp_port, false), (c.submission_port, false), (c.smtps_port, true)], |app, w, port| async move {
        let submission = port != app.cfg.smtp_port;
        smtp(app, w, submission).await
    }).await
}
pub async fn start_pop3(app: &S) -> anyhow::Result<Vec<JoinHandle<()>>> {
    wire::listen(app, &[(app.cfg.pop3_port, false), (app.cfg.pop3s_port, true)], |app, w, _| pop3(app, w)).await
}

pub enum Dest {
    Mailbox(Value),
    Alias(Vec<String>),
}
/// Where a local address goes; None when this server does not host it.
pub fn lookup(app: &S, addr: &str) -> Option<Dest> {
    let addr = addr.to_lowercase();
    let (l, d) = addr.split_once('@')?;
    let m = app
        .db
        .row("SELECT m.*, d.name AS domain, d.user_id, u.username AS owner FROM mailboxes m JOIN domains d ON d.id=m.domain_id JOIN users u ON u.id=d.user_id WHERE m.local=? AND d.name=?", [l, d])
        .ok()??;
    app.account_active(m.i("user_id")).then_some(Dest::Mailbox(m))
}
pub fn route(app: &S, addr: &str) -> Option<Dest> {
    if let Some(m) = lookup(app, addr) {
        return Some(m);
    }
    let addr = addr.to_lowercase();
    let (l, d) = addr.split_once('@')?;
    let v: Vec<String> = app.db.rows("SELECT a.dest FROM mail_aliases a JOIN domains d ON d.id=a.domain_id WHERE a.local=? AND d.name=?", [l, d]).ok()?.iter().map(|r| r.s("dest")).collect();
    (!v.is_empty()).then_some(Dest::Alias(v))
}

pub fn folder(app: &S, m: &Value) -> PathBuf {
    app.cfg.data_dir.join("mail").join(m.s("owner")).join(m.s("id"))
}
/// Store one message in a mailbox folder.
pub fn store(app: &S, m: &Value, folder_name: &str, from: &str, raw: &[u8], seen: bool) -> anyhow::Result<i64> {
    let used = app.db.int("SELECT SUM(size) FROM mail_messages WHERE mailbox_id=?", [m.i("id")])? as usize;
    if used + raw.len() > (m.i("quota_mb") as usize) << 20 || app.room(m.i("user_id")) < raw.len() as u64 {
        bail!("mailbox is full");
    }
    put(app, m, folder_name, from, raw, seen)
}
/// The same without asking for room.
pub fn put(app: &S, m: &Value, folder_name: &str, from: &str, raw: &[u8], seen: bool) -> anyhow::Result<i64> {
    let dir = folder(app, m);
    std::fs::create_dir_all(&dir)?;
    let file = format!("{}.eml", secret::random(24));
    std::fs::write(dir.join(&file), raw)?;
    app.add_usage(m.i("user_id"), raw.len() as u64);
    let p = mail_parser::MessageParser::default().parse(raw);
    let subject = p.as_ref().and_then(|p| p.subject()).unwrap_or("").chars().take(300).collect::<String>();
    let sender = p.as_ref().and_then(|p| p.from()).and_then(|f| f.first()).map(|a| format!("{} <{}>", a.name().unwrap_or(""), a.address().unwrap_or(from)).trim().to_string()).unwrap_or(from.into());
    let rcpt = p.as_ref().and_then(|p| p.to()).map(|t| t.iter().filter_map(|a| a.address()).collect::<Vec<_>>().join(", ")).unwrap_or_default();
    Ok(app.db.insert(
        "INSERT INTO mail_messages(mailbox_id,folder,sender,rcpt,subject,size,seen,file) VALUES(?,?,?,?,?,?,?,?)",
        rusqlite::params![m.i("id"), folder_name, sender, rcpt, subject, raw.len() as i64, seen, file],
    )?)
}

/// Deliver to a local address or hand over to the outgoing mail server.
pub async fn deliver(app: &S, from: &str, to: &str, raw: &[u8]) -> anyhow::Result<()> {
    let mut queue = vec![(to.to_string(), 0)];
    let mut seen = std::collections::HashSet::new();
    let mut last = Ok(());
    while let Some((to, depth)) = queue.pop() {
        if depth > 5 || !seen.insert(to.to_lowercase()) {
            continue;
        }
        let r = match route(app, &to) {
            Some(Dest::Mailbox(m)) => store(app, &m, "inbox", from, raw, false).map(|_| ()),
            Some(Dest::Alias(v)) => {
                queue.extend(v.into_iter().map(|d| (d, depth + 1)));
                Ok(())
            }
            None => relay(app, from, &to, raw).await,
        };
        if let Err(e) = r {
            app.audit("system", "mail.failed", &format!("{from} to {to}: {e:#}"), "");
            last = Err(e);
        }
    }
    last
}

/// Send to another server: signed with DKIM, then through the smarthost or straight to the
/// recipient's mail server by way of the queue.
pub async fn relay(app: &S, from: &str, to: &str, raw: &[u8]) -> anyhow::Result<()> {
    use lettre::{address::Envelope, transport::smtp::{authentication::Credentials, client::{Tls, TlsParameters}}, AsyncSmtpTransport, AsyncTransport, Tokio1Executor};
    let host = app.db.setting("smarthost");
    let local = to.split_once('@').map(|(_, d)| app.db.int("SELECT COUNT(*) FROM domains WHERE name=? AND kind<>'subdomain'", [d]).unwrap_or(0) > 0).unwrap_or(false);
    if local {
        bail!("no such mailbox");
    }
    let raw = &super::dkim::sign(app, from, raw)[..];
    match super::outbox::method(app) {
        "off" => bail!("sending to other servers is turned off (Mail server)"),
        "direct" => return super::outbox::enqueue(app, from, to, raw),
        _ => {}
    }
    let port = app.db.setting("smarthost_port").parse().unwrap_or(587);
    let params = TlsParameters::new(host.clone())?;
    let tls = if port == 465 { Tls::Wrapper(params) } else { Tls::Required(params) };
    let mut b = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&host).port(port).tls(tls).timeout(Some(Duration::from_secs(30)));
    let user = app.db.setting("smarthost_user");
    if !user.is_empty() {
        b = b.credentials(Credentials::new(user, app.vault.unseal(&app.db.setting("smarthost_pass"))));
    }
    b.build().send_raw(&Envelope::new(Some(from.parse()?), vec![to.parse()?])?, raw).await?;
    Ok(())
}

fn address(arg: &str) -> Option<String> {
    let s = arg.split_once(':')?.1.trim();
    let a = s.strip_prefix('<')?.split_once('>')?.0;
    Some(a.to_string())
}

/// May this signed-in mailbox send as `from`? Its own address and forwarders that lead to it.
fn may_send_as(app: &S, m: &Value, from: &str) -> bool {
    let own = format!("{}@{}", m.s("local"), m.s("domain"));
    let from = from.to_lowercase();
    if from == own { return true }
    let Some((_, d)) = from.split_once('@') else { return false };
    let mine = app.db.int("SELECT COUNT(*) FROM domains WHERE name=? AND user_id=?", rusqlite::params![d, m.i("user_id")]).unwrap_or(0) > 0;
    mine && matches!(route(app, &from), Some(Dest::Alias(v)) if v.iter().any(|d| d.eq_ignore_ascii_case(&own)))
}
/// Count recipients outside this server, so a stolen password cannot send spam for long.
pub fn allowance(app: &S, mailbox: i64, to: &[String]) -> bool {
    let n = to.iter().filter(|t| route(app, t).is_none()).count();
    let mut m = app.mail_sent.lock().unwrap();
    m.retain(|_, (t, _)| t.elapsed() < Duration::from_secs(3600));
    let e = m.entry(mailbox).or_insert((std::time::Instant::now(), 0));
    if e.1 + n > hourly() { return false }
    e.1 += n;
    true
}
/// Tell the sender which recipients did not get the message.
pub fn bounce(app: &S, m: &Value, host: &str, failed: &[String]) {
    let raw = format!(
        "From: Mail delivery <postmaster@{host}>\r\nTo: <{}@{}>\r\nSubject: Some recipients did not get your message\r\nDate: {}\r\nAuto-Submitted: auto-replied\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nYour message could not be delivered to:\r\n\r\n{}\r\n",
        m.s("local"), m.s("domain"), chrono::Utc::now().to_rfc2822(), failed.join("\r\n")
    );
    let _ = store(app, m, "inbox", "", raw.as_bytes(), false);
}

fn b64(s: &str) -> Option<String> {
    use base64::Engine;
    String::from_utf8(base64::engine::general_purpose::STANDARD.decode(s.trim()).ok()?).ok()
}
/// The user name and password of AUTH PLAIN.
pub fn plain(s: &str) -> Option<(String, String)> {
    let v = b64(s)?;
    let mut p = v.split('\0').skip(1);
    Some((p.next()?.to_string(), p.next()?.to_string()))
}

/// Port 25 takes mail for addresses on this server. The submission ports send for signed-in mailboxes.
async fn smtp(app: S, mut w: Wire, submission: bool) -> anyhow::Result<()> {
    let host = { let h = app.db.setting("hostname"); if h.is_empty() { "sorapanel.local".to_string() } else { h } };
    // Websites on this server may send out only when an administrator allows it.
    let trusted = !submission && w.peer.is_loopback() && app.db.setting("php_mail_relay") == "1" && super::outbox::method(&app) != "off";
    let (mut helo, mut from, mut to): (String, Option<String>, Vec<String>) = ("".into(), None, vec![]);
    let mut me: Option<Value> = None;
    let mut errors = 0;
    macro_rules! say { ($($a:tt)*) => { w.say(format!($($a)*)).await? } }
    w.idle = Duration::from_secs(120);
    say!("220 {host} ESMTP");
    loop {
        let l = w.text(16384).await?.trim_end().to_string();
        let up = l.to_uppercase();
        let cmd = up.split([' ', ':']).next().unwrap_or("");
        match cmd {
            "EHLO" | "HELO" => {
                helo = l[4..].trim().chars().filter(|c| c.is_ascii_graphic()).take(100).collect();
                if cmd == "HELO" {
                    say!("250 {host}");
                    continue;
                }
                let tls = if w.tls { "" } else { "250-STARTTLS\r\n" };
                let auth = if submission && w.may_sign_in(&app) { "250-AUTH PLAIN LOGIN\r\n" } else { "" };
                let most = most();
                say!("250-{host}\r\n250-SIZE {most}\r\n{tls}{auth}250 8BITMIME")
            }
            "STARTTLS" if !w.tls => {
                say!("220 Ready to start TLS");
                w.start_tls().await?;
                (from, to, me) = (None, vec![], None);
            }
            "AUTH" if submission && me.is_none() => {
                if !w.may_sign_in(&app) {
                    say!("538 Encryption is required. Use port {} with SSL/TLS", app.cfg.smtps_port);
                    continue;
                }
                let mut a = l.split_whitespace().skip(1);
                let (kind, first) = (a.next().unwrap_or("").to_uppercase(), a.next().map(|s| s.to_string()));
                let login = match kind.as_str() {
                    "PLAIN" => {
                        let v = match first { Some(v) => v, None => { say!("334 "); w.text(4096).await? } };
                        plain(&v)
                    }
                    "LOGIN" => {
                        let u = match first { Some(v) => v, None => { say!("334 VXNlcm5hbWU6"); w.text(4096).await? } };
                        say!("334 UGFzc3dvcmQ6");
                        let p = w.text(4096).await?;
                        b64(&u).zip(b64(&p))
                    }
                    _ => {
                        say!("504 Use AUTH PLAIN or AUTH LOGIN");
                        continue;
                    }
                };
                if let Some((u, p)) = login { me = sign_in(&app, "smtp", &u, &p, w.peer).await }
                if me.is_some() {
                    say!("235 Signed in")
                } else {
                    errors += 3;
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    say!("535 Sign in failed")
                }
            }
            "MAIL" if submission && me.is_none() => say!("530 Please sign in first"),
            "MAIL" => match address(&l) {
                Some(a) if me.as_ref().map(|m| !may_send_as(&app, m, &a)).unwrap_or(false) => say!("553 This mailbox cannot send as {a}"),
                Some(a) if a.is_empty() || valid_address(&a) || a.ends_with("@localhost") => {
                    from = Some(a);
                    to.clear();
                    say!("250 OK")
                }
                _ => say!("501 Bad sender address"),
            },
            "RCPT" => match (address(&l), &from) {
                (_, None) => say!("503 Send MAIL first"),
                _ if to.len() >= 50 => say!("452 Too many recipients"),
                (Some(a), _) if route(&app, &a).is_some() || ((trusted || me.is_some()) && valid_address(&a)) => {
                    to.push(a);
                    say!("250 OK")
                }
                _ => {
                    errors += 1;
                    say!("550 No such mailbox here")
                }
            },
            "DATA" if to.is_empty() => say!("503 No recipients"),
            "DATA" => {
                say!("354 End with a single dot");
                let by = if me.is_some() { "a signed-in user".to_string() } else { format!("{helo} ([{}])", w.peer) };
                let mut raw = format!("Received: from {by} by {host}; {}\r\n", chrono::Utc::now().to_rfc2822()).into_bytes();
                let (mut big, mut room, mut whole) = (false, None, true);
                let end = std::time::Instant::now() + DATA_TIME;
                loop {
                    let mut l = w.line(1 << 20).await?;
                    if std::time::Instant::now() > end { bail!("too slow") }
                    // Only a dot between two proper line ends is the end. Taking a bare LF for one would let
                    // a stranger hide a second, forged message in the first (SMTP smuggling).
                    if whole && l == b".\r\n" { break }
                    whole = l.ends_with(b"\r\n");
                    if !whole && l.ends_with(b"\n") { l.pop(); l.extend_from_slice(b"\r\n"); }
                    // Large messages wait in memory, so only some may arrive at the same time.
                    if room.is_none() && raw.len() > 1 << 20 { room = Some(tokio::time::timeout(Duration::from_secs(120), LARGE.acquire()).await??) }
                    if raw.len() + l.len() > most() {
                        big = true;
                    } else {
                        raw.extend_from_slice(if l.starts_with(b".") { &l[1..] } else { &l });
                    }
                }
                let sender = from.take().unwrap_or_default();
                let list = std::mem::take(&mut to);
                let shown = mail_parser::MessageParser::default().parse_headers(&raw[..]).and_then(|p| p.from().and_then(|f| f.first()).and_then(|a| a.address().map(|a| a.to_string())));
                let honest = me.as_ref().map(|m| shown.map(|s| may_send_as(&app, m, &s)).unwrap_or(false)).unwrap_or(true);
                if big {
                    say!("552 Message is too large")
                } else if !honest {
                    say!("553 The From address must be the address of this mailbox")
                } else if me.as_ref().map(|m| !allowance(&app, m.i("id"), &list)).unwrap_or(false) {
                    let n = hourly();
                    say!("452 This mailbox has reached its limit of {n} recipients per hour")
                } else {
                    let mut failed = vec![];
                    for t in &list {
                        if let Err(e) = deliver(&app, &sender, t, &raw).await { failed.push(format!("{t}: {e:#}")) }
                    }
                    if failed.len() == list.len() {
                        if me.is_some() { say!("554 {}", failed[0].replace(['\r', '\n'], " ")) } else { say!("452 Could not be delivered") }
                    } else {
                        if let Some(m) = me.as_ref().filter(|_| !failed.is_empty()) { bounce(&app, m, &host, &failed) }
                        say!("250 Delivered")
                    }
                }
            }
            "RSET" => {
                from = None;
                to.clear();
                say!("250 OK")
            }
            "NOOP" => say!("250 OK"),
            "VRFY" => say!("252 Try sending"),
            "QUIT" => {
                say!("221 Goodbye");
                return Ok(());
            }
            _ => {
                errors += 1;
                say!("502 Not supported")
            }
        }
        if errors > 10 {
            say!("421 Too many errors");
            return Ok(());
        }
    }
}

/// Check a mailbox password. Every mail protocol counts failures separately.
pub async fn sign_in(app: &S, via: &str, user: &str, pass: &str, ip: IpAddr) -> Option<Value> {
    let key = format!("{via}:{}:{}", guard::net(ip), user.to_lowercase());
    if app.throttled(&key) {
        return None;
    }
    let m = match lookup(app, user) { Some(Dest::Mailbox(m)) => Some(m), _ => None };
    // Webmail opened from the panel signs in with a token of its session.
    if let Some(id) = super::roundcube::by_token(app, user, pass) {
        if m.as_ref().map(|m| m.i("id") == id).unwrap_or(false) { return m }
    }
    let hash = m.as_ref().map(|m| m.s("password")).unwrap_or_else(secret::dummy_hash);
    let good = secret::verify_async(pass.into(), hash).await;
    match m.filter(|_| good) {
        Some(m) => {
            app.cleared(&key);
            Some(m)
        }
        None => {
            app.failed(&key);
            guard::wrong(app, &ip.to_string());
            None
        }
    }
}

async fn pop3(app: S, mut w: Wire) -> anyhow::Result<()> {
    w.idle = Duration::from_secs(60);
    let (mut user, mut bx): (String, Option<Value>) = (String::new(), None);
    let mut msgs: Vec<(Value, bool)> = vec![];
    macro_rules! say { ($($a:tt)*) => { w.say(format!($($a)*)).await? } }
    say!("+OK POP3 server ready");
    loop {
        let l = w.text(1024).await?;
        let (cmd, arg) = l.split_once(' ').unwrap_or((&l, ""));
        let cmd = cmd.to_uppercase();
        if bx.is_none() {
            match cmd.as_str() {
                "STLS" if !w.tls => {
                    say!("+OK Starting TLS");
                    w.start_tls().await?;
                }
                "USER" | "PASS" if !w.may_sign_in(&app) => say!("-ERR Encryption is required. Use port {} with SSL/TLS", app.cfg.pop3s_port),
                "USER" => {
                    user = arg.trim().into();
                    say!("+OK")
                }
                "PASS" => match sign_in(&app, "pop", &user, arg, w.peer).await {
                    Some(m) => {
                        msgs = app.db.rows("SELECT * FROM mail_messages WHERE mailbox_id=? AND folder='inbox' ORDER BY id", [m.i("id")])?.into_iter().map(|m| (m, false)).collect();
                        bx = Some(m);
                        w.idle = Duration::from_secs(600);
                        say!("+OK {} messages", msgs.len())
                    }
                    None => {
                        tokio::time::sleep(Duration::from_secs(1)).await;
                        say!("-ERR Sign in failed")
                    }
                },
                "CAPA" => say!("+OK\r\nUSER\r\nUIDL\r\nTOP\r\n{}.", if w.tls { "" } else { "STLS\r\n" }),
                "QUIT" => {
                    say!("+OK Goodbye");
                    return Ok(());
                }
                _ => say!("-ERR Sign in first"),
            }
            continue;
        }
        let m = bx.as_ref().context("signed in")?;
        let mut args = arg.split_whitespace();
        let n = args.next().and_then(|n| n.parse::<usize>().ok()).filter(|n| *n > 0 && *n <= msgs.len() && !msgs[*n - 1].1);
        match cmd.as_str() {
            "STAT" => {
                let live = msgs.iter().filter(|m| !m.1);
                say!("+OK {} {}", live.clone().count(), live.map(|m| m.0.i("size")).sum::<i64>())
            }
            "LIST" | "UIDL" => {
                let f = |i: usize| if cmd == "LIST" { msgs[i].0.i("size") } else { msgs[i].0.i("id") };
                match (arg.is_empty(), n) {
                    (true, _) => {
                        let mut s = String::from("+OK\r\n");
                        for i in (0..msgs.len()).filter(|i| !msgs[*i].1) {
                            s += &format!("{} {}\r\n", i + 1, f(i));
                        }
                        say!("{s}.")
                    }
                    (_, Some(n)) => say!("+OK {n} {}", f(n - 1)),
                    _ => say!("-ERR No such message"),
                }
            }
            "RETR" | "TOP" => match n.map(|n| std::fs::read(folder(&app, m).join(msgs[n - 1].0.s("file")))) {
                Some(Ok(raw)) => {
                    let max = if cmd == "TOP" { args.next().and_then(|a| a.parse::<usize>().ok()).unwrap_or(0) } else { usize::MAX };
                    let (mut out, mut body, mut sent) = (b"+OK\r\n".to_vec(), false, 0);
                    let text = raw.strip_suffix(b"\n").unwrap_or(&raw);
                    for l in text.split(|b| *b == b'\n') {
                        let l = l.strip_suffix(b"\r").unwrap_or(l);
                        if body {
                            if sent >= max { break }
                            sent += 1;
                        }
                        if l.is_empty() { body = true }
                        if l.starts_with(b".") { out.push(b'.') }
                        out.extend_from_slice(l);
                        out.extend_from_slice(b"\r\n");
                    }
                    out.extend_from_slice(b".\r\n");
                    w.send(&out).await?
                }
                _ => say!("-ERR No such message"),
            },
            "DELE" => match n {
                Some(n) => {
                    msgs[n - 1].1 = true;
                    say!("+OK")
                }
                None => say!("-ERR No such message"),
            },
            "RSET" => {
                msgs.iter_mut().for_each(|m| m.1 = false);
                say!("+OK")
            }
            "NOOP" => say!("+OK"),
            "QUIT" => {
                for (x, _) in msgs.iter().filter(|m| m.1) {
                    remove(&app, m, x);
                }
                say!("+OK Goodbye");
                return Ok(());
            }
            _ => say!("-ERR Not supported"),
        }
    }
}

pub fn remove(app: &S, mailbox: &Value, msg: &Value) {
    let _ = std::fs::remove_file(folder(app, mailbox).join(msg.s("file")));
    let _ = app.db.exec("DELETE FROM mail_messages WHERE id=?", [msg.i("id")]);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn addresses() {
        assert!(valid_address("a.b+c@example.com") && !valid_address("a@b") && !valid_address("a b@example.com") && !valid_address("x"));
        assert_eq!(address("MAIL FROM:<a@b.co> SIZE=5").as_deref(), Some("a@b.co"));
        assert_eq!(address("MAIL FROM:<>").as_deref(), Some(""));
        assert!(address("MAIL FROM a").is_none());
    }
}
