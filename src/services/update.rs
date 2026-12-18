//! Updating the panel from its own pages. The current program is kept, together with a copy of the
//! database and the settings, before anything changes. If the new program does not report back
//! within 90 seconds, a helper outside the panel puts the old program back and starts it again.
use crate::{db::J, state::S};
use anyhow::{bail, Context};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The systemd service this panel runs in, read from its own control group, so that a second panel
/// on the same machine never restarts the other one.
fn unit() -> Option<String> {
    let c = std::fs::read_to_string("/proc/self/cgroup").ok()?;
    let name = c.lines().find_map(|l| l.rsplit('/').find(|p| p.ends_with(".service")))?;
    name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.@".contains(&b)).then(|| name.to_string())
}
const KEEP: usize = 3;

fn dir(app: &S) -> PathBuf { app.cfg.data_dir.join("updates") }

/// "0.10.2" is newer than "0.9.7".
pub fn newer(a: &str, b: &str) -> bool {
    let p = |s: &str| s.trim_start_matches('v').split(['.', '-', '+']).take(3).map(|x| x.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    p(a) > p(b)
}

/// Earlier versions that can be put back, newest first.
pub fn kept(app: &S) -> Vec<Value> {
    let mut v: Vec<Value> = std::fs::read_dir(dir(app)).into_iter().flatten().flatten().filter(|e| e.path().join("sorapanel").is_file() && e.path().join("info.json").is_file()).map(|e| {
        let n = e.file_name().to_string_lossy().to_string();
        let info: Value = std::fs::read(e.path().join("info.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        json!({"id": n, "version": info.s("version"), "at": info.i("at")})
    }).collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.i("at")));
    v
}

pub fn supported() -> Result<(), &'static str> {
    if !cfg!(unix) { return Err("Updates from the panel work on Linux") }
    if std::env::var_os("INVOCATION_ID").is_none() || unit().is_none() { return Err("Updates from the panel need the panel to run as a system service") }
    #[cfg(unix)]
    if unsafe { libc::geteuid() } != 0 { return Err("The panel must run as root to update itself") }
    Ok(())
}

/// What the update address offers: {"version", "url", "sha256", "notes"}.
pub async fn check(app: &S) -> anyhow::Result<Value> {
    let url = app.db.setting("update_url");
    anyhow::ensure!(url.starts_with("https://"), "Set an update address that starts with https:// first");
    let j: Value = app.http.get(&url).send().await?.error_for_status()?.json().await.context("the update address did not answer with a version description")?;
    let ok = !j.s("version").is_empty() && j.s("url").starts_with("https://") && j.s("sha256").len() == 64 && j.s("sha256").bytes().all(|b| b.is_ascii_hexdigit());
    anyhow::ensure!(ok, "the version description needs version, an https url and a sha256");
    let out = json!({"version": j.s("version"), "url": j.s("url"), "sha256": j.s("sha256").to_lowercase(), "notes": j.s("notes").chars().take(4000).collect::<String>(), "checked": chrono::Utc::now().timestamp()});
    app.db.set_setting("update_latest", &out.to_string())?;
    Ok(out)
}

/// Download the version that `check` found, compare its checksum, install it.
pub async fn from_address(app: &S) -> anyhow::Result<()> {
    let l: Value = serde_json::from_str(&app.db.setting("update_latest")).unwrap_or_default();
    anyhow::ensure!(!l.s("url").is_empty(), "Look for a new version first");
    app.job("update", "running", 10, "Downloading");
    let data = app.http.get(l.s("url")).send().await?.error_for_status()?.bytes().await?;
    anyhow::ensure!(crate::secret::sha256(&data) == l.s("sha256"), "the download does not match its checksum");
    install(app, &data).await
}

/// A package from the update address or an upload: the program itself or a .tar.gz that holds it.
pub async fn install(app: &S, data: &[u8]) -> anyhow::Result<()> {
    supported().map_err(|e| anyhow::anyhow!(e))?;
    let work = dir(app).join("incoming");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work)?;
    app.job("update", "running", 30, "Checking the package");
    let program = if data.starts_with(b"\x7fELF") {
        let p = work.join("sorapanel");
        std::fs::write(&p, data)?;
        p
    } else if data.starts_with(&[0x1f, 0x8b]) {
        std::fs::write(work.join("package.tar.gz"), data)?;
        let out = super::command(Path::new("/usr/bin/tar")).arg("-xzf").arg(work.join("package.tar.gz")).arg("-C").arg(&work).arg("--no-same-owner").output().await?;
        anyhow::ensure!(out.status.success(), "the package could not be unpacked");
        walkdir::WalkDir::new(&work).max_depth(3).into_iter().flatten().find(|e| e.file_name() == "sorapanel" && e.file_type().is_file()).map(|e| e.into_path())
            .context("the package holds no program named sorapanel")?
    } else {
        bail!("this is not a SORA PANEL package. Upload sorapanel-linux-x86_64.tar.gz or the program itself")
    };
    #[cfg(unix)]
    { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))?; }
    let out = tokio::time::timeout(std::time::Duration::from_secs(15), super::command(&program).arg("--version").output()).await.context("the new program does not answer")??;
    let said = String::from_utf8_lossy(&out.stdout).to_string();
    let version = said.trim().strip_prefix("sorapanel ").context("the new program does not run on this server")?.to_string();

    app.job("update", "running", 55, "Keeping the current version");
    let exe = std::env::current_exe()?;
    let now = chrono::Utc::now();
    let keep = dir(app).join(format!("{}-{VERSION}", now.format("%Y%m%d-%H%M%S")));
    std::fs::create_dir_all(&keep)?;
    std::fs::copy(&exe, keep.join("sorapanel"))?;
    let db = keep.join("panel.db");
    app.db.exec(&format!("VACUUM INTO '{}'", db.to_string_lossy().replace('\'', "''")), [])?;
    for f in ["secret.key"] { let _ = std::fs::copy(app.cfg.data_dir.join(f), keep.join(f)); }
    if let Some(c) = config_file() { let _ = std::fs::copy(&c, keep.join("config.toml")); }
    std::fs::write(keep.join("info.json"), json!({"version": VERSION, "at": now.timestamp(), "next": version}).to_string())?;
    for old in kept(app).into_iter().skip(KEEP) { let _ = std::fs::remove_dir_all(dir(app).join(old.s("id"))); }

    app.job("update", "running", 80, "Installing");
    let staged = dir(app).join("next");
    std::fs::copy(&program, &staged)?;
    let _ = std::fs::remove_dir_all(&work);
    app.audit("system", "update.install", &format!("{VERSION} -> {version}"), "");
    restart(app, &keep, &staged, false)
}

/// Put an earlier version back.
pub fn rollback(app: &S, id: &str) -> anyhow::Result<()> {
    supported().map_err(|e| anyhow::anyhow!(e))?;
    anyhow::ensure!(!id.contains(['/', '\\']) && !id.starts_with('.') && !id.is_empty(), "unknown version");
    let from = dir(app).join(id);
    anyhow::ensure!(from.join("sorapanel").is_file(), "this version is not kept any more");
    let staged = dir(app).join("next");
    std::fs::copy(from.join("sorapanel"), &staged)?;
    app.audit("system", "update.rollback", id, "");
    restart(app, &from, &staged, true)
}

fn config_file() -> Option<PathBuf> {
    let a: Vec<String> = std::env::args().collect();
    a.iter().position(|x| x == "--config").and_then(|i| a.get(i + 1)).map(PathBuf::from)
}

/// A helper that systemd keeps apart from the panel (which may not write to /usr) puts the new program
/// in place in one step, restarts the panel and waits for the sign that it works. Without that sign
/// it puts the kept program back.
fn restart(app: &S, keep: &Path, next: &Path, with_data: bool) -> anyhow::Result<()> {
    let ok = dir(app).join("started");
    let _ = std::fs::remove_file(&ok);
    std::fs::write(dir(app).join("pending"), keep.to_string_lossy().as_bytes())?;
    let exe = std::env::current_exe()?;
    let q = |p: &Path| format!("'{}'", p.to_string_lossy().replace('\'', "'\\''"));
    let unit = unit().ok_or_else(|| anyhow::anyhow!("the service of the panel is not known"))?;
    // Going back also puts the panel database, key and settings of that moment back, while the panel is stopped.
    let data = if with_data {
        let d = &app.cfg.data_dir;
        let mut s = format!("systemctl stop {unit}; cp {kdb} {db}.back && rm -f {db}-wal {db}-shm && mv {db}.back {db}; ", kdb = q(&keep.join("panel.db")), db = q(&d.join("panel.db")));
        if keep.join("secret.key").is_file() { s += &format!("cp {} {}; ", q(&keep.join("secret.key")), q(&d.join("secret.key"))) }
        if let (Some(c), true) = (config_file(), keep.join("config.toml").is_file()) { s += &format!("cp {} {}; ", q(&keep.join("config.toml")), q(&c)) }
        s
    } else { String::new() };
    let script = format!(
        "sleep 2; {data}cp {next} {exe}.new && chmod 755 {exe}.new && mv {exe}.new {exe} || exit 1; rm -f {next}; systemctl restart {unit}; i=0; while [ $i -lt 45 ]; do sleep 2; [ -f {ok} ] && exit 0; i=$((i+1)); done; \
         cp {old} {exe}.back && mv {exe}.back {exe}; rm -f {pending}; systemctl restart {unit}",
        ok = q(&ok), next = q(next), old = q(&keep.join("sorapanel")), exe = q(&exe), pending = q(&dir(app).join("pending"))
    );
    let s = std::process::Command::new("systemd-run").args(["--quiet", "--collect", "--unit", &format!("sorapanel-update-{}", chrono::Utc::now().timestamp()), "/bin/sh", "-c", &script]).status()?;
    anyhow::ensure!(s.success(), "the restart could not be scheduled");
    app.job("update", "running", 95, "Restarting the panel");
    Ok(())
}

/// Called once the panel is ready: tells the helper that the new version works.
pub fn started(app: &S) {
    let p = dir(app).join("pending");
    if p.exists() {
        let _ = std::fs::write(dir(app).join("started"), VERSION);
        let _ = std::fs::remove_file(&p);
        app.audit("system", "update.done", VERSION, "");
    }
}

#[cfg(test)]
#[test]
fn versions() {
    assert!(newer("0.2.0", "0.1.9"));
    assert!(newer("0.10.0", "0.9.9"));
    assert!(newer("v1.0.0", "0.99.0"));
    assert!(!newer("0.2.0", "0.2.0"));
    assert!(!newer("0.1.0", "0.2.0"));
}
