//! Figures for the start page of every account, and the load of the server over time.
use crate::{auth::Ctx, db::J, error::*, services::apps as sup, state::S};
use axum::{extract::{Query, State}, Json};
use serde_json::{json, Value};

/// Everything this account may see, for its customers too when it is a reseller.
pub async fn show(State(app): State<S>, ctx: Ctx) -> R {
    let (d, u, t) = (ctx.scope("d.user_id"), ctx.scope("u.id"), ctx.scope("t.user_id"));
    let rows = |q: String| app.db.rows(&q, []);
    let traffic = rows(format!("SELECT t.day,SUM(t.hits) AS hits,SUM(t.bytes) AS bytes FROM traffic t JOIN domains d ON d.id=t.domain_id WHERE {d} AND t.day>=date('now','-59 days') GROUP BY t.day ORDER BY t.day"))?;
    let mut sites = rows(format!(
        "SELECT d.id,d.name,d.status,d.mode,d.php_version,d.ssl_type,d.ssl_expires,u.username AS owner,COALESCE(SUM(t.hits),0) AS hits,COALESCE(SUM(t.bytes),0) AS bytes
         FROM domains d JOIN users u ON u.id=d.user_id LEFT JOIN traffic t ON t.domain_id=d.id AND t.day>=date('now','-29 days') WHERE d.kind<>'alias' AND {d} GROUP BY d.id ORDER BY hits DESC,d.name LIMIT 8"))?;
    for s in &mut sites {
        s["days"] = json!(app.db.rows("SELECT day,hits,bytes FROM traffic WHERE domain_id=? AND day>=date('now','-13 days') ORDER BY day", [s.i("id")])?);
    }
    let mut accounts = vec![];
    if ctx.role != "user" {
        accounts = rows(format!(
            "SELECT u.id,u.username,u.role,u.status,p.name AS plan,p.disk_mb,p.bandwidth_mb,(SELECT COUNT(*) FROM domains d WHERE d.user_id=u.id) AS domains,
             (SELECT COALESCE(SUM(t.bytes),0) FROM traffic t JOIN domains d ON d.id=t.domain_id WHERE d.user_id=u.id AND t.day LIKE strftime('%Y-%m','now')||'%') AS bytes
             FROM users u LEFT JOIN plans p ON p.id=u.plan_id WHERE {u}"))?;
        for a in &mut accounts { a["disk"] = json!(app.used(a.i("id"))); }
        accounts.sort_by_key(|a| std::cmp::Reverse(a["disk"].as_u64()));
        accounts.truncate(8);
    }
    let mut apps = rows(format!("SELECT t.id,t.user_id,t.name,t.kind,t.runtime,t.enabled,u.username AS owner FROM apps t JOIN users u ON u.id=t.user_id WHERE {t} ORDER BY t.name"))?;
    for a in &mut apps {
        let (state, pid) = sup::status(&app, a.i("id"));
        a["state"] = json!(state);
        if pid > 0 {
            if let Some((ram, cpu)) = sup::usage(&app, a.i("user_id"), a.i("id")) {
                a["ram"] = json!(ram);
                a["cpu"] = json!((cpu * 10.0).round() / 10.0);
            }
        }
    }
    let recent = if ctx.is_admin() {
        rows("SELECT at,actor,action,detail FROM audit ORDER BY id DESC LIMIT 10".into())?
    } else {
        app.db.rows(&format!("SELECT at,actor,action,detail FROM audit WHERE actor IN (SELECT username FROM users u WHERE {u}) ORDER BY id DESC LIMIT 10"), [])?
    };
    let now = sup::account(&app, ctx.id).map(|(ram, cpu)| json!({"ram": ram, "cpu": (cpu * 10.0).round() / 10.0}));
    let one = |q: String| app.db.int(&q, []);
    Ok(Json(json!({
        "traffic": traffic, "sites": sites, "accounts": accounts, "apps": apps, "recent": recent, "now": now,
        // Only the account itself: the files of customers are theirs.
        "disk": app.db.rows("SELECT day,bytes FROM disk_history WHERE user_id=? AND day>=date('now','-29 days') ORDER BY day", [ctx.id])?,
        "no_https": one(format!("SELECT COUNT(*) FROM domains d WHERE d.kind<>'alias' AND d.ssl_type='' AND {d}"))?,
        "expiring": rows(format!("SELECT d.id,d.name,d.ssl_expires FROM domains d WHERE {d} AND d.ssl_expires<>'' AND d.ssl_type<>'self-signed' AND date(d.ssl_expires)<date('now','+14 days') ORDER BY d.ssl_expires LIMIT 5"))?,
        "backup": rows(format!("SELECT t.created_at,t.status,t.size,u.username AS owner FROM backups t JOIN users u ON u.id=t.user_id WHERE {t} ORDER BY t.id DESC LIMIT 1"))?.pop(),
        "failed_backups": one(format!("SELECT COUNT(*) FROM backups t WHERE t.status='failed' AND t.created_at>=datetime('now','-7 days') AND {t}"))?,
        "failed_tasks": one(format!("SELECT COUNT(*) FROM cron_jobs t WHERE t.enabled=1 AND t.last_status='failed' AND {t}"))?,
        "threats": one(format!("SELECT COUNT(*) FROM scan_hits t WHERE t.safe=0 AND {t}"))?,
        "suspended": one(format!("SELECT COUNT(*) FROM users u WHERE u.status<>'active' AND {u}"))?,
    })))
}

/// Processor, memory, disk (percent) and network (bytes a second) over a longer time.
pub async fn load(State(app): State<S>, ctx: Ctx, Query(q): Query<Value>) -> R {
    ctx.admin()?;
    let (hours, step) = match q.s("range").as_str() { "30d" => (720, 7200), "7d" => (168, 1800), _ => (24, 300) };
    let from = chrono::Utc::now().timestamp() - hours * 3600;
    Ok(Json(json!(app.db.rows("SELECT at/?1*?1 AS at,AVG(cpu) AS cpu,AVG(mem) AS mem,AVG(disk) AS disk,AVG(rx) AS rx,AVG(tx) AS tx FROM load_history WHERE at>=?2 GROUP BY at/?1 ORDER BY 1", [step, from])?)))
}

/// The use of one account or application (as a negative number) over time.
pub fn history(app: &S, who: i64, range: &str) -> Result<Vec<Value>, E> {
    let (hours, step) = span(range);
    let from = chrono::Utc::now().timestamp() - hours * 3600;
    Ok(app.db.rows("SELECT at/?1*?1 AS at,AVG(cpu) AS cpu,MAX(top) AS top,AVG(ram) AS ram FROM use_history WHERE who=?2 AND at>=?3 GROUP BY at/?1 ORDER BY 1", [step, who, from])?)
}
fn span(range: &str) -> (i64, i64) { match range { "30d" => (720, 14400), "7d" => (168, 3600), _ => (24, 600) } }

/// Which accounts keep the server busy?
pub async fn ranking(State(app): State<S>, ctx: Ctx, Query(q): Query<Value>) -> R {
    ctx.staff()?;
    let range = q.s("range");
    let from = chrono::Utc::now().timestamp() - span(&range).0 * 3600;
    let mut v = app.db.rows(&format!("SELECT u.id,u.username,u.role,u.status,p.name AS plan,p.cpu_pct,p.ram_mb,AVG(h.cpu) AS cpu,MAX(h.top) AS top,AVG(h.ram) AS ram,MAX(h.ram) AS ram_top
        FROM users u LEFT JOIN plans p ON p.id=u.plan_id LEFT JOIN use_history h ON h.who=u.id AND h.at>=? WHERE {} GROUP BY u.id ORDER BY cpu DESC,ram DESC,u.username", ctx.scope("u.id")), [from])?;
    for (i, a) in v.iter_mut().enumerate() {
        if let Some((ram, cpu)) = sup::account(&app, a.i("id")) { a["now"] = json!({"ram": ram, "cpu": (cpu * 10.0).round() / 10.0}) }
        if i < 50 { a["days"] = json!(history(&app, a.i("id"), &range)?) }
        a["apps"] = json!(app.db.rows("SELECT a.id,a.name,AVG(h.cpu) AS cpu,AVG(h.ram) AS ram FROM apps a JOIN use_history h ON h.who=-a.id AND h.at>=? WHERE a.user_id=? GROUP BY a.id ORDER BY cpu DESC LIMIT 5", [from, a.i("id")])?);
    }
    Ok(Json(json!({"accounts": v, "cores": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1), "since": app.db.row("SELECT MIN(at) AS at FROM use_history", [])?.unwrap_or_default()["at"]})))
}

/// Notes down every five minutes what accounts and applications use.
#[derive(Default)]
pub struct Ledger { seen: std::collections::HashMap<i64, Entry>, rounds: u32 }
struct Entry { at: std::time::Instant, cpu: u64, share: f64, time: f64, top: f64, ram: f64, n: f64 }
impl Ledger {
    /// Called every 30 seconds.
    pub fn round(&mut self, app: &S) {
        use crate::services::limits;
        let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f64;
        let mut now: Vec<(i64, u64, u64)> = vec![];
        for u in app.db.rows("SELECT id,role FROM users", []).unwrap_or_default() {
            let uid = u.i("id");
            let (mut cpu, mut ram) = (0, 0);
            for a in app.db.rows("SELECT id FROM apps WHERE enabled=1 AND user_id=?", [uid]).unwrap_or_default() {
                if let Some(u) = limits::usage(app, uid, a.i("id")) { now.push((-a.i("id"), u.cpu, u.ram)); cpu += u.cpu; ram += u.ram; }
            }
            // An administrator has no group, so only the applications are known.
            if u["role"] == "admin" { now.push((uid, cpu, ram)) } else if let Some(u) = limits::account(app, uid) { now.push((uid, u.cpu, u.ram)) }
        }
        for (who, cpu, ram) in now {
            let e = self.seen.entry(who).or_insert(Entry { at: std::time::Instant::now(), cpu, share: 0.0, time: 0.0, top: 0.0, ram: 0.0, n: 0.0 });
            let gone = e.at.elapsed().as_secs_f64();
            // A restarted application begins to count from nothing.
            let share = if gone > 1.0 && cpu >= e.cpu { (cpu - e.cpu) as f64 / 10_000.0 / gone / cores } else { 0.0 };
            (e.at, e.cpu) = (std::time::Instant::now(), cpu);
            e.share += share * gone;
            e.time += gone;
            e.top = e.top.max(share);
            e.ram += ram as f64;
            e.n += 1.0;
        }
        self.rounds += 1;
        if self.rounds % 10 != 0 { return }
        let at = chrono::Utc::now().timestamp() / 300 * 300;
        let round = |v: f64| (v * 100.0).round() / 100.0;
        self.seen.retain(|_, e| e.n > 0.0);
        for (who, e) in self.seen.iter_mut() {
            if e.time > 1.0 {
                let _ = app.db.exec("INSERT OR REPLACE INTO use_history(who,at,cpu,top,ram) VALUES(?,?,?,?,?)", rusqlite::params![who, at, round(e.share / e.time), round(e.top), (e.ram / e.n) as i64]);
            }
            (e.share, e.time, e.top, e.ram, e.n) = (0.0, 0.0, 0.0, 0.0, 0.0);
        }
        if self.rounds % 120 == 0 { let _ = app.db.exec("DELETE FROM use_history WHERE at<?1 OR (who<0 AND at<?2) OR (who>0 AND who NOT IN (SELECT id FROM users))", [at - 31 * 86400, at - 8 * 86400]); }
    }
}

/// Averages of five minutes. A month is kept.
#[derive(Default)]
pub struct Average { slot: i64, n: f64, sum: [f64; 5] }
impl Average {
    pub fn add(&mut self, app: &S, at: i64, v: [f64; 5]) {
        let slot = at / 300;
        if self.slot != slot && self.n > 0.0 {
            let a = self.sum.map(|x| (x / self.n * 10.0).round() / 10.0);
            let _ = app.db.exec("INSERT OR REPLACE INTO load_history(at,cpu,mem,disk,rx,tx) VALUES(?,?,?,?,?,?)", rusqlite::params![self.slot * 300, a[0], a[1], a[2], a[3], a[4]]);
            let _ = app.db.exec("DELETE FROM load_history WHERE at<?", [at - 31 * 86400]);
            *self = Self::default();
        }
        self.slot = slot;
        self.n += 1.0;
        for (s, x) in self.sum.iter_mut().zip(v) { *s += x }
    }
}
