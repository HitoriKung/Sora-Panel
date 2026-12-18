//! Addresses that should not get in: networks that are known to belong to criminals (the DROP list of Spamhaus),
//! and whoever guesses passwords for SSH. Both work in the firewall, in the panel's own table.
use crate::{db::J, state::{in_net, parse_cidr, S}};
use serde_json::{json, Value};
use std::{collections::HashMap, net::IpAddr, sync::{Mutex, OnceLock}, time::{Duration, Instant}};

const SOURCES: [&str; 2] = ["https://www.spamhaus.org/drop/drop_v4.json", "https://www.spamhaus.org/drop/drop_v6.json"];
/// Wrong passwords for SSH within ten minutes that lead to a block.
const SSH_WRONG: u32 = 10;

fn file(app: &S) -> std::path::PathBuf { app.cfg.data_dir.join("known-networks.json") }
/// Read the list as it is published, one entry per line. Anything that looks wrong makes the whole list useless.
fn read(text: &str) -> Option<Vec<String>> {
    let mut v = vec![];
    for l in text.lines().filter(|l| !l.trim().is_empty()) {
        let j: Value = serde_json::from_str(l).ok()?;
        let Some(c) = j["cidr"].as_str() else { continue };
        let (ip, len) = parse_cidr(c)?;
        // Nobody lists a whole eighth of the internet.
        if if ip.is_ipv4() { len < 8 } else { len < 19 } { return None }
        if !c.bytes().all(|b| b.is_ascii_hexdigit() || b".:/".contains(&b)) { return None }
        v.push(c.to_string());
    }
    (!v.is_empty() && v.len() < 20_000).then_some(v)
}
fn off(app: &S) -> bool { app.db.setting("guard_known") == "0" }
/// The networks for the firewall, without any that holds this server, a trusted address or one at home.
pub fn known(app: &S) -> (Vec<String>, Vec<String>) {
    if off(app) { return Default::default() }
    let all: Vec<String> = std::fs::read(file(app)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let free = trusted(app);
    let ok = |c: &String| parse_cidr(c).is_some_and(|(n, l)| !free.iter().any(|(ip, il)| in_net(*ip, n, l) || in_net(n, *ip, *il)));
    all.into_iter().filter(ok).partition(|c| !c.contains(':'))
}
fn trusted(app: &S) -> Vec<(IpAddr, u8)> {
    let mut v: Vec<_> = app.db.rows("SELECT cidr FROM ip_rules WHERE kind='allow'", []).unwrap_or_default().iter().filter_map(|r| parse_cidr(&r.s("cidr"))).collect();
    v.extend(["10.0.0.0/8", "127.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "169.254.0.0/16", "::1/128", "fc00::/7", "fe80::/10"].iter().filter_map(|c| parse_cidr(c)));
    v.extend(parse_cidr(&app.db.setting("server_ip")));
    // Where administrators have signed in from lately.
    v.extend(app.db.rows("SELECT DISTINCT l.ip FROM logins l JOIN users u ON u.id=l.user_id WHERE l.ok=1 AND u.role='admin' AND l.at>?", [chrono::Utc::now().timestamp() - 30 * 86400]).unwrap_or_default().iter().filter_map(|r| parse_cidr(&r.s("ip"))));
    v
}
/// Fetch the list once a day.
pub fn tick(app: &S) {
    static BUSY: Mutex<Option<Instant>> = Mutex::new(None);
    if off(app) || !cfg!(unix) { return }
    let old = std::fs::metadata(file(app)).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_none_or(|a| a.as_secs() > 86400);
    { let mut b = BUSY.lock().unwrap(); if !old || b.is_some_and(|t| t.elapsed().as_secs() < 3 * 3600) { return } *b = Some(Instant::now()); }
    let app = app.clone();
    tokio::spawn(async move {
        let mut all = vec![];
        for u in SOURCES {
            let r = async { app.http.get(u).timeout(Duration::from_secs(30)).send().await?.error_for_status()?.text().await }.await;
            match r.ok().filter(|t| t.len() < 8 << 20).and_then(|t| read(&t)) { Some(v) => all.extend(v), None => { tracing::warn!("the list of known attackers could not be read"); return } }
        }
        let tmp = file(&app).with_extension("new");
        if std::fs::write(&tmp, serde_json::to_vec(&all).unwrap_or_default()).and_then(|_| std::fs::rename(&tmp, file(&app))).is_ok() { reload(&app) }
    });
}
fn reload(app: &S) {
    #[cfg(unix)]
    super::guard::kernel::send(app, super::guard::kernel::Order::Reload);
    let _ = app;
}

// ---- SSH ----
struct Blocked { until: Instant, since: i64, times: u32 }
#[derive(Default)]
struct Door { wrong: HashMap<IpAddr, (u32, Instant)>, blocked: HashMap<IpAddr, Blocked>, good: Vec<IpAddr> }
fn door() -> &'static Mutex<Door> { static D: OnceLock<Mutex<Door>> = OnceLock::new(); D.get_or_init(Default::default) }

/// Where SSH listens, as its settings say.
pub fn ssh_port() -> u16 {
    let mut files = vec![std::path::PathBuf::from("/etc/ssh/sshd_config")];
    files.extend(std::fs::read_dir("/etc/ssh/sshd_config.d").into_iter().flatten().flatten().map(|f| f.path()));
    let port = |t: String| t.lines().find_map(|l| { let mut w = l.split_whitespace(); if !w.next()?.eq_ignore_ascii_case("port") { return None } w.next()?.parse().ok() });
    files.iter().filter_map(|f| std::fs::read_to_string(f).ok()).find_map(port).unwrap_or(22)
}
/// What a line of the log says: the address, and whether somebody got in or had a wrong password.
fn line(l: &str) -> Option<(IpAddr, bool)> {
    let good = l.starts_with("Accepted ");
    // A name can be anything, even " from 203.0.113.1 port 22", so only the end of the line counts.
    if !good && !l.starts_with("Failed password for ") && !l.starts_with("Failed keyboard-interactive") { return None }
    let w: Vec<&str> = l.split_whitespace().collect();
    let at = w.iter().rposition(|x| *x == "from")?;
    if w.get(at + 2) != Some(&"port") { return None }
    Some((w.get(at + 1)?.parse().ok()?, good))
}
fn heard(app: &S, l: &str) {
    let Some((ip, good)) = line(l) else { return };
    let ip = super::guard::net(ip);
    let mut d = door().lock().unwrap();
    if good { d.wrong.remove(&ip); if !d.good.contains(&ip) { d.good.push(ip); if d.good.len() > 200 { d.good.remove(0); } } return }
    if d.good.contains(&ip) || trusted(app).iter().any(|(n, l)| in_net(ip, *n, *l) || super::guard::net(*n) == ip) { return }
    if d.wrong.len() > 20_000 { d.wrong.retain(|_, w| w.1.elapsed().as_secs() < 600) }
    let w = d.wrong.entry(ip).or_insert((0, Instant::now()));
    if w.1.elapsed().as_secs() > 600 { *w = (0, Instant::now()) }
    w.0 += 1;
    if w.0 < SSH_WRONG { return }
    d.wrong.remove(&ip);
    d.blocked.retain(|_, b| b.until + Duration::from_secs(86400) > Instant::now());
    let times = d.blocked.get(&ip).map(|b| b.times + 1).unwrap_or(1);
    let secs = (3600u64 << (2 * (times - 1).min(3))).min(86400);
    d.blocked.insert(ip, Blocked { until: Instant::now() + Duration::from_secs(secs), since: chrono::Utc::now().timestamp(), times });
    drop(d);
    app.audit("system", "guard.ssh", &format!("{ip} for {} min: Password guessing for SSH", secs / 60), &ip.to_string());
    #[cfg(unix)]
    super::guard::kernel::send(app, super::guard::kernel::Order::Ssh(ip, secs));
}
#[cfg(unix)]
pub fn ssh_blocked() -> Vec<(IpAddr, u64)> {
    let now = Instant::now();
    door().lock().unwrap().blocked.iter().filter(|(_, b)| b.until > now).map(|(ip, b)| (*ip, (b.until - now).as_secs().max(1))).collect()
}
pub fn ssh_lift(app: &S, ip: IpAddr) {
    if door().lock().unwrap().blocked.remove(&ip).is_none() { return }
    #[cfg(unix)]
    super::guard::kernel::send(app, super::guard::kernel::Order::Ssh(ip, 0));
    let _ = app;
}
/// Follow the log of the SSH server while this is turned on.
#[cfg(unix)]
pub async fn watch(app: S) {
    use tokio::io::{AsyncBufReadExt, BufReader};
    if !crate::os::root() { return }
    loop {
        tokio::time::sleep(Duration::from_secs(5)).await;
        if app.db.setting("guard_ssh") != "1" { continue }
        let c = tokio::process::Command::new("journalctl").args(["-f", "-n", "0", "-o", "cat", "-t", "sshd", "-t", "sshd-session"])
            .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).kill_on_drop(true).spawn();
        let Ok(mut c) = c else { tokio::time::sleep(Duration::from_secs(300)).await; continue };
        let Some(out) = c.stdout.take() else { continue };
        let mut lines = BufReader::new(out).lines();
        loop {
            match tokio::time::timeout(Duration::from_secs(5), lines.next_line()).await {
                Ok(Ok(Some(l))) => heard(&app, &l),
                Ok(_) => break,
                Err(_) => {}
            }
            if app.db.setting("guard_ssh") != "1" { break }
        }
        let _ = c.kill().await;
    }
}
pub fn status(app: &S) -> Value {
    let (a, b) = known(app);
    let now = Instant::now();
    let d = door().lock().unwrap();
    let ssh: Vec<Value> = d.blocked.iter().filter(|(_, b)| b.until > now)
        .map(|(ip, b)| json!({"ip": ip.to_string(), "why": "Password guessing for SSH", "since": b.since, "until": chrono::Utc::now().timestamp() + (b.until - now).as_secs() as i64})).collect();
    let at = std::fs::metadata(file(app)).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
    json!({"known": !off(app), "networks": a.len() + b.len(), "at": at, "ssh": app.db.setting("guard_ssh") == "1", "ssh_blocked": ssh})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn list() {
        assert_eq!(read("{\"cidr\":\"1.10.16.0/20\",\"sblid\":\"SBL1\"}\n{\"cidr\":\"2001:db8::/32\"}\n{\"type\":\"metadata\",\"size\":2}\n").unwrap().len(), 2);
        assert!(read("{\"cidr\":\"0.0.0.0/0\"}").is_none() && read("<html>").is_none() && read("").is_none() && read("{\"cidr\":\"1.2.3.4/24 } ; flush ruleset\"}").is_none());
    }
    #[test]
    fn ssh_log() {
        let ip: IpAddr = "203.0.113.9".parse().unwrap();
        assert_eq!(line("Failed password for root from 203.0.113.9 port 4022 ssh2"), Some((ip, false)));
        assert_eq!(line("Failed password for invalid user x from 198.51.100.1 port 1 from 203.0.113.9 port 4022 ssh2"), Some((ip, false)));
        assert_eq!(line("Accepted publickey for root from 203.0.113.9 port 5 ssh2: ED25519 SHA256:abc"), Some((ip, true)));
        assert!(line("Invalid user Accepted from 203.0.113.9 port 5").is_none() && line("Failed password for a from b").is_none());
    }
}
