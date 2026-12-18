//! Scheduled tasks with standard five field cron expressions (server local time).
use super::{apps, backup, php};
use crate::{db::J, os, paths, state::S};
use anyhow::{bail, Context};
use chrono::{DateTime, Datelike, Local, Timelike};
use serde_json::Value;
use std::time::Duration;

/// Expand one field into the set of values it allows.
fn field(f: &str, min: u32, max: u32) -> Option<Vec<u32>> {
    let mut v = vec![];
    for part in f.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((r, s)) => (r, s.parse::<u32>().ok().filter(|s| *s > 0)?),
            None => (part, 1),
        };
        let (a, b) = if range == "*" {
            (min, max)
        } else if let Some((a, b)) = range.split_once('-') {
            (a.parse().ok()?, b.parse().ok()?)
        } else {
            let n: u32 = range.parse().ok()?;
            (n, if part.contains('/') { max } else { n })
        };
        if a < min || b > max || a > b {
            return None;
        }
        v.extend((a..=b).step_by(step as usize));
    }
    Some(v)
}

pub fn matches(expr: &str, t: &DateTime<Local>) -> Option<bool> {
    let f: Vec<&str> = expr.split_whitespace().collect();
    if f.len() != 5 {
        return None;
    }
    let (min, hour, dom, mon, dow) = (field(f[0], 0, 59)?, field(f[1], 0, 23)?, field(f[2], 1, 31)?, field(f[3], 1, 12)?, field(f[4], 0, 7)?);
    let wd = t.weekday().num_days_from_sunday();
    let day = dom.contains(&t.day());
    let week = dow.contains(&wd) || (wd == 0 && dow.contains(&7));
    // Classic cron: when both day fields are restricted, either one is enough.
    let days = if f[2] != "*" && f[4] != "*" { day || week } else { day && week };
    Some(min.contains(&t.minute()) && hour.contains(&t.hour()) && mon.contains(&t.month()) && days)
}

/// The next times a schedule is due, at most a year ahead.
pub fn next(expr: &str, n: usize) -> Option<Vec<i64>> {
    let f: Vec<&str> = expr.split_whitespace().collect();
    if f.len() != 5 { return None }
    let (min, hour) = (field(f[0], 0, 59)?, field(f[1], 0, 23)?);
    let now = Local::now();
    matches(expr, &now)?;
    let (mut v, today) = (vec![], now.date_naive());
    let (mut min, mut hour) = (min, hour);
    min.sort(); min.dedup(); hour.sort(); hour.dedup();
    for d in 0..366 {
        let day = today + chrono::Days::new(d);
        // Whether the day fits is asked at a time that fits by itself.
        let Some(noon) = day.and_hms_opt(hour[0], min[0], 0).and_then(|t| t.and_local_timezone(Local).earliest()) else { continue };
        if matches(expr, &noon) != Some(true) { continue }
        for h in &hour { for m in &min {
            let Some(t) = day.and_hms_opt(*h, *m, 0).and_then(|t| t.and_local_timezone(Local).earliest()) else { continue };
            if t > now { v.push(t.timestamp()); if v.len() >= n { return Some(v) } }
        } }
    }
    Some(v)
}

pub async fn run(app: S) {
    let mut last = Local::now().timestamp() / 60;
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let now = Local::now();
        if now.timestamp() / 60 == last {
            continue;
        }
        last = now.timestamp() / 60;
        for j in app.db.rows("SELECT * FROM cron_jobs WHERE enabled=1", []).unwrap_or_default() {
            if matches(&j.s("schedule"), &now) == Some(true) && app.account_active(j.i("user_id")) {
                tokio::spawn(execute(app.clone(), j));
            }
        }
    }
}

pub async fn execute(app: S, j: Value) {
    let id = j.i("id");
    // Skip when the previous run is still going.
    let claimed = app.db.exec("UPDATE cron_jobs SET last_status='running', last_run=CURRENT_TIMESTAMP WHERE id=? AND last_status<>'running'", [id]);
    if claimed.unwrap_or(0) == 0 {
        return;
    }
    let minutes = if j.s("kind") == "backup" { 720 } else { 30 };
    let r = tokio::time::timeout(Duration::from_secs(minutes * 60), work(&app, &j)).await.unwrap_or_else(|_| Err(anyhow::anyhow!("stopped after {minutes} minutes")));
    let (st, out) = match r {
        Ok(o) => ("ok", o),
        Err(e) => ("failed", format!("{e:#}")),
    };
    let out: String = out.chars().take(8000).collect();
    let _ = app.db.exec("UPDATE cron_jobs SET last_status=?, last_output=? WHERE id=?", rusqlite::params![st, out, id]);
}

async fn work(app: &S, j: &Value) -> anyhow::Result<String> {
    let user = app.db.row("SELECT * FROM users WHERE id=?", [j.i("user_id")])?.context("account missing")?;
    let home = app.cfg.home(&user.s("username"));
    let mut cmd = match j.s("kind").as_str() {
        "backup" => return backup::create(app, &user, "Scheduled", "all", None).await.map(|_| "Backup finished".into()).map_err(|e| anyhow::anyhow!(e.message())),
        "url" => return fetch(app, &user, &j.s("command")).await,
        "php" => {
            // The script, possibly followed by its arguments: "site/artisan schedule:run".
            let cmd = j.s("command");
            let find = |p: &str| os::by(user.i("id"), || paths::existing(&home, p));
            let (script, args) = match find(&cmd) {
                Ok(p) => (p, vec![]),
                Err(e) => match cmd.split_once(' ') {
                    Some((p, rest)) => (find(p).map_err(|e| anyhow::anyhow!(e.message()))?, apps::split(rest)),
                    None => bail!("{}", e.message()),
                },
            };
            if script.file_name().is_some_and(|n| n == "artisan") {
                let mut a = vec!["artisan".to_string()];
                a.extend(args);
                super::laravel::command(app, &user, &j.s("php_version"), script.parent().unwrap_or(&home), &a)?
            } else {
                let mut c = php::cli(app, &user, &j.s("php_version"), &script)?;
                c.args(args);
                c
            }
        }
        "command" => {
            if !crate::auth::apps_allowed(app, user.i("id")) {
                bail!("this plan does not allow running programs");
            }
            apps::build(app, user.i("id"), &user.s("username"), "", &j.s("command"), "", "", "")?
        }
        _ => bail!("unknown task type"),
    };
    let _cell = super::limits::cell(app, user.i("id"), &mut cmd)?;
    let child = cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn()?;
    super::limits::hold(app, user.i("id"), &child)?;
    let _all = os::Group::of(&child);
    let o = child.wait_with_output().await?;
    let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    if o.status.success() {
        Ok(text)
    } else {
        bail!("{} {text}", o.status)
    }
}

/// Call one of the account's own websites through the local web server. Other hosts are
/// refused, so a task cannot be used to look around the internal network.
async fn fetch(app: &S, user: &Value, url: &str) -> anyhow::Result<String> {
    let u = reqwest::Url::parse(url).context("the address is not valid")?;
    let host = u.host_str().unwrap_or("").to_lowercase();
    let bare = host.strip_prefix("www.").unwrap_or(&host);
    if app.db.int("SELECT COUNT(*) FROM domains WHERE name=? AND user_id=?", rusqlite::params![bare, user.i("id")])? == 0 {
        bail!("{host} is not a domain of this account");
    }
    let q = u.query().map(|q| format!("?{q}")).unwrap_or_default();
    let target = format!("http://127.0.0.1:{}{}{q}", app.cfg.http_port, u.path());
    let c = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).no_proxy().build()?;
    let r = c.get(target).header("Host", &host).send().await?;
    let st = r.status();
    let body = r.text().await.unwrap_or_default();
    if st.is_client_error() || st.is_server_error() {
        bail!("{st}\n{body}");
    }
    Ok(format!("{st}\n{body}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    #[test]
    fn cron_rules() {
        let t = Local.with_ymd_and_hms(2026, 12, 13, 4, 30, 0).unwrap(); // a Sunday
        for (e, want) in [
            ("* * * * *", Some(true)),
            ("30 4 * * *", Some(true)),
            ("*/15 * * * *", Some(true)),
            ("*/20 * * * *", Some(false)),
            ("30 4 * * 0", Some(true)),
            ("30 4 * * 7", Some(true)),
            ("30 4 * * 1-5", Some(false)),
            ("30 4 1 * 0", Some(true)),
            ("30 4 1 * *", Some(false)),
            ("60 * * * *", None),
            ("* * * *", None),
            ("*/0 * * * *", None),
        ] {
            assert_eq!(matches(e, &t), want, "{e}");
        }
        let v = next("*/15 * * * *", 3).unwrap();
        assert!(v.len() == 3 && v[1] - v[0] == 900 && v[0] % 900 == 0);
        assert_eq!(next("0 0 31 2 *", 1).unwrap().len(), 0);
        assert!(next("61 * * * *", 1).is_none());
    }
}
