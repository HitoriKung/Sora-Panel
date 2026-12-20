mod api;
mod auth;
mod config;
mod db;
mod error;
mod jail;
mod os;
mod paths;
mod secret;
#[cfg(unix)]
mod sendmail;
#[cfg_attr(unix, path = "service_linux.rs")]
mod service;
mod services;
mod state;

use anyhow::Context;
use std::{future::Future, path::{Path, PathBuf}, sync::Arc};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(unix)]
    {
        if args.first().map(|a| a == "sendmail").unwrap_or(false) { return sendmail::main(&args[1..]) }
        os::start_up();
    }
    let cfg_path = PathBuf::from(args.iter().position(|a| a == "--config").and_then(|i| args.get(i + 1)).cloned().unwrap_or("config.toml".into()));
    let _ = services::tls::provider().install_default();
    match args.first().map(|a| a.as_str()) {
        Some("--version") | Some("version") => { println!("sorapanel {}", services::update::VERSION); Ok(()) }
        Some("service") => service::cli(&args[1..], &cfg_path),
        Some("reset-admin") => {
            let cfg = config::Config::load(&cfg_path).context("config.toml")?;
            reset_admin(&db::Db::open(&cfg.data_dir.join("panel.db"))?, args.get(1).filter(|a| !a.starts_with('-')).map(|s| s.as_str()).unwrap_or("admin"))
        }
        Some("decrypt-backup") => {
            let [from, key, to] = &args[1..] else { anyhow::bail!("use: sorapanel decrypt-backup <file.sora> <recovery key> <out.zip>") };
            services::drive::decrypt(key, Path::new(from), Path::new(to))?;
            println!("Saved as {to}");
            Ok(())
        }
        Some(a) if !a.starts_with("--") => anyhow::bail!("unknown command {a}. Known: service, reset-admin, decrypt-backup"),
        _ => serve(&cfg_path, false, asked_to_stop()),
    }
}

/// Ctrl+C, and on Linux the signal that systemd sends.
async fn asked_to_stop() {
    #[cfg(unix)]
    if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        tokio::select! { _ = s.recv() => {} _ = tokio::signal::ctrl_c() => {} }
        return;
    }
    let _ = tokio::signal::ctrl_c().await;
}

/// Run the panel until `stop` completes. As a service there is no console, so it logs to a file.
fn serve(config: &Path, quiet: bool, stop: impl Future<Output = ()>) -> anyhow::Result<()> {
    let cfg = config::Config::load(config).context("config.toml")?;
    for d in ["homes", "logs", "cache", "ssl", "runtime", "backups", "mail", "brands"] {
        std::fs::create_dir_all(cfg.data_dir.join(d))?;
    }
    #[cfg(unix)]
    os::folders(&cfg.data_dir)?;
    let log = tracing_subscriber::fmt().with_target(false).with_max_level(tracing::Level::INFO);
    if quiet {
        let f = cfg.logs().join("panel.log");
        if std::fs::metadata(&f).map(|m| m.len() > 10 << 20).unwrap_or(false) { let _ = std::fs::rename(&f, f.with_extension("old.log")); }
        log.with_ansi(false).with_writer(std::sync::Mutex::new(std::fs::OpenOptions::new().create(true).append(true).open(f)?)).init();
    } else {
        log.with_ansi(std::io::IsTerminal::is_terminal(&std::io::stdout())).init();
    }
    tokio::runtime::Builder::new_multi_thread().enable_all().build()?.block_on(panel(cfg, stop))
}

async fn panel(cfg: config::Config, stop: impl Future<Output = ()>) -> anyhow::Result<()> {
    let db = db::Db::open(&cfg.data_dir.join("panel.db"))?;
    services::bind_children();

    // One panel per data folder: the port doubles as the lock.
    let listener = tokio::net::TcpListener::bind((cfg.bind.as_str(), cfg.panel_port)).await.with_context(|| format!("panel port {} is not available", cfg.panel_port))?;
    db.exec("UPDATE cron_jobs SET last_status='interrupted' WHERE last_status='running'", [])?;
    db.exec("UPDATE backups SET status='failed', note='The panel was stopped during this backup' WHERE status='running'", [])?;
    db.exec("UPDATE backup_schedules SET status='failed', note='The panel was stopped during this backup' WHERE status='running'", [])?;
    db.exec("UPDATE deploy_runs SET status='failed', note='The panel was stopped during this update' WHERE status='running'", [])?;
    db.exec("UPDATE scans SET status='failed' WHERE status IN ('running','waiting')", [])?;
    db.exec("UPDATE cloud_backups SET status='failed', note='The panel was stopped during this upload' WHERE status='uploading'", [])?;
    for e in std::fs::read_dir(cfg.data_dir.join("cache"))?.flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        if ["up-", "ex-", "dump-", "restore-"].iter().any(|p| n.starts_with(p)) {
            let _ = std::fs::remove_file(e.path()).or_else(|_| std::fs::remove_dir_all(e.path()));
        }
    }

    let (log_tx, log_rx) = tokio::sync::mpsc::channel(50_000);
    let app = Arc::new(state::App {
        vault: secret::Vault::open(&cfg.data_dir.join("secret.key"))?,
        http: reqwest::Client::builder().user_agent("SoraPanel").connect_timeout(std::time::Duration::from_secs(15)).build()?,
        certs: services::tls::Certs::new()?,
        cfg,
        db,
        log_tx,
        sites: Default::default(),
        denied: Default::default(), guard: Default::default(),
        acme: Default::default(),
        php: Default::default(),
        services: Default::default(),
        apps: Default::default(),
        mail_sent: Default::default(),
        brands: Default::default(),
        panel: Default::default(),
        drive_token: Default::default(),
        drive_turn: Default::default(),
        api_calls: Default::default(), ai_codes: Default::default(),
        limits: Default::default(),
        jobs: Default::default(),
        usage: Default::default(),
        over_bandwidth: Default::default(),
        failures: Default::default(),
        basic_ok: Default::default(),
        pma: Default::default(),
        webmail: Default::default(),
        metrics: Default::default(),
        backup_turn: Default::default(), busy_users: Default::default(),
    });
    let fresh = app.db.int("SELECT COUNT(*) FROM users", [])? == 0;
    let code = api::code_file(&app);
    if fresh && !code.exists() { std::fs::write(&code, format!("{}\r\n", secret::random(12)))? }
    // Homes that were copied from another server get their owners back.
    for u in app.db.rows("SELECT id,username FROM users WHERE helper=0", [])? {
        use db::J;
        if let Err(e) = os::home(&app, u.i("id"), &u.s("username")) { tracing::warn!("home of {}: {e}", u.s("username")) }
    }
    #[cfg(unix)]
    {
        if !os::root() { tracing::warn!("the panel does not run as root: accounts are not separated from each other and have no limits") }
        for e in std::fs::read_dir(app.cfg.data_dir.join("run"))?.flatten() { let _ = std::fs::remove_file(e.path()); }
    }
    services::limits::refresh(&app); // groups that a killed panel left behind may carry old limits
    services::options::load(&app);
    app.reload_denied();
    app.guard.reload(&app);
    #[cfg(unix)]
    { tokio::spawn(services::guard::kernel::run(app.clone())); tokio::spawn(services::lists::watch(app.clone())); }
    services::shield::reload(&app);
    services::brand::reload(&app);
    services::tls::reload(&app);
    services::web::reload(&app);
    tokio::spawn(services::web::log_writer(app.clone(), log_rx));
    tokio::spawn(api::monitor(app.clone()));
    tokio::spawn(api::upkeep(app.clone()));
    tokio::spawn(services::tls::renew_loop(app.clone()));
    tokio::spawn(services::outbox::worker(app.clone()));
    { let a = app.clone(); tokio::task::spawn_blocking(move || services::dkim::ensure_all(&a)); }

    let a = app.clone();
    tokio::spawn(async move {
        for (n, _) in services::NAMES {
            if a.db.setting(&format!("off_{n}")) == "1" || (*n == "mysql" && !services::mysql::external(&a) && !services::mysql::installed(&a)) || (*n == "phpmyadmin" && !services::pma::installed(&a)) || (*n == "webmail" && !services::roundcube::installed(&a)) {
                continue;
            }
            let _ = services::start(&a, n).await;
        }
        services::runtimes::mend(&a);
        services::apps::start_all(&a);
    });

    services::update::started(&app);
    // Administrators hear about a new version once, after it has started.
    if app.db.setting("seen_version") != services::update::VERSION {
        if !app.db.setting("seen_version").is_empty() { services::notify::note_admins(&app, "good", &format!("The panel was updated to {}", services::update::VERSION), "", "update") }
        let _ = app.db.set_setting("seen_version", services::update::VERSION);
    }
    let scheme = if app.cfg.panel_tls { "https" } else { "http" };
    tracing::info!("SORA PANEL is ready on {scheme}://{}:{}", if app.cfg.bind == "0.0.0.0" { "localhost" } else { &app.cfg.bind }, app.cfg.panel_port);
    if fresh { tracing::info!("first start: open that address to set up the panel. From another computer it asks for the code in {}", code.display()) }
    if !app.cfg.panel_tls && app.cfg.bind.parse::<std::net::IpAddr>().map(|i| !i.is_loopback()).unwrap_or(false) {
        tracing::warn!("the panel is open to the network without HTTPS; set panel_tls = true in config.toml");
    }
    let router = api::router(app.clone());
    let tls = if app.cfg.panel_tls { Some(services::tls::acceptor(&app)?) } else { None };
    let _ = app.panel.set(router.clone());
    let serve = services::web::accept_loop(app.clone(), listener, tls, move |req, peer, secure| services::web::to_router(router.clone(), req, peer, secure));
    tokio::select! {
        _ = serve => {}
        _ = stop => {}
    }
    tracing::info!("stopping");
    #[cfg(unix)]
    services::guard::kernel::remove(&app).await;
    services::mysql::stop(&app).await;
    Ok(())
}

/// `sorapanel reset-admin [username]` for a lost password or phone.
fn reset_admin(db: &db::Db, name: &str) -> anyhow::Result<()> {
    let pass = secret::random(16);
    let n = db.exec("UPDATE users SET password=?,must_change=1,totp_enabled=0,totp_secret='',codes='[]',safety='{}',status='active' WHERE username=? AND role='admin'", [&secret::hash_password(&pass), name])?;
    anyhow::ensure!(n == 1, "no administrator named {name}");
    db.exec("DELETE FROM sessions WHERE user_id=(SELECT id FROM users WHERE username=?)", [name])?;
    println!("New password for {name}: {pass}");
    Ok(())
}
