pub mod apps;
pub mod backup;
pub mod schedule;
pub mod brand;
pub mod check;
pub mod commands;
pub mod components;
pub mod deploy;
pub mod discord;
pub mod cron;
pub mod dns;
pub mod drive;
pub mod fastcgi;
pub mod ftp;
pub mod guard;
pub mod patient;
pub mod imap;
pub mod limits;
pub mod mail;
pub mod dkim;
pub mod options;
pub mod outbox;
pub mod moving;
pub mod shield;
pub mod lists;
pub mod mysql;
pub mod notify;
pub mod passkey;
pub mod report;
pub mod slow;
pub mod push;
#[cfg(unix)]
pub mod packages;
pub mod php;
pub mod runtimes;
pub mod scan;
pub mod pma;
pub mod roundcube;
pub mod errors;
pub mod laravel;
pub mod quota;
pub mod update;
pub mod tls;
pub mod web;
pub mod wire;

use crate::state::S;
use serde_json::{json, Value};
use std::{collections::HashMap, sync::Mutex};

pub const NAMES: &[(&str, &str)] = &[
    ("web", "Web server (HTTP)"), ("websecure", "Web server (HTTPS)"), ("mysql", "MariaDB"), ("phpmyadmin", "phpMyAdmin"), ("webmail", "Webmail (Roundcube)"),
    ("ftp", "FTP server"), ("dns", "DNS server"), ("smtp", "SMTP server"), ("pop3", "POP3 server"), ("imap", "IMAP server"), ("cron", "Task scheduler"),
];

#[derive(Default)]
pub struct Manager(Mutex<HashMap<String, Svc>>);
struct Svc { handles: Vec<tokio::task::JoinHandle<()>>, error: String }

pub async fn start(app: &S, name: &str) -> Result<(), String> {
    stop(app, name).await;
    let r: anyhow::Result<Vec<tokio::task::JoinHandle<()>>> = match name {
        "web" => web::start(app, false).await,
        "websecure" => web::start(app, true).await,
        "phpmyadmin" => pma::start(app).await,
        "webmail" => roundcube::start(app).await,
        "ftp" => ftp::start(app).await,
        "dns" => dns::start(app).await,
        "smtp" => mail::start_smtp(app).await,
        "pop3" => mail::start_pop3(app).await,
        "imap" => imap::start(app).await,
        "cron" => Ok(vec![tokio::spawn(cron::run(app.clone()))]),
        "mysql" => mysql::start(app).await.map(|_| vec![]),
        _ => Err(anyhow::anyhow!("unknown service")),
    };
    let (handles, error) = match r { Ok(h) => (h, String::new()), Err(e) => (vec![], format!("{e:#}")) };
    let res = if error.is_empty() { Ok(()) } else { Err(error.clone()) };
    if let Err(e) = &res { tracing::warn!("service {name}: {e}") }
    app.services.0.lock().unwrap().insert(name.into(), Svc { handles, error });
    res
}

pub async fn stop(app: &S, name: &str) {
    if name == "mysql" { mysql::stop(app).await }
    let old = app.services.0.lock().unwrap().remove(name);
    if let Some(s) = old {
        for h in s.handles { h.abort(); let _ = h.await; }
    }
}

pub fn running(app: &S, name: &str) -> bool {
    status(app).as_array().into_iter().flatten().any(|s| s["name"] == name && s["running"] == true)
}
pub fn status(app: &S) -> Value {
    let c = &app.cfg;
    let m = app.services.0.lock().unwrap();
    NAMES.iter().filter(|(n, _)| *n != "webmail" || roundcube::installed(app)).map(|(n, label)| {
        let port = match *n {
            "web" => c.http_port, "websecure" => c.https_port, "ftp" => c.ftp_port, "dns" => c.dns_port,
            "smtp" => c.smtp_port, "pop3" => c.pop3_port, "imap" => c.imap_port, "mysql" => c.mysql_port, "phpmyadmin" => c.pma_port, "webmail" => c.webmail_port, _ => 0,
        };
        let s = m.get(*n);
        let running = if *n == "mysql" { mysql::running(app) } else { s.map(|s| !s.handles.is_empty() && s.handles.iter().all(|h| !h.is_finished())).unwrap_or(false) };
        json!({"name": n, "label": label, "port": port, "running": running, "error": if running { "" } else { s.map(|s| s.error.as_str()).unwrap_or("") }})
    }).collect()
}

/// Tie every child process to this one, so nothing survives a crash of the panel.
#[cfg(windows)]
pub fn bind_children() {
    use windows_sys::Win32::System::{JobObjects::*, Threading::GetCurrentProcess};
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() { return }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, &info as *const _ as *const _, std::mem::size_of_val(&info) as u32);
        if AssignProcessToJobObject(job, GetCurrentProcess()) == 0 { tracing::warn!("job object is unavailable; child processes may outlive a crash") }
        // the handle stays open for the life of the process on purpose
    }
}
/// On Linux each child asks for this itself, see os::child, and systemd cleans up after a crash.
#[cfg(not(windows))]
pub fn bind_children() {}

/// A child process that sees none of the panel's own environment.
pub fn command(program: &std::path::Path) -> tokio::process::Command {
    let mut c = tokio::process::Command::new(program);
    c.env_clear().kill_on_drop(true);
    for k in ["SystemRoot", "SystemDrive", "windir", "PATHEXT", "ComSpec", "NUMBER_OF_PROCESSORS", "PROCESSOR_ARCHITECTURE"] {
        if let Ok(v) = std::env::var(k) { c.env(k, v); }
    }
    #[cfg(windows)]
    {
        let root = std::env::var("SystemRoot").unwrap_or("C:\\Windows".into());
        c.env("PATH", format!("{root}\\System32;{root}"));
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    #[cfg(unix)]
    {
        c.env("PATH", "/usr/local/bin:/usr/bin:/bin").env("LANG", "C.UTF-8");
        crate::os::child(&mut c);
    }
    c
}
