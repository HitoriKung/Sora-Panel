use crate::{config::Config, db::Db, secret::Vault, services};
use serde_json::{json, Value};
use std::{collections::{HashMap, VecDeque}, net::IpAddr, sync::{Arc, Mutex, RwLock}, time::Instant};

pub type S = Arc<App>;

pub struct App {
    pub cfg: Config,
    pub db: Db,
    pub vault: Vault,
    pub http: reqwest::Client,
    pub sites: RwLock<HashMap<String, Arc<services::web::Site>>>,
    pub denied: RwLock<Vec<(IpAddr, u8)>>,
    pub guard: services::guard::Guard,
    pub certs: Arc<services::tls::Certs>,
    pub acme: RwLock<HashMap<String, String>>,
    pub php: services::php::Pools,
    pub services: services::Manager,
    pub apps: services::apps::Apps,
    /// Recipients outside this server per mailbox, for the hourly limit.
    pub mail_sent: Mutex<HashMap<i64, (Instant, usize)>>,
    /// Addresses that show the panel itself, with the account whose brand they carry.
    pub brands: RwLock<HashMap<String, i64>>,
    pub panel: std::sync::OnceLock<axum::Router>,
    pub drive_token: Mutex<Option<(String, Instant)>>,
    pub drive_turn: tokio::sync::Mutex<()>,
    /// Sign-ins of an AI that wait for their program to fetch the key.
    pub ai_codes: Mutex<HashMap<String, (Instant, Value)>>,
    /// Requests per API token in the current minute.
    pub api_calls: Mutex<HashMap<String, (Instant, u32)>>,
    #[cfg_attr(unix, allow(dead_code))]
    pub limits: services::limits::Limits,
    pub jobs: Mutex<HashMap<String, Job>>,
    pub usage: RwLock<HashMap<i64, u64>>,
    pub over_bandwidth: RwLock<Vec<i64>>,
    pub failures: Mutex<HashMap<String, (u32, Instant)>>,
    pub basic_ok: Mutex<HashMap<String, Instant>>,
    pub pma: Mutex<HashMap<String, services::pma::Ticket>>,
    pub webmail: Mutex<HashMap<String, services::roundcube::Ticket>>,
    pub metrics: RwLock<Metrics>,
    pub log_tx: tokio::sync::mpsc::Sender<services::web::Hit>,
    pub backup_turn: std::sync::Arc<tokio::sync::Mutex<()>>,
    pub busy_users: Mutex<std::collections::HashSet<i64>>,
}

/// Progress of a long task (installing a component, issuing a certificate).
#[derive(Clone)]
pub struct Job { pub state: &'static str, pub pct: u8, pub msg: String }

#[derive(Default)]
pub struct Metrics { pub now: Value, pub history: VecDeque<(i64, f32, f32, f64, f64)> }

impl App {
    pub fn job(&self, name: &str, state: &'static str, pct: u8, msg: impl Into<String>) {
        self.jobs.lock().unwrap().insert(name.into(), Job { state, pct, msg: msg.into() });
    }
    pub fn job_running(&self, name: &str) -> bool {
        self.jobs.lock().unwrap().get(name).map(|j| j.state == "running").unwrap_or(false)
    }
    pub fn job_json(&self, name: &str) -> Value {
        self.jobs.lock().unwrap().get(name).map(|v| json!({"state": v.state, "pct": v.pct, "msg": v.msg})).unwrap_or(Value::Null)
    }
    pub fn jobs_json(&self) -> Value {
        let j = self.jobs.lock().unwrap();
        j.iter().map(|(k, v)| (k.clone(), json!({"state": v.state, "pct": v.pct, "msg": v.msg}))).collect::<serde_json::Map<_, _>>().into()
    }
    pub fn audit(&self, actor: &str, action: &str, detail: &str, ip: &str) {
        if let Err(e) = self.db.exec("INSERT INTO audit(actor,action,detail,ip) VALUES(?,?,?,?)", [actor, action, detail, ip]) {
            tracing::error!("audit: {e}");
        }
    }

    /// Login throttling shared by the panel, FTP and POP3.
    pub fn throttled(&self, key: &str) -> bool {
        self.failures_of(key) >= 8
    }
    /// Failures within the last 15 minutes.
    pub fn failures_of(&self, key: &str) -> u32 {
        self.failures.lock().unwrap().get(key).filter(|(_, t)| t.elapsed().as_secs() < 900).map(|(n, _)| *n).unwrap_or(0)
    }
    pub fn failed(&self, key: &str) {
        let mut f = self.failures.lock().unwrap();
        if f.len() >= 10_000 { f.retain(|_, (_, t)| t.elapsed().as_secs() < 900) }
        // Guesses from everywhere must not fill the memory.
        if f.len() >= 200_000 { f.retain(|_, (n, _)| *n >= 8) }
        let e = f.entry(key.into()).or_insert((0, Instant::now()));
        if e.1.elapsed().as_secs() >= 900 { e.0 = 0 }
        e.0 += 1;
        e.1 = Instant::now();
    }
    pub fn cleared(&self, key: &str) { self.failures.lock().unwrap().remove(key); }

    /// An account works only while it and the reseller above it are both active.
    pub fn account_active(&self, uid: i64) -> bool {
        self.db.int("SELECT COUNT(*) FROM users u LEFT JOIN users p ON p.id=u.parent_id WHERE u.id=? AND u.status='active' AND (p.id IS NULL OR p.role='admin' OR p.status='active')", [uid]).unwrap_or(0) == 1
    }

    /// Disk quota in bytes, None = unlimited.
    pub fn quota(&self, uid: i64) -> Option<u64> {
        let r = self.db.row("SELECT u.role, p.disk_mb FROM users u LEFT JOIN plans p ON p.id=u.plan_id WHERE u.id=?", [uid]).ok().flatten()?;
        if r["role"] == "admin" { return None }
        match r["disk_mb"].as_i64() { Some(-1) => None, Some(n) => Some(n.max(0) as u64 * 1_048_576), None => Some(0) }
    }
    pub fn used(&self, uid: i64) -> u64 { *self.usage.read().unwrap().get(&uid).unwrap_or(&0) }
    /// Bytes the account may still write.
    pub fn room(&self, uid: i64) -> u64 {
        self.quota(uid).map(|q| q.saturating_sub(self.used(uid))).unwrap_or(u64::MAX)
    }
    pub fn add_usage(&self, uid: i64, bytes: u64) { *self.usage.write().unwrap().entry(uid).or_insert(0) += bytes; }
    pub async fn refresh_usage(self: &Arc<Self>) {
        let app = self.clone();
        let _ = tokio::task::spawn_blocking(move || {
            for u in app.db.rows("SELECT id,username FROM users WHERE helper=0", []).unwrap_or_default() {
                let n = u["username"].as_str().unwrap_or("");
                let size = crate::paths::dir_size(&app.cfg.home(n)) + crate::paths::dir_size(&app.cfg.data_dir.join("mail").join(n));
                let id = u["id"].as_i64().unwrap_or(0);
                app.usage.write().unwrap().insert(id, size);
                let _ = app.db.exec("INSERT INTO disk_history VALUES(?,date('now'),?) ON CONFLICT(user_id,day) DO UPDATE SET bytes=excluded.bytes", [id, size as i64]);
            }
            let _ = app.db.exec("DELETE FROM disk_history WHERE day<date('now','-90 days')", []);
        }).await;
    }
    pub fn reload_denied(&self) {
        let v = self.db.rows("SELECT cidr FROM ip_rules WHERE kind<>'allow'", []).unwrap_or_default().iter().filter_map(|r| parse_cidr(r["cidr"].as_str()?)).collect();
        *self.denied.write().unwrap() = v;
    }
    pub fn is_denied(&self, ip: IpAddr) -> bool {
        let ip = ip.to_canonical();
        self.guard.blocked(ip) || self.denied.read().unwrap().iter().any(|(n, l)| in_net(ip, *n, *l))
    }
}

pub fn parse_cidr(s: &str) -> Option<(IpAddr, u8)> {
    let (a, l) = s.split_once('/').map(|(a, l)| (a, Some(l))).unwrap_or((s, None));
    let ip: IpAddr = a.trim().parse().ok()?;
    let max = if ip.is_ipv4() { 32 } else { 128 };
    let len = match l { Some(l) => l.trim().parse::<u8>().ok()?, None => max };
    (len <= max).then_some((ip, len))
}
pub fn in_net(ip: IpAddr, net: IpAddr, len: u8) -> bool {
    match (ip, net) {
        (IpAddr::V4(a), IpAddr::V4(b)) => len == 0 || (u32::from(a) ^ u32::from(b)) >> (32 - len as u32) == 0,
        (IpAddr::V6(a), IpAddr::V6(b)) => len == 0 || (u128::from(a) ^ u128::from(b)) >> (128 - len as u32) == 0,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cidr() {
        let (n, l) = parse_cidr("10.1.0.0/16").unwrap();
        assert!(in_net("10.1.9.9".parse().unwrap(), n, l));
        assert!(!in_net("10.2.0.1".parse().unwrap(), n, l));
        assert!(parse_cidr("10.0.0.0/33").is_none() && parse_cidr("x").is_none());
    }
}
