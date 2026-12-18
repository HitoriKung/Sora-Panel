//! SORA PANEL as a systemd service: it starts with the server.
//!
//!   sorapanel service install [--local] | uninstall | start | stop | status
//!
//! The program goes to /usr/local/bin, its settings to /etc/sorapanel and all data to
//! /var/lib/sorapanel. It runs as root, because it has to act as each customer's own user, but with
//! only the rights it needs: the system itself is read-only to it and to every website.
use crate::{config::Config, os};
use anyhow::{bail, Context};
use std::{os::unix::fs::PermissionsExt, path::Path, process::Command};

const EXE: &str = "/usr/local/bin/sorapanel";
const CONFIG: &str = "/etc/sorapanel/config.toml";
const DATA: &str = "/var/lib/sorapanel";
const UNIT: &str = "/etc/systemd/system/sorapanel.service";

fn unit(data: &Path) -> String {
    format!(r#"[Unit]
Description=SORA PANEL web hosting control panel
After=network-online.target
Wants=network-online.target

[Service]
ExecStart={EXE} --config {CONFIG}
Restart=on-failure
RestartSec=5
TimeoutStopSec=60
KillMode=mixed
# The panel divides processor time and memory between the accounts by itself.
Delegate=yes
TasksMax=infinity
LimitNOFILE=1048576
OOMPolicy=continue
# What neither the panel nor a customer's program can do.
NoNewPrivileges=yes
ProtectSystem=strict
ReadWritePaths={}
ProtectHome=yes
PrivateTmp=yes
PrivateDevices=yes
ProtectProc=invisible
ProtectClock=yes
ProtectHostname=yes
ProtectKernelModules=yes
ProtectKernelLogs=yes
RestrictSUIDSGID=yes
RestrictRealtime=yes
LockPersonality=yes
CapabilityBoundingSet=CAP_CHOWN CAP_DAC_OVERRIDE CAP_DAC_READ_SEARCH CAP_FOWNER CAP_KILL CAP_NET_BIND_SERVICE CAP_SETGID CAP_SETUID CAP_SYS_PTRACE

[Install]
WantedBy=multi-user.target
"#, data.display())
}

pub fn cli(args: &[String], _: &Path) -> anyhow::Result<()> {
    match args.first().map(|s| s.as_str()) {
        Some("install") => install(args.iter().any(|a| a == "--local")),
        Some("uninstall") => uninstall(),
        Some(a @ ("start" | "stop" | "restart")) => { need_root()?; run(&[a, "sorapanel"]) }
        Some("status") => {
            let o = Command::new("systemctl").args(["is-active", "sorapanel"]).output()?;
            println!("SORA PANEL service: {}", String::from_utf8_lossy(&o.stdout).trim());
            Ok(())
        }
        _ => bail!("use: sorapanel service install [--local] | uninstall | start | stop | restart | status"),
    }
}
fn need_root() -> anyhow::Result<()> { if os::root() { Ok(()) } else { bail!("this needs root: put sudo in front of the command") } }
fn run(args: &[&str]) -> anyhow::Result<()> {
    let o = Command::new("systemctl").args(args).output().context("systemctl")?;
    if !o.status.success() { bail!("systemctl {}: {}", args.join(" "), String::from_utf8_lossy(&o.stderr).trim()) }
    Ok(())
}
fn write(p: &str, text: &[u8], mode: u32) -> anyhow::Result<()> {
    let tmp = format!("{p}.new");
    std::fs::write(&tmp, text).with_context(|| p.to_string())?;
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(mode))?;
    Ok(std::fs::rename(&tmp, p)?)
}

fn install(local: bool) -> anyhow::Result<()> {
    need_root()?;
    if !Path::new("/run/systemd/system").exists() { bail!("this server does not run systemd") }
    if !Path::new("/sys/fs/cgroup/cgroup.controllers").exists() { bail!("this server is too old: it has no cgroups version 2. Use Debian 13 or Ubuntu 24.04") }
    let me = std::env::current_exe()?;
    if me != Path::new(EXE) { write(EXE, &std::fs::read(&me)?, 0o755)? }
    let dir = Path::new(CONFIG).parent().unwrap();
    std::fs::create_dir_all(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755))?;
    std::fs::create_dir_all(DATA)?;
    if !Path::new(CONFIG).exists() {
        let c = Config { data_dir: DATA.into(), bind: if local { "127.0.0.1" } else { "0.0.0.0" }.into(), panel_tls: !local, ..Default::default() };
        let head = "# SORA PANEL configuration. After a change: systemctl restart sorapanel\n# bind = \"0.0.0.0\" serves the internet, \"127.0.0.1\" keeps everything on this server.\n\n";
        write(CONFIG, format!("{head}{}", toml::to_string(&c)?).as_bytes(), 0o600)?;
    }
    let cfg = Config::load(Path::new(CONFIG)).context(CONFIG)?;
    free_dns_port(&cfg)?;
    write(UNIT, unit(&cfg.data_dir).as_bytes(), 0o644)?;
    run(&["daemon-reload"])?;
    run(&["enable", "sorapanel"])?;
    run(&["restart", "sorapanel"])?;
    std::thread::sleep(std::time::Duration::from_secs(3));
    if run(&["is-active", "--quiet", "sorapanel"]).is_err() { bail!("the panel did not stay up. The reason is shown by: journalctl -u sorapanel -n 30") }

    let scheme = if cfg.panel_tls { "https" } else { "http" };
    println!("\nSORA PANEL is running and starts with the server.\n");
    if cfg.bind == "127.0.0.1" {
        println!("  It can only be reached from this server. From your computer, open a tunnel:\n  ssh -L {0}:127.0.0.1:{0} root@<this server>\n  and then {scheme}://localhost:{0}", cfg.panel_port);
    } else {
        let ip = if cfg.bind == "0.0.0.0" || cfg.bind == "::" { address().unwrap_or("<address of this server>".into()) } else { cfg.bind.clone() };
        println!("  Open {scheme}://{ip}:{}", cfg.panel_port);
        if cfg.panel_tls { println!("  The browser warns about the certificate until the server has a name with one of its own. That is normal.") }
    }
    if let Ok(c) = std::fs::read_to_string(cfg.data_dir.join("setup-code.txt")) { println!("  Setup code: {}", c.trim()) }
    println!("\n  Settings: {CONFIG}\n  Data:     {}\n  Log:      journalctl -u sorapanel", cfg.data_dir.display());
    Ok(())
}
/// The address this server uses to reach the internet. Nothing is sent.
fn address() -> Option<String> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    Some(s.local_addr().ok()?.ip().to_string())
}
/// Ubuntu runs a small name server of its own on port 53, which the panel needs.
fn free_dns_port(cfg: &Config) -> anyhow::Result<()> {
    let drop = Path::new("/etc/systemd/resolved.conf.d/sorapanel.conf");
    if cfg.dns_port != 53 || drop.exists() || cfg.bind == "127.0.0.1" || run(&["is-active", "--quiet", "systemd-resolved"]).is_err() { return Ok(()) }
    std::fs::create_dir_all(drop.parent().unwrap())?;
    write(drop.to_str().unwrap(), b"# Added by SORA PANEL, whose DNS server needs port 53.\n[Resolve]\nDNSStubListener=no\n", 0o644)?;
    let link = Path::new("/etc/resolv.conf");
    if std::fs::read_link(link).map(|l| l.ends_with("stub-resolv.conf")).unwrap_or(false) {
        std::fs::remove_file(link)?;
        std::os::unix::fs::symlink("/run/systemd/resolve/resolv.conf", link)?;
    }
    run(&["restart", "systemd-resolved"])
}

fn uninstall() -> anyhow::Result<()> {
    need_root()?;
    if !Path::new(UNIT).exists() { bail!("the service is not installed") }
    run(&["disable", "--now", "sorapanel"])?;
    std::fs::remove_file(UNIT)?;
    run(&["daemon-reload"])?;
    println!("The service was removed. Your data in {DATA} and the settings in /etc/sorapanel were not touched.");
    Ok(())
}
