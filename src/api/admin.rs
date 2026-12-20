use crate::{auth::Ctx, db::J, error::*, services::{self, components as comp, mysql, options, php, pma, web}, state::{self, S}};
use axum::{extract::{Path, Query, State}, Json};
use rusqlite::params;
use serde_json::{json, Value};

pub async fn system(State(app): State<S>, ctx: Ctx) -> R {
    ctx.admin()?;
    let (now, hist) = {
        WATCHED.store(chrono::Utc::now().timestamp(), std::sync::atomic::Ordering::Relaxed);
        let m = app.metrics.read().unwrap();
        (m.now.clone(), m.history.iter().map(|h| json!([h.0, h.1, h.2, h.3, h.4])).collect::<Vec<_>>())
    };
    let n = |q: &str| app.db.int(q, []);
    Ok(Json(json!({
        "now": now, "history": hist, "services": services::status(&app), "php": app.php.stats(), "php_versions": php::versions(&app), "mariadb": mysql::installed(&app), "phpmyadmin": pma::installed(&app),
        "counts": {"users": n("SELECT COUNT(*) FROM users WHERE role='user'")?, "resellers": n("SELECT COUNT(*) FROM users WHERE role='reseller'")?, "domains": n("SELECT COUNT(*) FROM domains")?, "databases": n("SELECT COUNT(*) FROM databases")?, "mailboxes": n("SELECT COUNT(*) FROM mailboxes")?},
        "traffic": app.db.rows("SELECT day,SUM(hits) AS hits,SUM(bytes) AS bytes FROM traffic WHERE day>=date('now','-13 days') GROUP BY day ORDER BY day", [])?,
        "recent": app.db.rows("SELECT at,actor,action,detail FROM audit ORDER BY id DESC LIMIT 8", [])?,
        "public": app.cfg.bind != "127.0.0.1",
    })))
}

pub async fn service(State(app): State<S>, ctx: Ctx, Path((name, action)): Path<(String, String)>) -> R {
    ctx.admin()?;
    if !services::NAMES.iter().any(|n| n.0 == name) {
        return Err(not_found("Unknown service"));
    }
    let off = format!("off_{name}");
    match action.as_str() {
        "start" | "restart" => {
            app.db.set_setting(&off, "")?;
            services::start(&app, &name).await.map_err(bad)?
        }
        "stop" => {
            app.db.set_setting(&off, "1")?;
            services::stop(&app, &name).await
        }
        _ => return Err(not_found("Unknown action")),
    }
    ctx.log(&app, &format!("service.{action}"), &name);
    ok()
}

pub async fn components(State(app): State<S>, ctx: Ctx) -> R {
    ctx.admin()?;
    let used = app.db.rows("SELECT CASE php_version WHEN '' THEN ? ELSE php_version END AS v,COUNT(*) AS n FROM domains WHERE mode='php' AND kind<>'alias' GROUP BY 1", [php::pick(&app, "").unwrap_or_default()])?;
    Ok(Json(json!({"available": comp::available(&app).await, "installed": php::versions(&app), "mariadb": mysql::installed(&app), "phpmyadmin": pma::installed(&app), "roundcube": services::roundcube::installed(&app), "roundcube_version": services::roundcube::version(&app), "runtime": comp::runtime_ok(), "external_mysql": mysql::external(&app), "jobs": app.jobs_json(), "used": used, "runtimes": services::runtimes::list(&app).await})))
}
pub async fn install(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    ctx.admin()?;
    let n = b.s("name");
    if !comp::known(&n) {
        return Err(bad("Unknown component"));
    }
    if app.job_running(&n) {
        return Err(bad("This installation is already running"));
    }
    ctx.log(&app, "component.install", &n);
    comp::spawn_install(&app, n);
    ok()
}
pub async fn uninstall(State(app): State<S>, ctx: Ctx, Path(name): Path<String>) -> R {
    ctx.admin()?;
    if name == "roundcube" && services::roundcube::installed(&app) {
        services::roundcube::remove(&app).await.map_err(|_| bad("Webmail is still in use. Try again in a moment."))?;
        ctx.log(&app, "component.remove", &name);
        return ok();
    }
    if name == "phpmyadmin" && pma::installed(&app) {
        pma::remove(&app).await.map_err(|_| bad("phpMyAdmin is still in use. Try again in a moment."))?;
        ctx.log(&app, "component.remove", &name);
        return ok();
    }
    if services::runtimes::known(&name) {
        if services::runtimes::system(&name) { return Err(bad("This language belongs to the system and cannot be removed here")) }
        if services::runtimes::version(&app, &name).is_none() { return Err(bad("This is not installed")) }
        if app.db.int("SELECT COUNT(*) FROM apps WHERE runtime=?", [&name])? > 0 { return Err(bad("Applications still use this version. Switch them to another one first.")) }
        services::runtimes::remove(&app, &name)?;
        ctx.log(&app, "component.remove", &name);
        return ok();
    }
    let v = name.strip_prefix("php-").filter(|v| php::versions(&app).iter().any(|x| x == v)).ok_or_else(|| bad("Only installed PHP versions can be removed"))?;
    // Websites on "default" follow the newest version, so they only block removing the last one.
    let last = php::versions(&app).len() == 1;
    if app.db.int("SELECT COUNT(*) FROM domains WHERE mode='php' AND kind<>'alias' AND (php_version=? OR (php_version='' AND ?))", params![v, last])? > 0 {
        return Err(bad("Websites still use this version. Switch them to another one first."));
    }
    app.php.reset_all();
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    #[cfg(windows)]
    std::fs::remove_dir_all(php::root(&app).join(v)).map_err(|_| bad("This version is still in use. Try again in a moment."))?;
    #[cfg(unix)]
    services::packages::remove(v).await.map_err(|e| bad(format!("{e:#}")))?;
    ctx.log(&app, "component.remove", &name);
    ok()
}

const KEYS: &[&str] = &[
    "need_2fa", "hostname", "server_ip", "ns1", "ns2", "backup_keep", "acme_staging", "mail_way", "smarthost", "smarthost_port", "smarthost_user", "mail_from", "mysql_mode", "mysql_host", "mysql_port", "mysql_user",
];
pub async fn settings(State(app): State<S>, ctx: Ctx) -> R {
    ctx.admin()?;
    let mut v = serde_json::Map::new();
    for k in KEYS { v.insert(k.to_string(), app.db.setting(k).into()); }
    // Numbers and switches are always told as they are in force.
    for n in options::ALL { v.insert(n.key.into(), n.get().into()); }
    for (k, _, _) in options::SWITCHES { v.insert(k.to_string(), if options::on(&app, k) { "1" } else { "0" }.into()); }
    v.insert("ai_access".into(), super::ai::access(&app).into());
    for k in ["guard", "shield"] { v.insert(k.into(), match app.db.setting(k) { x if x.is_empty() => "on".into(), x => x.into() }); }
    for (k, first) in [("scan_upload", true), ("scan_daily", true), ("scan_auto", false)] { let x = app.db.setting(k); v.insert(k.into(), (if x.is_empty() { first } else { x == "1" }).into()); }
    v.insert("php_exec".into(), (app.db.setting("php_exec") == "1").into());
    let c = &app.cfg;
    Ok(Json(json!({"settings": v, "address": super::brand::describe(&app, services::brand::root(&app)), "config": {"bind": c.bind, "panel_port": c.panel_port, "panel_tls": c.panel_tls, "http_port": c.http_port, "https_port": c.https_port, "ftp_port": c.ftp_port, "dns_port": c.dns_port, "smtp_port": c.smtp_port, "submission_port": c.submission_port, "smtps_port": c.smtps_port, "pop3_port": c.pop3_port, "pop3s_port": c.pop3s_port, "imap_port": c.imap_port, "imaps_port": c.imaps_port, "mysql_port": c.mysql_port, "data_dir": c.data_dir}, "version": services::update::VERSION})))
}
pub async fn save_settings(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    ctx.admin()?;
    if options::check(&b)? { ctx.in_person()? }
    if b.has("backup_keep") && !(1..=1000).contains(&b.i("backup_keep")) { return Err(bad("Enter a whole number between 1 and 1000")) }
    if b.has("smarthost_port") && !b.s("smarthost_port").is_empty() && !(1..=65535).contains(&b.i("smarthost_port")) { return Err(bad("The port is not valid")) }
    if b.has("mail_way") && !["direct", "relay", "off"].contains(&b.s("mail_way").as_str()) { return Err(bad("Unknown value")) }
    let ip = b.s("server_ip");
    if !ip.is_empty() && ip.parse::<std::net::IpAddr>().is_err() {
        return Err(bad("The server IP address is not valid"));
    }
    for k in ["hostname", "ns1", "ns2", "smarthost"] {
        let v = b.s(k);
        if !v.is_empty() && !services::dns::valid_name(&v) {
            return Err(bad(format!("{v} is not a valid host name")));
        }
    }
    let from = b.s("mail_from");
    if !from.is_empty() && !services::mail::valid_address(&from) {
        return Err(bad("Enter a full email address for the sender"));
    }
    let switching = b.has("mysql_mode") && (b.s("mysql_mode") == "external") != mysql::external(&app);
    if switching {
        if app.db.int("SELECT COUNT(*) FROM databases", [])? > 0 {
            return Err(bad("Databases already exist on the current server. Delete them before switching servers."));
        }
        mysql::stop(&app).await;
        app.db.set_setting("mysql_pass", "")?;
    }
    let old_name = app.db.setting("hostname");
    let mut changed = vec![];
    for k in KEYS.iter().copied().chain(options::ALL.iter().map(|n| n.key)).chain(options::SWITCHES.iter().map(|s| s.0)).filter(|k| b.has(k)) {
        if app.db.setting(k) != b.s(k) { changed.push(k) }
        app.db.set_setting(k, &b.s(k))?;
    }
    options::load(&app);
    // Programs that wait for work were started with the old values.
    if changed.iter().any(|k| k.starts_with("php_")) { app.php.reset_all() }
    // Empty password fields mean "leave unchanged".
    if let Some(p) = b["smarthost_pass"].as_str().filter(|p| !p.is_empty()) {
        app.db.set_setting("smarthost_pass", &app.vault.seal(p))?;
    }
    if mysql::external(&app) {
        if let Some(p) = b["mysql_pass"].as_str().filter(|p| !p.is_empty()) {
            app.db.set_setting("mysql_pass", &app.vault.seal(p))?;
        }
    }
    app.guard.reload(&app);
    ctx.log(&app, "settings.update", changed.join(", "));
    if b.has("hostname") { super::brand::follow_hostname(&app, &old_name)? }
    ok()
}
pub async fn test_mysql(State(app): State<S>, ctx: Ctx) -> R {
    ctx.admin()?;
    Ok(Json(json!({"version": mysql::test(&app).await?})))
}

pub async fn audit(State(app): State<S>, ctx: Ctx, Query(q): Query<Value>) -> R {
    ctx.admin()?;
    let find = format!("%{}%", q.s("q"));
    let before = if q.i("before") > 0 { q.i("before") } else { i64::MAX };
    Ok(Json(json!(app.db.rows("SELECT * FROM audit WHERE id<?1 AND (actor LIKE ?2 OR action LIKE ?2 OR detail LIKE ?2 OR ip LIKE ?2) ORDER BY id DESC LIMIT 100", params![before, find])?)))
}

pub async fn ip_rules(State(app): State<S>, ctx: Ctx) -> R {
    ctx.admin()?;
    Ok(Json(json!({"rules": app.db.rows("SELECT * FROM ip_rules ORDER BY id DESC", [])?, "you": ctx.ip})))
}
pub async fn add_ip_rule(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    ctx.admin()?;
    let c = b.s("cidr");
    let (net, len) = state::parse_cidr(&c).ok_or_else(|| bad("Enter an address such as 203.0.113.7 or a range such as 203.0.113.0/24"))?;
    let me: std::net::IpAddr = ctx.ip.parse().map_err(|_| bad("Your own address is unknown"))?;
    let allow = b["kind"] == "allow";
    if allow && len < if net.is_ipv4() { 8 } else { 16 } { return Err(bad("This range is too large to be trusted")) }
    if !allow && state::in_net(me, net, len) || !allow && state::in_net("127.0.0.1".parse().unwrap(), net, len) {
        return Err(bad("This would block your own connection"));
    }
    app.db.exec("INSERT INTO ip_rules(cidr,note,kind) VALUES(?1,?2,?3) ON CONFLICT(cidr) DO UPDATE SET note=?2,kind=?3", params![c, b.s("note"), if allow { "allow" } else { "block" }])?;
    app.reload_denied();
    app.guard.reload(&app);
    ctx.log(&app, if allow { "firewall.allow" } else { "firewall.block" }, &c);
    ok()
}
pub async fn delete_ip_rule(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    ctx.admin()?;
    app.db.exec("DELETE FROM ip_rules WHERE id=?", [id])?;
    app.reload_denied();
    app.guard.reload(&app);
    ctx.log(&app, "firewall.unblock", "");
    ok()
}
/// The protection against floods, with the addresses it has blocked by itself.
pub async fn guard(State(app): State<S>, ctx: Ctx) -> R {
    ctx.admin()?;
    Ok(Json(services::guard::status(&app)))
}
/// Keep what has just been chosen.
pub async fn set_guard(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    ctx.admin()?;
    ctx.in_person()?;
    if !(20..=5000).contains(&b.i("conns")) || !(10..=5000).contains(&b.i("rate")) { return Err(bad("Connections are between 20 and 5000, requests per second between 10 and 5000")) }
    for (k, v) in [("guard", if b.b("on") { "on".to_string() } else { "off".into() }), ("guard_conns", b.i("conns").to_string()), ("guard_rate", b.i("rate").to_string())] { app.db.set_setting(k, &v)?; }
    if b.has("known") { app.db.set_setting("guard_known", if b.b("known") { "1" } else { "0" })?; }
    if b.has("ssh") { app.db.set_setting("guard_ssh", if b.b("ssh") { "1" } else { "0" })?; }
    app.guard.reload(&app);
    #[cfg(unix)]
    services::guard::kernel::send(&app, services::guard::kernel::Order::Reload);
    ctx.log(&app, "guard.settings", if b.b("on") { "on" } else { "off" });
    ok()
}
pub async fn unblock(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    ctx.admin()?;
    let ip = b.s("ip").parse::<std::net::IpAddr>().map_err(|_| bad("The address is not valid"))?;
    services::guard::lift(&app, ip);
    ctx.log(&app, "firewall.unblock", b.s("ip"));
    ok()
}

/// When the server page was last open. Nobody watching means fewer samples and less work.
static WATCHED: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
/// Sample CPU, memory, disk and network every three seconds while the server page is open, else every fifteen.
pub async fn monitor(app: S) {
    let mut s = sysinfo::System::new();
    let mut net = sysinfo::Networks::new_with_refreshed_list();
    let (mut last, mut average) = (std::time::Instant::now(), super::dashboard::Average::default());
    let mut disks = sysinfo::Disks::new_with_refreshed_list();
    loop {
        net.refresh(true);
        let gone = last.elapsed().as_secs_f64().max(0.1);
        last = std::time::Instant::now();
        let (rx, tx) = net.iter().filter(|(n, _)| n.as_str() != "lo").fold((0.0, 0.0), |a, (_, d)| (a.0 + d.received() as f64 / gone, a.1 + d.transmitted() as f64 / gone));
        s.refresh_cpu_usage();
        s.refresh_memory();
        disks.refresh(true);
        let disk = disks.iter().filter(|d| app.cfg.data_dir.starts_with(d.mount_point())).max_by_key(|d| d.mount_point().as_os_str().len());
        let (cpu, mem) = (s.global_cpu_usage(), s.used_memory() as f32 * 100.0 / s.total_memory().max(1) as f32);
        {
            let mut m = app.metrics.write().unwrap();
            m.now = json!({"cpu": cpu, "cores": s.cpus().len(), "mem_used": s.used_memory(), "mem_total": s.total_memory(), "disk_total": disk.map(|d| d.total_space()), "disk_free": disk.map(|d| d.available_space()),
                "uptime": sysinfo::System::uptime(), "os": sysinfo::System::long_os_version(), "host": sysinfo::System::host_name()});
            m.history.push_back((chrono::Utc::now().timestamp(), cpu, mem, rx.round(), tx.round()));
            if m.history.len() > 100 {
                m.history.pop_front();
            }
        }
        let full = disk.map(|d| (d.total_space() - d.available_space()) as f64 * 100.0 / d.total_space().max(1) as f64).unwrap_or(0.0);
        average.add(&app, chrono::Utc::now().timestamp(), [cpu as f64, mem as f64, full, rx, tx]);
        let watched = chrono::Utc::now().timestamp() - WATCHED.load(std::sync::atomic::Ordering::Relaxed) < 60;
        tokio::time::sleep(std::time::Duration::from_secs(if watched { 3 } else { 15 })).await;
    }
}

/// Housekeeping that keeps limits current.
pub async fn upkeep(app: S) {
    let mut n = 0u32;
    let mut ledger = super::dashboard::Ledger::default();
    loop {
        ledger.round(&app);
        app.php.reap();
        if n % 2 == 0 {
            web::check_bandwidth(&app);
        }
        if n % 10 == 0 {
            app.refresh_usage().await;
        }
        services::schedule::tick(&app);
        services::scan::tick(&app);
        services::scan::fresh(&app);
        services::shield::flush(&app);
        if n % 10 == 8 { services::lists::tick(&app); }
        if n % 20 == 1 { super::moves::tick(&app); }
        if n % 2 == 1 { services::slow::tick(&app); }
        if n % 20 == 12 || services::report::testing() { services::report::tick(&app); }
        if n % 10 == 3 { services::quota::check(&app); }
        if n % 10 == 5 { services::apps::trim_logs(&app); }
        // Attacks write many lines. The newest 300000 stay.
        if n % 100 == 7 {
            services::shield::tidy(&app);
            let _ = app.db.exec("DELETE FROM audit WHERE id<(SELECT MAX(id) FROM audit)-300000", []);
            let _ = app.db.exec("DELETE FROM logins WHERE at<? OR (ok=0 AND id<(SELECT MAX(id) FROM logins)-100000)", [chrono::Utc::now().timestamp() - options::LOGIN_DAYS.days()]);
            let _ = app.db.exec("DELETE FROM audit WHERE at<datetime('now',?)", [format!("-{} days", options::AUDIT_DAYS.get())]);
        }
        #[cfg(unix)]
        crate::os::trim();
        n = n.wrapping_add(1);
        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
    }
}
