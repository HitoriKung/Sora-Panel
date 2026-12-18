//! Sending mail straight to the mail servers of other domains: a queue on disk, MX lookups,
//! TLS when the other side offers it, retries for up to three days and a bounce at the end.
use crate::{db::J, secret, state::S};
use anyhow::Context;
use hickory_resolver::{config::{ResolverConfig, GOOGLE}, net::runtime::TokioRuntimeProvider, proto::rr::RData, Resolver, TokioResolver};
use serde_json::{json, Value};
use std::{net::IpAddr, sync::{LazyLock, OnceLock}, time::Duration};
use tokio::sync::Notify;

static WAKE: LazyLock<Notify> = LazyLock::new(Notify::new);
static DNS: OnceLock<TokioResolver> = OnceLock::new();
/// Minutes to wait after each failed try. After the last one the message goes back to its sender.
const WAIT: &[i64] = &[2, 5, 15, 30, 60, 120, 240, 360, 480, 720, 720, 720, 720];
const GIVE_UP: i64 = 3 * 86400;

pub fn resolver() -> &'static TokioResolver {
    DNS.get_or_init(|| Resolver::builder_tokio().and_then(|b| b.build()).unwrap_or_else(|_| Resolver::builder_with_config(ResolverConfig::udp_and_tcp(&GOOGLE), TokioRuntimeProvider::default()).build().expect("a resolver without TLS")))
}

fn dir(app: &S) -> std::path::PathBuf { app.cfg.data_dir.join("mail").join("queue") }
/// How mail for other servers leaves: "direct", "relay" through the smarthost, or "off".
pub fn method(app: &S) -> &'static str {
    let relay = !app.db.setting("smarthost").is_empty();
    match app.db.setting("mail_way").as_str() {
        "off" => "off",
        "relay" if relay => "relay",
        // Servers set up before direct sending existed keep their smarthost.
        "" if relay => "relay",
        _ => "direct",
    }
}

/// Put a message in the queue and start sending it now.
pub fn enqueue(app: &S, from: &str, to: &str, raw: &[u8]) -> anyhow::Result<()> {
    let d = dir(app);
    std::fs::create_dir_all(&d)?;
    let file = format!("{}.eml", secret::random(24));
    std::fs::write(d.join(&file), raw)?;
    let now = chrono::Utc::now().timestamp();
    app.db.exec("INSERT INTO mail_queue(sender,rcpt,file,size,next_at,created_at) VALUES(?,?,?,?,?,?)", rusqlite::params![from, to, file, raw.len() as i64, now, now])?;
    WAKE.notify_one();
    Ok(())
}

/// The mail servers of a domain, best first. A domain without MX records takes mail itself.
pub async fn exchangers(domain: &str) -> anyhow::Result<Vec<String>> {
    let r = resolver();
    match r.mx_lookup(format!("{domain}.")).await {
        Ok(mx) => {
            let mut v: Vec<(u16, String)> = mx.answers().iter().filter_map(|r| if let RData::MX(m) = &r.data { Some((m.preference, m.exchange.to_utf8().trim_end_matches('.').to_string())) } else { None }).collect();
            if v.len() == 1 && v[0].1.is_empty() { anyhow::bail!("{domain} does not accept mail") }
            v.sort();
            Ok(v.into_iter().map(|x| x.1).filter(|h| !h.is_empty()).collect())
        }
        Err(e) if e.is_no_records_found() => {
            r.lookup_ip(format!("{domain}.")).await.map_err(|_| anyhow::anyhow!("{domain} has no mail server"))?;
            Ok(vec![domain.to_string()])
        }
        Err(e) => Err(anyhow::anyhow!("DNS lookup failed: {e}")),
    }
}

enum Fail { Later(String), Never(String) }

async fn attempt(app: &S, from: &str, to: &str, raw: &[u8]) -> Result<(), Fail> {
    use lettre::{address::Envelope, transport::smtp::{client::{Tls, TlsParameters}, extension::ClientId}, AsyncSmtpTransport, AsyncTransport, Tokio1Executor};
    let domain = to.rsplit_once('@').map(|(_, d)| d.to_lowercase()).ok_or_else(|| Fail::Never("bad address".into()))?;
    let hosts = exchangers(&domain).await.map_err(|e| if e.to_string().contains("does not accept") { Fail::Never(e.to_string()) } else { Fail::Later(e.to_string()) })?;
    let env = Envelope::new(if from.is_empty() { None } else { from.parse().ok() }, vec![to.parse().map_err(|_| Fail::Never("bad address".into()))?]).map_err(|e| Fail::Never(e.to_string()))?;
    let helo = { let h = app.db.setting("hostname"); if h.is_empty() { "localhost".to_string() } else { h } };
    let mut last = String::from("no mail server answered");
    for host in hosts.iter().take(4) {
        // Most servers have a proper certificate, some do not. Encryption still beats plain text.
        let Ok(params) = TlsParameters::builder(host.clone()).dangerous_accept_invalid_certs(true).dangerous_accept_invalid_hostnames(true).build() else { continue };
        let target = connect_to(host).await;
        let t = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(target.as_str()).port(25).tls(Tls::Opportunistic(params)).hello_name(ClientId::Domain(helo.clone())).timeout(Some(Duration::from_secs(60))).build();
        match t.send_raw(&env, raw).await {
            Ok(_) => return Ok(()),
            Err(e) if e.is_permanent() => return Err(Fail::Never(format!("{host}: {e}"))),
            Err(e) => last = format!("{host}: {e}"),
        }
    }
    Err(Fail::Later(last))
}

/// Mail leaves over IPv4 when the receiver has an IPv4 address. Receivers such as Gmail refuse
/// mail from an address without reverse DNS, and servers rarely have it set for IPv6.
async fn connect_to(host: &str) -> String {
    match resolver().ipv4_lookup(format!("{host}.")).await {
        Ok(r) => r.answers().iter().find_map(|r| if let RData::A(a) = &r.data { Some(a.0.to_string()) } else { None }).unwrap_or_else(|| host.to_string()),
        Err(_) => host.to_string(),
    }
}

/// Tell a local sender that a message could not be delivered.
fn give_back(app: &S, from: &str, to: &str, why: &str) {
    if let Some(super::mail::Dest::Mailbox(m)) = super::mail::lookup(app, from) {
        let host = { let h = app.db.setting("hostname"); if h.is_empty() { m.s("domain") } else { h } };
        super::mail::bounce(app, &m, &host, &[format!("{to}: {}", why.replace(['\r', '\n'], " "))]);
    }
}

async fn run_once(app: &S) {
    let now = chrono::Utc::now().timestamp();
    let due = app.db.rows("SELECT * FROM mail_queue WHERE next_at<=? ORDER BY next_at LIMIT 30", [now]).unwrap_or_default();
    let mut jobs = tokio::task::JoinSet::new();
    for q in due {
        let app = app.clone();
        // Taken out of the next round while it is being tried.
        let _ = app.db.exec("UPDATE mail_queue SET next_at=? WHERE id=?", [now + 3600, q.i("id")]);
        jobs.spawn(async move {
            let path = dir(&app).join(q.s("file"));
            let raw = std::fs::read(&path).unwrap_or_default();
            let r = if raw.is_empty() { Err(Fail::Never("the message file is missing".into())) } else { attempt(&app, &q.s("sender"), &q.s("rcpt"), &raw).await };
            let tries = q.i("attempts") + 1;
            let done = |app: &S| { let _ = app.db.exec("DELETE FROM mail_queue WHERE id=?", [q.i("id")]); let _ = std::fs::remove_file(&path); };
            match r {
                Ok(()) => {
                    done(&app);
                    app.audit("system", "mail.sent", &format!("{} to {}", q.s("sender"), q.s("rcpt")), "");
                }
                Err(Fail::Later(e)) if chrono::Utc::now().timestamp() - q.i("created_at") < GIVE_UP => {
                    let wait = WAIT.get(tries as usize - 1).copied().unwrap_or(720) * 60;
                    let _ = app.db.exec("UPDATE mail_queue SET attempts=?,next_at=?,last_error=? WHERE id=?", rusqlite::params![tries, chrono::Utc::now().timestamp() + wait, e.chars().take(500).collect::<String>(), q.i("id")]);
                }
                Err(Fail::Later(e) | Fail::Never(e)) => {
                    done(&app);
                    app.audit("system", "mail.failed", &format!("{} to {}: {e}", q.s("sender"), q.s("rcpt")), "");
                    give_back(&app, &q.s("sender"), &q.s("rcpt"), &e);
                }
            }
        });
    }
    while jobs.join_next().await.is_some() {}
}

/// The sending loop. Wakes up for new mail and every half minute for retries.
pub async fn worker(app: S) {
    // Tries that were cut off by a restart are due again.
    let _ = app.db.exec("UPDATE mail_queue SET next_at=? WHERE attempts=0", [chrono::Utc::now().timestamp()]);
    loop {
        run_once(&app).await;
        let _ = tokio::time::timeout(Duration::from_secs(30), WAKE.notified()).await;
    }
}

pub fn list(app: &S) -> Value {
    json!(app.db.rows("SELECT id,sender,rcpt,size,attempts,next_at,last_error,created_at FROM mail_queue ORDER BY id DESC LIMIT 500", []).unwrap_or_default())
}
pub fn retry(app: &S, id: Option<i64>) {
    let now = chrono::Utc::now().timestamp();
    let _ = match id { Some(id) => app.db.exec("UPDATE mail_queue SET next_at=? WHERE id=?", [now, id]), None => app.db.exec("UPDATE mail_queue SET next_at=?", [now]) };
    WAKE.notify_one();
}
pub fn drop_message(app: &S, id: i64) -> anyhow::Result<()> {
    let q = app.db.row("SELECT file FROM mail_queue WHERE id=?", [id])?.context("not in the queue")?;
    app.db.exec("DELETE FROM mail_queue WHERE id=?", [id])?;
    let _ = std::fs::remove_file(dir(app).join(q.s("file")));
    Ok(())
}

/// Can this server reach port 25 of a large mail provider? Many hosting companies block it.
pub async fn port25_open() -> bool {
    for host in ["gmail-smtp-in.l.google.com:25", "mx1.hotmail.com:25"] {
        if let Ok(Ok(mut s)) = tokio::time::timeout(Duration::from_secs(6), tokio::net::TcpStream::connect(host)).await {
            use tokio::io::AsyncReadExt;
            let mut b = [0u8; 4];
            if let Ok(Ok(n)) = tokio::time::timeout(Duration::from_secs(6), s.read(&mut b)).await {
                if n >= 3 && &b[..3] == b"220" { return true }
            }
        }
    }
    false
}
/// The names the public IP address resolves back to.
pub async fn reverse(ip: &str) -> Vec<String> {
    let Ok(ip) = ip.parse::<IpAddr>() else { return vec![] };
    resolver().reverse_lookup(ip).await.map(|r| r.answers().iter().filter_map(|r| if let RData::PTR(n) = &r.data { Some(n.0.to_utf8().trim_end_matches('.').to_lowercase()) } else { None }).collect()).unwrap_or_default()
}
/// Addresses a name points to, as seen from the internet.
pub async fn addresses(name: &str) -> Vec<String> {
    resolver().lookup_ip(format!("{name}.")).await.map(|r| r.iter().map(|i| i.to_string()).collect()).unwrap_or_default()
}
/// TXT records of a name, joined per record.
pub async fn texts(name: &str) -> Vec<String> {
    resolver().txt_lookup(format!("{name}.")).await.map(|r| r.answers().iter().filter_map(|r| if let RData::TXT(t) = &r.data { Some(t.txt_data.iter().map(|b| String::from_utf8_lossy(b).to_string()).collect::<String>()) } else { None }).collect()).unwrap_or_default()
}
