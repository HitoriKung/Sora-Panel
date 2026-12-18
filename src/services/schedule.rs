//! Automatic backups: one schedule for the whole server and one for each account that wants its own.
use super::{backup, notify};
use crate::{db::J, error::E, state::S};
use chrono::{Datelike, Duration, Local, Months, NaiveDateTime, NaiveTime, Utc};
use serde_json::{json, Value};

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// "6h", "12h", "day", "week" or "month"
    pub every: String,
    pub at: NaiveTime,
    /// Day of the week (0 is Sunday) or of the month
    pub day: u32,
    /// Minutes east of UTC: people set the time of their own clock, servers often run on UTC.
    pub zone: i64,
}
impl Plan {
    pub fn read(every: &str, at: &str, day: i64, zone: i64) -> Option<Plan> {
        let at = NaiveTime::parse_from_str(at, "%H:%M").ok()?;
        let most = match every { "6h" | "12h" | "day" => 0..=31, "week" => 0..=6, "month" => 1..=28, _ => return None };
        (most.contains(&day) && (-840..=840).contains(&zone)).then(|| Plan { every: every.into(), at, day: day as u32, zone })
    }
    /// The latest moment at or before `now` at which a backup was due.
    pub fn last(&self, now: NaiveDateTime) -> NaiveDateTime {
        let today = now.date().and_time(self.at);
        match self.every.as_str() {
            "week" => {
                let back = (now.weekday().num_days_from_sunday() + 7 - self.day) % 7;
                let t = today - Duration::days(back as i64);
                if t > now { t - Duration::days(7) } else { t }
            }
            "month" => {
                let t = now.date().with_day(self.day).unwrap_or(now.date()).and_time(self.at);
                if t > now { t - Months::new(1) } else { t }
            }
            e => {
                let step = Duration::hours(match e { "6h" => 6, "12h" => 12, _ => 24 });
                let mut t = today;
                while t > now { t -= step }
                while t + step <= now { t += step }
                t
            }
        }
    }
    pub fn next(&self, now: NaiveDateTime) -> NaiveDateTime {
        let t = self.last(now);
        match self.every.as_str() { "week" => t + Duration::days(7), "month" => t + Months::new(1), "6h" => t + Duration::hours(6), "12h" => t + Duration::hours(12), _ => t + Duration::days(1) }
    }
    /// True when a backup was due after the last one. A server that was off catches up once.
    fn due(&self, last: i64) -> bool {
        self.unix(self.last(self.now())) > last
    }
    fn now(&self) -> NaiveDateTime { Utc::now().naive_utc() + Duration::minutes(self.zone) }
    fn unix(&self, t: NaiveDateTime) -> i64 { t.and_utc().timestamp() - self.zone * 60 }
    pub fn json(&self) -> Value {
        json!({ "every": self.every, "at": self.at.format("%H:%M").to_string(), "day": self.day, "zone": self.zone, "next": self.unix(self.next(self.now())) })
    }
}
/// The zone of the server, for schedules that do not name one.
pub fn here() -> i64 { Local::now().offset().local_minus_utc() as i64 / 60 }

/// The schedule of the administrator for every account, if there is one.
pub fn server(app: &S) -> Option<Plan> {
    let every = app.db.setting("backup_every");
    Plan::read(if every.is_empty() { "day" } else { &every }, &app.db.setting("backup_at"), app.db.setting("backup_on").parse().unwrap_or(1), app.db.setting("backup_zone").parse().unwrap_or_else(|_| here()))
}
pub fn set_server(app: &S, p: Option<&Plan>) -> anyhow::Result<()> {
    if server(app).as_ref() == p { return Ok(()) }
    app.db.set_setting("backup_last", &Local::now().timestamp().to_string())?;
    app.db.set_setting("backup_at", &p.map(|p| p.at.format("%H:%M").to_string()).unwrap_or_default())?;
    if let Some(p) = p {
        app.db.set_setting("backup_every", &p.every)?;
        app.db.set_setting("backup_on", &p.day.to_string())?;
        app.db.set_setting("backup_zone", &p.zone.to_string())?;
    }
    Ok(())
}
pub fn of(j: &Value) -> Option<Plan> { Plan::read(&j.s("every"), &j.s("at"), j.i("day"), if j.has("zone") { j.i("zone") } else { here() }) }

/// Called every few seconds. Backups run one after the other, so a full server stays usable.
pub fn tick(app: &S) {
    let Ok(turn) = app.backup_turn.clone().try_lock_owned() else { return };
    let now = Utc::now();
    let last = app.db.setting("backup_last").parse::<i64>().ok();
    if last.is_none() { let _ = app.db.set_setting("backup_last", &now.timestamp().to_string()); }
    let all = server(app).is_some_and(|p| p.due(last.unwrap_or(i64::MAX))) && app.db.set_setting("backup_last", &now.timestamp().to_string()).is_ok();
    let own: Vec<i64> = app.db.rows("SELECT * FROM backup_schedules WHERE enabled=1", []).unwrap_or_default().iter()
        .filter(|j| of(j).is_some_and(|p| p.due(j.i("last"))) && app.account_active(j.i("user_id"))).map(|j| j.i("user_id")).collect();
    if !all && own.is_empty() { return }
    let app = app.clone();
    tokio::spawn(async move {
        let _turn = turn;
        if all {
            let q = "SELECT * FROM users u WHERE EXISTS(SELECT 1 FROM domains WHERE user_id=u.id) OR EXISTS(SELECT 1 FROM databases WHERE user_id=u.id) ORDER BY id";
            let mut failed = vec![];
            for u in app.db.rows(q, []).unwrap_or_default() {
                if let Err(e) = run(&app, &u, "all").await { failed.push(format!("{}: {}", u.s("username"), e.message())) }
            }
            app.audit("system", "backup.nightly", &failed.join("; "), "");
            if !failed.is_empty() { notify::admins_at(&app, "Some automatic backups failed", &failed.join("\n"), "backups") }
        }
        for uid in own {
            // Claimed right before it starts: after a restart the ones that are left still get their turn.
            if app.db.exec("UPDATE backup_schedules SET last=?, status='running', note='' WHERE user_id=? AND enabled=1", [Local::now().timestamp(), uid]).unwrap_or(0) == 0 { continue }
            let Ok(Some(u)) = app.db.row("SELECT * FROM users WHERE id=?", [uid]) else { continue };
            let kind = app.db.row("SELECT kind FROM backup_schedules WHERE user_id=?", [uid]).ok().flatten().map(|r| r.s("kind")).unwrap_or("all".into());
            let (st, note) = match run(&app, &u, &kind).await { Ok(_) => ("ok", String::new()), Err(e) => ("failed", e.message().to_string()) };
            let _ = app.db.exec("UPDATE backup_schedules SET status=?, note=? WHERE user_id=?", rusqlite::params![st, note, uid]);
            if st == "failed" {
                app.audit("system", "backup.nightly", &format!("{}: {note}", u.s("username")), "");
                notify::user_at(&app, uid, "An automatic backup failed", &note, "backups");
            }
        }
    });
}
/// A backup somebody started by hand can be in the way: wait for it.
async fn run(app: &S, u: &Value, kind: &str) -> Result<i64, E> {
    for _ in 0..180 {
        if !app.busy_users.lock().unwrap().contains(&u.i("id")) { break }
        tokio::time::sleep(std::time::Duration::from_secs(10)).await;
    }
    backup::create(app, u, "Automatic", kind, None).await
}

#[cfg(test)]
mod tests {
    use super::*;
    fn t(s: &str) -> NaiveDateTime { NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap() }
    #[test]
    fn zones() {
        let p = Plan::read("day", "02:30", 0, 420).unwrap(); // half past two in Bangkok
        assert_eq!(p.unix(t("2026-12-17 02:30")), t("2026-12-16 19:30").and_utc().timestamp());
        assert!(Plan::read("day", "02:30", 0, 900).is_none());
    }
    #[test]
    fn times() {
        assert_eq!(chrono::NaiveDate::from_ymd_opt(2026, 12, 17).unwrap().weekday().num_days_from_sunday(), 4);
        for (every, at, day, now, last, next) in [
            ("day", "03:00", 0, "2026-12-17 02:59", "2026-12-16 03:00", "2026-12-17 03:00"),
            ("day", "03:00", 0, "2026-12-17 03:00", "2026-12-17 03:00", "2026-12-18 03:00"),
            ("6h", "03:00", 0, "2026-12-17 02:00", "2026-12-16 21:00", "2026-12-17 03:00"),
            ("6h", "21:00", 0, "2026-12-17 10:00", "2026-12-17 09:00", "2026-12-17 15:00"),
            ("12h", "01:30", 0, "2026-12-17 14:00", "2026-12-17 13:30", "2026-12-18 01:30"),
            ("week", "03:00", 4, "2026-12-17 02:00", "2026-12-10 03:00", "2026-12-17 03:00"),
            ("week", "03:00", 0, "2026-12-17 02:00", "2026-12-13 03:00", "2026-12-20 03:00"),
            ("month", "03:00", 28, "2027-01-05 02:00", "2026-12-28 03:00", "2027-01-28 03:00"),
        ] {
            let p = Plan::read(every, at, day, 0).unwrap();
            assert_eq!((p.last(t(now)), p.next(t(now))), (t(last), t(next)), "{every} {at} {day} {now}");
        }
        for (every, at, day) in [("day", "25:00", 0), ("week", "03:00", 7), ("month", "03:00", 29), ("month", "03:00", 0), ("year", "03:00", 1)] {
            assert!(Plan::read(every, at, day, 0).is_none(), "{every} {at} {day}");
        }
    }
}
