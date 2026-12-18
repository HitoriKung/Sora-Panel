//! Protection against floods and password guessing. Every visitor address has a share of connections
//! and requests; whoever keeps asking for far more, or keeps guessing passwords, is blocked for a while.
//! On Linux the kernel then drops the packets, so a blocked address costs next to nothing.
use crate::{db::J, state::{in_net, parse_cidr, S}};
use serde_json::{json, Value};
use std::{collections::HashMap, net::{IpAddr, Ipv6Addr}, sync::{Mutex, RwLock}, time::{Duration, Instant}};

/// Connections one address may hold open at websites, the panel, phpMyAdmin and webmail together.
pub const CONNS: i64 = 150;
/// Requests per second one address may keep up. Ten times as many may come at once.
pub const RATE: i64 = 80;
/// Pages made by PHP or a program that one address may wait for at the same time.
const HEAVY: u32 = 24;
/// Refused requests and connections within a minute that lead to a block.
const REFUSED: u32 = 400;
/// Wrong passwords within 15 minutes, at any door of the server, that lead to a block.
const WRONG: u32 = 30;
/// Attacks on websites within ten minutes that lead to a block.
const ATTACKS: u32 = 12;
/// Many visitors share these addresses, so they get much more and are never blocked.
const SHARED: &[&str] = &[
    "173.245.48.0/20", "103.21.244.0/22", "103.22.200.0/22", "103.31.4.0/22", "141.101.64.0/18", "108.162.192.0/18", "190.93.240.0/20", "188.114.96.0/20",
    "197.234.240.0/22", "198.41.128.0/17", "162.158.0.0/15", "104.16.0.0/13", "104.24.0.0/14", "172.64.0.0/13", "131.0.72.0/22",
    "2400:cb00::/32", "2606:4700::/32", "2803:f800::/32", "2405:b500::/32", "2405:8100::/32", "2a06:98c0::/29", "2c0f:f248::/32",
];

#[derive(Default)]
pub struct Guard { who: Mutex<HashMap<IpAddr, Source>>, blocks: RwLock<HashMap<IpAddr, Block>>, rules: RwLock<Rules> }
struct Rules { on: bool, conns: u32, rate: f32, free: Vec<(IpAddr, u8)>, shared: Vec<(IpAddr, u8)> }
impl Default for Rules {
    fn default() -> Self { Rules { on: true, conns: CONNS as u32, rate: RATE as f32, free: vec![], shared: SHARED.iter().filter_map(|c| parse_cidr(c)).collect() } }
}
struct Source { open: u32, heavy: u32, left: f32, mail: f32, dns: f32, at: Instant, refused: (u32, Instant), wrong: (u32, Instant), attacks: (u32, Instant) }
#[derive(Clone)]
struct Block { until: Instant, times: u32, why: &'static str, since: i64 }

/// The address that counts: a whole /64 for IPv6, because one visitor owns all of it.
pub fn net(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(a) => IpAddr::V6(Ipv6Addr::from(u128::from(a) >> 64 << 64)),
        a => a,
    }
}
/// The same for an address that is written down already.
pub fn net_of(ip: &str) -> String { ip.parse().map(|i| net(i).to_string()).unwrap_or_else(|_| ip.into()) }
/// The server talking to itself. Customers' programs could use the other addresses of 127.0.0.0/8.
fn own(ip: IpAddr) -> bool { ip == IpAddr::from([127, 0, 0, 1]) || ip == IpAddr::V6(Ipv6Addr::LOCALHOST) }

/// How much more than one visitor an address may have. None: no limits at all.
fn share(r: &Rules, ip: IpAddr) -> Option<f32> {
    if !r.on || own(ip) || r.free.iter().any(|(n, l)| in_net(ip, *n, *l)) { return None }
    Some(if r.shared.iter().any(|(n, l)| in_net(ip, *n, *l)) { 25.0 } else { 1.0 })
}

/// An open connection or a running page. Gives its place back when dropped.
pub struct Place { app: S, ip: IpAddr, heavy: bool }
impl Drop for Place {
    fn drop(&mut self) {
        let mut m = self.app.guard.who.lock().unwrap();
        if let Some(s) = m.get_mut(&self.ip) { let n = if self.heavy { &mut s.heavy } else { &mut s.open }; *n = n.saturating_sub(1); }
    }
}

impl Guard {
    fn with<T>(&self, ip: IpAddr, rate: f32, f: impl FnOnce(&mut Source) -> T) -> T {
        let mut m = self.who.lock().unwrap();
        let now = Instant::now();
        // Whoever was quiet for a while has all of its share back, so there is nothing to remember.
        if m.len() >= 50_000 && !m.contains_key(&ip) { m.retain(|_, s| s.open + s.heavy > 0 || s.at.elapsed().as_secs() < 20); }
        let s = m.entry(ip).or_insert(Source { open: 0, heavy: 0, left: rate * 10.0, mail: 60.0, dns: 60.0, at: now, refused: (0, now), wrong: (0, now), attacks: (0, now) });
        let gone = now.duration_since(s.at).as_secs_f32();
        s.left = (s.left + gone * rate).min(rate * 10.0);
        s.mail = (s.mail + gone).min(60.0);
        s.dns = (s.dns + gone * 30.0).min(60.0);
        s.at = now;
        f(s)
    }
    pub fn blocked(&self, ip: IpAddr) -> bool {
        let m = self.blocks.read().unwrap();
        !m.is_empty() && m.get(&net(ip)).is_some_and(|b| b.until > Instant::now())
    }
    pub fn reload(&self, app: &S) {
        let n = |k: &str, d: i64| app.db.setting(k).parse::<i64>().unwrap_or(d);
        let mut free: Vec<_> = app.db.rows("SELECT cidr FROM ip_rules WHERE kind='allow'", []).unwrap_or_default().iter().filter_map(|r| parse_cidr(&r.s("cidr"))).collect();
        // Websites and checks on this server reach each other by its public address.
        free.extend(parse_cidr(&app.db.setting("server_ip")));
        let r = Rules { on: app.db.setting("guard") != "off", conns: n("guard_conns", CONNS).clamp(20, 5000) as u32, rate: n("guard_rate", RATE).clamp(10, 5000) as f32, free, ..Default::default() };
        let gone: Vec<IpAddr> = self.blocks.read().unwrap().keys().filter(|ip| share(&r, **ip).is_none()).copied().collect();
        *self.rules.write().unwrap() = r;
        for ip in gone { lift(app, ip) }
    }
}

/// A place for a new connection of a visitor, unless it holds too many already.
pub fn enter(app: &S, ip: IpAddr) -> Result<Option<Place>, ()> { seat(app, ip, false) }
/// A place for a page that takes real work. A page may ask for dozens of things at once, so the rest waits in line.
pub async fn busy(app: &S, ip: IpAddr) -> Result<Option<Place>, ()> {
    for _ in 0..400 {
        if let Ok(p) = seat(app, ip, true) { return Ok(p) }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Err(())
}
fn seat(app: &S, ip: IpAddr, heavy: bool) -> Result<Option<Place>, ()> {
    let (more, conns, rate) = { let r = app.guard.rules.read().unwrap(); let Some(m) = share(&r, ip.to_canonical()) else { return Ok(None) }; (m, r.conns, r.rate) };
    let ip = net(ip);
    let most = if heavy { HEAVY } else { conns } as f32 * more;
    let ok = app.guard.with(ip, rate * more, |s| {
        let n = if heavy { &mut s.heavy } else { &mut s.open };
        if *n as f32 >= most { return false }
        *n += 1;
        true
    });
    if ok { return Ok(Some(Place { app: app.clone(), ip, heavy })) }
    if !heavy { refused(app, ip, more) }
    Err(())
}
/// May this visitor make one more request now?
pub fn request(app: &S, ip: IpAddr) -> bool {
    let (more, rate) = { let r = app.guard.rules.read().unwrap(); let Some(m) = share(&r, ip.to_canonical()) else { return true }; (m, r.rate) };
    let ip = net(ip);
    let ok = app.guard.with(ip, rate * more, |s| { let ok = s.left >= 1.0; if ok { s.left -= 1.0 } ok });
    if !ok { refused(app, ip, more) }
    ok
}
/// May this address open one more connection to mail or FTP? Sixty at once, then one per second.
pub fn knock(app: &S, ip: IpAddr) -> bool {
    let (more, rate) = { let r = app.guard.rules.read().unwrap(); let Some(m) = share(&r, ip.to_canonical()) else { return true }; (m, r.rate) };
    let ip = net(ip);
    let ok = app.guard.with(ip, rate * more, |s| { let ok = s.mail >= 1.0; if ok { s.mail -= 1.0 } ok });
    if !ok { refused(app, ip, more) }
    ok
}
/// Answers over UDP are limited per network: the sender's address may be forged, and then the answers
/// would be the attack. Never blocks anybody for the same reason.
pub fn dns(app: &S, ip: IpAddr) -> bool {
    let rate = { let r = app.guard.rules.read().unwrap(); if share(&r, ip.to_canonical()).is_none() { return true } r.rate };
    let ip = match net(ip) { IpAddr::V4(a) => { let o = a.octets(); IpAddr::from([o[0], o[1], o[2], 0]) } a => a };
    app.guard.with(ip, rate, |s| { let ok = s.dns >= 1.0; if ok { s.dns -= 1.0 } ok })
}
fn refused(app: &S, ip: IpAddr, more: f32) {
    let n = app.guard.who.lock().unwrap().get_mut(&ip).map(|s| { if s.refused.1.elapsed().as_secs() > 60 { s.refused = (0, Instant::now()) } s.refused.0 += 1; s.refused.0 }).unwrap_or(0);
    if n >= REFUSED && more == 1.0 { block(app, ip, "Too many requests", 600) }
}
/// A wrong password, at the panel, FTP, mail or a protected folder.
pub fn wrong(app: &S, ip: &str) {
    let Ok(ip) = ip.parse::<IpAddr>() else { return };
    let more = { let r = app.guard.rules.read().unwrap(); let Some(m) = share(&r, ip.to_canonical()) else { return }; m };
    let ip = net(ip);
    let mut m = app.guard.who.lock().unwrap();
    let now = Instant::now();
    let Some(s) = m.get_mut(&ip) else { drop(m); app.guard.with(ip, 1.0, |s| s.wrong = (1, now)); return };
    if s.wrong.1.elapsed().as_secs() > 900 { s.wrong = (0, now) }
    s.wrong.0 += 1;
    let n = s.wrong.0;
    drop(m);
    if n >= WRONG && more == 1.0 { block(app, ip, "Too many wrong passwords", 3600) }
}

/// An attack that was stopped at a website. Whoever goes on trying is kept away from the whole server.
pub fn attack(app: &S, ip: IpAddr) {
    let more = { let r = app.guard.rules.read().unwrap(); let Some(m) = share(&r, ip.to_canonical()) else { return }; m };
    let ip = net(ip);
    let n = app.guard.with(ip, 1.0, |s| { if s.attacks.1.elapsed().as_secs() > 600 { s.attacks = (0, Instant::now()) } s.attacks.0 += 1; s.attacks.0 });
    if n >= ATTACKS && more == 1.0 { block(app, ip, "Attacks on websites", 3600) }
}

/// Block an address: the first time briefly, up to a day when it comes back.
fn block(app: &S, ip: IpAddr, why: &'static str, secs: u64) {
    let long = {
        let mut m = app.guard.blocks.write().unwrap();
        let now = Instant::now();
        if m.get(&ip).is_some_and(|b| b.until > now) { return }
        // Remembered for a day after it ended. A flood from everywhere must not fill the memory.
        m.retain(|_, b| b.until + Duration::from_secs(86400) > now);
        if m.len() >= 50_000 { m.retain(|_, b| b.until > now) }
        let times = m.get(&ip).map(|b| b.times).unwrap_or(0);
        let long = (secs << (2 * times.min(6))).min(86400);
        m.insert(ip, Block { until: now + Duration::from_secs(long), times: times + 1, why, since: chrono::Utc::now().timestamp() });
        long
    };
    if let Some(s) = app.guard.who.lock().unwrap().get_mut(&ip) { s.refused.0 = 0; s.wrong.0 = 0; s.attacks.0 = 0; }
    app.audit("system", "guard.block", &format!("{ip} for {} min: {why}", long / 60), &ip.to_string());
    #[cfg(unix)]
    kernel::send(app, kernel::Order::Block(ip, long));
}
/// End a block by hand.
pub fn lift(app: &S, ip: IpAddr) {
    let ip = net(ip);
    app.guard.blocks.write().unwrap().remove(&ip);
    super::lists::ssh_lift(app, ip);
    #[cfg(unix)]
    kernel::send(app, kernel::Order::Free(ip));
}
/// The firewall learns of a new or removed application.
pub fn reload(_app: &S) {
    #[cfg(unix)]
    kernel::send(_app, kernel::Order::Reload);
}
pub fn status(app: &S) -> Value {
    let now = Instant::now();
    let mut v: Vec<Value> = app.guard.blocks.read().unwrap().iter().filter(|(_, b)| b.until > now)
        .map(|(ip, b)| json!({"ip": ip.to_string(), "why": b.why, "since": b.since, "until": chrono::Utc::now().timestamp() + (b.until - now).as_secs() as i64})).collect();
    v.sort_by_key(|b| std::cmp::Reverse(b.i("since")));
    let total = v.len();
    v.truncate(500);
    let r = app.guard.rules.read().unwrap();
    #[cfg(unix)]
    let wall = kernel::ready();
    #[cfg(windows)]
    let wall = false;
    json!({"on": r.on, "conns": r.conns, "rate": r.rate as i64, "blocked": v, "total": total, "firewall": wall, "rooms": crate::jail::level() > 0, "lists": super::lists::status(app)})
}

/// The firewall of Linux (nftables), in a table of the panel's own. Rules of others stay as they are.
#[cfg(unix)]
pub mod kernel {
    use super::*;
    use std::sync::{atomic::{AtomicBool, Ordering}, OnceLock};
    use tokio::sync::mpsc;

    pub enum Order { Block(IpAddr, u64), Free(IpAddr), Ssh(IpAddr, u64), Reload }
    static QUEUE: OnceLock<mpsc::Sender<Order>> = OnceLock::new();
    static READY: AtomicBool = AtomicBool::new(false);
    pub fn ready() -> bool { READY.load(Ordering::Relaxed) }
    pub fn send(_: &S, o: Order) { if let Some(q) = QUEUE.get() { let _ = q.try_send(o); } }
    fn table(app: &S) -> String { format!("sorapanel_{}", app.cfg.panel_port) }

    pub fn rules(app: &S) -> String {
        let c = &app.cfg;
        let ports: Vec<String> = [c.panel_port, c.http_port, c.https_port, c.ftp_port, c.smtp_port, c.submission_port, c.smtps_port, c.pop3_port, c.pop3s_port, c.imap_port, c.imaps_port, c.pma_port, c.webmail_port, c.dns_port]
            .iter().filter(|p| **p != 0 && **p != 22).collect::<std::collections::BTreeSet<_>>().into_iter().map(|p| p.to_string()).collect();
        let (t, ports, dns) = (table(app), ports.join(","), c.dns_port);
        // Programs of customers are reached through their domain, never directly from outside. And mail
        // leaves through the panel, where the limits for spam are, not straight from a customer's script.
        let (known4, known6) = super::super::lists::known(app);
        let set = |v: &[String]| if v.is_empty() { String::new() } else { format!(" elements = {{ {} }}", v.join(",")) };
        // Programs listen on this server only, and each one answers to its own account alone.
        let mine = set(&app.db.rows("SELECT user_id,port FROM apps", []).unwrap_or_default().iter().map(|a| format!("{} . {}", 70_000 + a.i("user_id"), a.i("port"))).collect::<Vec<_>>());
        let (known4, known6, ssh) = (set(&known4), set(&known6), super::super::lists::ssh_port());
        format!("add table inet {t}; delete table inet {t}; table inet {t} {{
 set out4 {{ type ipv4_addr; size 65535; flags timeout; }}
 set out6 {{ type ipv6_addr; size 65535; flags interval,timeout; }}
 set new4 {{ type ipv4_addr; size 65535; flags dynamic,timeout; timeout 10s; }}
 set new6 {{ type ipv6_addr; size 65535; flags dynamic,timeout; timeout 10s; }}
 set bad4 {{ type ipv4_addr; flags interval; auto-merge;{known4} }}
 set bad6 {{ type ipv6_addr; flags interval; auto-merge;{known6} }}
 set ssh4 {{ type ipv4_addr; size 65535; flags timeout; }}
 set ssh6 {{ type ipv6_addr; size 65535; flags interval,timeout; }}
 set mine {{ type uid . inet_service;{mine} }}
 chain input {{ type filter hook input priority -5; policy accept;
  iifname \"lo\" accept
  tcp dport {{ {ports} }} ip saddr @out4 drop
  tcp dport {{ {ports} }} ip6 saddr @out6 drop
  tcp dport {{ {ports} }} ip saddr @bad4 drop
  tcp dport {{ {ports} }} ip6 saddr @bad6 drop
  tcp dport {ssh} tcp flags & (syn|ack) == syn ip saddr @ssh4 drop
  tcp dport {ssh} tcp flags & (syn|ack) == syn ip6 saddr @ssh6 drop
  udp dport {dns} ip saddr @out4 drop
  udp dport {dns} ip6 saddr @out6 drop
  tcp dport {{ {ports} }} tcp flags & (syn|ack) == syn add @new4 {{ ip saddr limit rate over 100/second burst 400 packets }} drop
  tcp dport {{ {ports} }} tcp flags & (syn|ack) == syn add @new6 {{ ip6 saddr & ffff:ffff:ffff:ffff:: limit rate over 100/second burst 400 packets }} drop
  tcp dport 20001-29999 tcp flags & (syn|ack) == syn drop
 }}
 chain output {{ type filter hook output priority 0; policy accept;
  oifname \"lo\" meta skuid . tcp dport @mine accept
  oifname \"lo\" meta skuid 70000-99999 tcp dport 20001-29999 tcp flags & (syn|ack) == syn reject with tcp reset
  oifname \"lo\" accept
  meta skuid 70000-99999 ip daddr 169.254.0.0/16 reject
  tcp dport 25 meta skuid 70000-99999 reject with tcp reset
 }}
}}")
    }
    async fn nft(script: &str) -> anyhow::Result<()> {
        let o = tokio::time::timeout(Duration::from_secs(20), crate::os::outside("nft", &[script]).output()).await??;
        anyhow::ensure!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr).trim().chars().take(300).collect::<String>());
        Ok(())
    }
    async fn apply(app: &S) {
        if app.db.setting("guard") == "off" { remove(app).await; return }
        match nft(&rules(app)).await {
            Ok(()) => {
                READY.store(true, Ordering::Relaxed);
                let now = Instant::now();
                let left: Vec<_> = app.guard.blocks.read().unwrap().iter().filter(|(_, b)| b.until > now).map(|(ip, b)| (*ip, (b.until - now).as_secs())).collect();
                for (ip, s) in left { let _ = element(app, "add", false, ip, Some(s)).await; }
                for (ip, s) in super::super::lists::ssh_blocked() { let _ = element(app, "add", true, ip, Some(s)).await; }
            }
            Err(e) => { READY.store(false, Ordering::Relaxed); tracing::warn!("the firewall is not used: {e:#}") }
        }
    }
    async fn element(app: &S, what: &str, door: bool, ip: IpAddr, secs: Option<u64>) -> anyhow::Result<()> {
        let (set, ip) = match ip { IpAddr::V4(a) => (if door { "ssh4" } else { "out4" }, a.to_string()), IpAddr::V6(a) => (if door { "ssh6" } else { "out6" }, format!("{a}/64")) };
        let life = secs.map(|s| format!(" timeout {}s", s.max(1))).unwrap_or_default();
        nft(&format!("{what} element inet {} {set} {{ {ip}{life} }}", table(app))).await
    }
    /// One change after the other, so a flood never starts many programs at once.
    pub async fn run(app: S) {
        if !crate::os::root() || crate::os::has("nft").is_none() { return }
        let (tx, mut rx) = mpsc::channel(2000);
        if QUEUE.set(tx).is_err() { return }
        apply(&app).await;
        while let Some(o) = rx.recv().await {
            let r = match o {
                Order::Reload => { apply(&app).await; Ok(()) }
                _ if !ready() => Ok(()),
                Order::Block(ip, s) => element(&app, "add", false, ip, Some(s)).await,
                Order::Ssh(ip, 0) => { let _ = element(&app, "delete", true, ip, None).await; Ok(()) }
                Order::Ssh(ip, s) => element(&app, "add", true, ip, Some(s)).await,
                Order::Free(ip) => { let _ = element(&app, "delete", false, ip, None).await; Ok(()) }
            };
            if let Err(e) = r { tracing::warn!("firewall: {e:#}") }
        }
    }
    pub async fn remove(app: &S) {
        if READY.swap(false, Ordering::Relaxed) { let t = table(app); let _ = nft(&format!("delete table inet {t}")).await; }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn networks() {
        assert_eq!(net_of("2001:db8:1:2:aaaa::1"), "2001:db8:1:2::");
        assert_eq!(net_of("::ffff:203.0.113.7"), "203.0.113.7");
        let r = Rules::default();
        assert_eq!(share(&r, "203.0.113.7".parse().unwrap()), Some(1.0));
        assert_eq!(share(&r, "104.16.1.1".parse().unwrap()), Some(25.0));
        assert!(share(&r, "127.0.0.1".parse().unwrap()).is_none() && share(&r, "127.0.0.2".parse().unwrap()).is_some());
    }
    #[test]
    fn shares() {
        let g = Guard::default();
        let ip = "203.0.113.7".parse().unwrap();
        let take = |s: &mut Source| { let ok = s.left >= 1.0; if ok { s.left -= 1.0 } ok };
        assert_eq!((0..1000).filter(|_| g.with(ip, 20.0, take)).count() / 10, 20, "ten seconds' worth at once");
        assert!(!g.blocked(ip));
    }
}
