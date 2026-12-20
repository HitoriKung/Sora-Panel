//! The numbers an administrator can change under Settings. They are kept in memory, because some of them
//! are asked for with every request. What nobody has changed stays at the value written here.
use crate::{db::J, error::*, state::S};
use serde_json::Value;
use std::sync::atomic::{AtomicI64, Ordering::Relaxed};

pub struct Num { pub key: &'static str, first: i64, min: i64, max: i64, now: AtomicI64, /** Changes how safely people sign in. */ strict: bool }
impl Num {
    const fn new(key: &'static str, first: i64, min: i64, max: i64) -> Num { Num { key, first, min, max, now: AtomicI64::new(first), strict: false } }
    const fn strict(mut self) -> Num { self.strict = true; self }
    pub fn get(&self) -> i64 { self.now.load(Relaxed) }
    pub fn days(&self) -> i64 { self.get() * 86400 }
}

pub static SESSION_HOURS: Num = Num::new("session_hours", 8, 1, 720).strict();
/// Never less than ten, so that nobody can open the server to guessing.
pub static PASSWORD_MIN: Num = Num::new("password_min", 10, 10, 64).strict();
pub static API_RATE: Num = Num::new("api_rate", 120, 10, 6000);
pub static MAIL_HOURLY: Num = Num::new("mail_hourly", 200, 10, 10_000);
pub static MAIL_DAYS: Num = Num::new("mail_days", 3, 1, 7);
pub static MAIL_MB: Num = Num::new("mail_mb", 25, 5, 100);
pub static PHP_MEMORY: Num = Num::new("php_memory", 256, 64, 4096);
pub static PHP_UPLOAD: Num = Num::new("php_upload", 64, 2, 4096);
pub static PHP_TIME: Num = Num::new("php_time", 60, 10, 3600);
pub static PHP_WORKERS: Num = Num::new("php_workers", 4, 1, 64);
pub static SLOW_MS: Num = Num::new("slow_ms", 500, 50, 60_000);
pub static SLOW_DAYS: Num = Num::new("slow_days", 30, 1, 365);
pub static GUARD_WRONG: Num = Num::new("guard_wrong", 30, 5, 200).strict();
pub static GUARD_ATTACKS: Num = Num::new("guard_attacks", 12, 3, 200).strict();
pub static GUARD_MINUTES: Num = Num::new("guard_minutes", 60, 5, 1440).strict();
pub static LOGIN_DAYS: Num = Num::new("login_days", 180, 30, 730);
pub static INCIDENT_DAYS: Num = Num::new("incident_days", 60, 7, 365);
pub static AUDIT_DAYS: Num = Num::new("audit_days", 365, 30, 3650).strict();

pub static ALL: &[&Num] = &[&SESSION_HOURS, &PASSWORD_MIN, &API_RATE, &MAIL_HOURLY, &MAIL_DAYS, &MAIL_MB, &PHP_MEMORY, &PHP_UPLOAD, &PHP_TIME, &PHP_WORKERS,
    &SLOW_MS, &SLOW_DAYS, &GUARD_WRONG, &GUARD_ATTACKS, &GUARD_MINUTES, &LOGIN_DAYS, &INCIDENT_DAYS, &AUDIT_DAYS];

/// Switches: name, on from the start, and whether it concerns how people sign in.
pub const SWITCHES: &[(&str, bool, bool)] = &[("reset_mail", true, true), ("reset_code", true, true), ("passkeys_on", true, true), ("monthly_reports", true, false), ("helpers_on", true, true), ("tickets_on", true, false), ("plain_login", false, true), ("php_mail_relay", false, false)];
pub fn on(app: &S, key: &str) -> bool {
    let first = SWITCHES.iter().find(|s| s.0 == key).is_some_and(|s| s.1);
    match app.db.setting(key).as_str() { "1" => true, "0" => false, _ => first }
}

pub fn load(app: &S) {
    for n in ALL {
        let first = if n.key == "php_workers" { app.cfg.php_workers_per_site as i64 } else { n.first };
        n.now.store(app.db.setting(n.key).parse().unwrap_or(first).clamp(n.min, n.max), Relaxed);
    }
}

/// Look at every value of a request before any is saved. Says whether one of them needs the administrator in person.
pub fn check(b: &Value) -> Result<bool, E> {
    let mut strict = b.has("need_2fa");
    for n in ALL.iter().filter(|n| b.has(n.key)) {
        let v = match &b[n.key] { Value::Number(v) => v.as_i64(), Value::String(v) => v.trim().parse().ok(), _ => None };
        if !v.is_some_and(|v| (n.min..=n.max).contains(&v)) { return Err(bad(format!("Enter a whole number between {} and {}", n.min, n.max))) }
        strict |= n.strict;
    }
    for (k, _, s) in SWITCHES.iter().filter(|s| b.has(s.0)) {
        if !["0", "1"].contains(&b.s(k).as_str()) { return Err(bad("Unknown value")) }
        strict |= s;
    }
    if b.has("need_2fa") && !["", "admins", "staff", "all"].contains(&b.s("need_2fa").as_str()) { return Err(bad("Unknown value")) }
    Ok(strict)
}

/// Must this account use a second step before it may do anything else?
pub fn needs_code(app: &S, role: &str) -> bool {
    match app.db.setting("need_2fa").as_str() { "admins" => role == "admin", "staff" => role != "user", "all" => true, _ => false }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn bounds() {
        assert!(!check(&json!({"mail_days": 3, "api_rate": "200"})).unwrap());
        assert!(check(&json!({"session_hours": 24})).unwrap() && check(&json!({"reset_mail": "0"})).unwrap() && check(&json!({"need_2fa": "all"})).unwrap());
        for b in [json!({"password_min": 4}), json!({"session_hours": 0}), json!({"mail_mb": 2.5}), json!({"slow_ms": "fast"}), json!({"reset_mail": "maybe"}), json!({"need_2fa": "me"}), json!({"php_time": []})] { assert!(check(&b).is_err(), "{b}") }
        assert!(ALL.iter().all(|n| (n.min..=n.max).contains(&n.first)));
    }
}
