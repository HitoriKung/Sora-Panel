//! Downloads PHP, MariaDB and phpMyAdmin from their official sites and checks the published SHA-256.
//! On Linux PHP and MariaDB are packages of the system instead, see packages.rs.
use crate::{db::J, paths, state::S};
use anyhow::{bail, Context};
use futures_util::StreamExt;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{io::Write, path::Path};

#[cfg(windows)]
const PHP_BASE: &str = "https://downloads.php.net/~windows/releases/";
#[cfg(windows)]
const MARIADB: &str = "https://downloads.mariadb.org/rest-api/mariadb/11.8/latest/";
const PMA_VERSION: &str = "https://www.phpmyadmin.net/home_page/version.json";
const PMA_FILES: &str = "https://files.phpmyadmin.net/phpMyAdmin/";
pub const WORDPRESS: &str = "https://wordpress.org/latest.zip";

#[cfg(windows)]
async fn php_releases(app: &S) -> anyhow::Result<Vec<Value>> {
    use serde_json::json;
    let j: Value = app.http.get(format!("{PHP_BASE}releases.json")).send().await?.error_for_status()?.json().await?;
    let mut out = vec![];
    for (branch, v) in j.as_object().context("unexpected release list")? {
        let Some((_, b)) = v.as_object().and_then(|o| o.iter().find(|(k, _)| k.starts_with("nts-") && k.ends_with("-x64"))) else { continue };
        if b["zip"]["path"].is_string() {
            out.push(json!({"branch": branch, "version": v["version"], "file": b["zip"]["path"], "size": b["zip"]["size"], "sha256": b["zip"]["sha256"]}));
        }
    }
    out.sort_by_key(|v| std::cmp::Reverse(v.s("branch").split('.').filter_map(|p| p.parse::<u32>().ok()).collect::<Vec<_>>()));
    Ok(out)
}
pub fn known(n: &str) -> bool {
    super::runtimes::known(n) || n == "mariadb" || n == "phpmyadmin" || n == "roundcube" || n.strip_prefix("php-").map(|v| !v.is_empty() && v.bytes().all(|c| c.is_ascii_digit() || c == b'.') && paths::valid_name(v)).unwrap_or(false)
}
/// PHP and MariaDB need the Visual C++ runtime, which a fresh Windows Server does not have.
pub fn runtime_ok() -> bool {
    if cfg!(unix) { return true }
    let root = std::env::var("SystemRoot").unwrap_or("C:\\Windows".into());
    ["vcruntime140.dll", "vcruntime140_1.dll", "msvcp140.dll"].iter().all(|f| Path::new(&root).join("System32").join(f).exists())
}
#[cfg(unix)]
pub async fn available(_: &S) -> Value { super::packages::available().await }
#[cfg(windows)]
pub async fn available(app: &S) -> Value {
    use serde_json::json;
    match php_releases(app).await {
        Ok(v) => json!({"php": v, "error": ""}),
        Err(e) => json!({"php": [], "error": format!("Could not reach downloads.php.net: {e}")}),
    }
}

pub async fn download(app: &S, job: &str, url: &str, sha: Option<&str>, to: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(to.parent().context("no folder")?)?;
    let res = app.http.get(url).send().await?.error_for_status()?;
    let total = res.content_length().unwrap_or(0);
    let part = to.with_extension("part");
    let mut f = std::fs::File::create(&part)?;
    let (mut h, mut n, mut s) = (Sha256::new(), 0u64, res.bytes_stream());
    while let Some(c) = s.next().await {
        let c = c?;
        h.update(&c);
        f.write_all(&c)?;
        n += c.len() as u64;
        let pct = (n * 80).checked_div(total).unwrap_or(0).min(80) as u8;
        app.job(job, "running", pct, format!("Downloading, {} MB", n >> 20));
    }
    drop(f);
    let got = hex::encode(h.finalize());
    if sha.map(|s| !s.eq_ignore_ascii_case(&got)).unwrap_or(false) {
        std::fs::remove_file(&part)?;
        bail!("the checksum does not match, so the download was discarded");
    }
    std::fs::rename(part, to)?;
    Ok(())
}

/// Extract a zip, refusing names that would leave `dest` and stopping at `max` bytes.
/// `strip` drops the single top folder many archives have. Returns the bytes written.
pub fn unzip(file: std::fs::File, dest: &Path, strip: bool, max: u64) -> anyhow::Result<u64> {
    use std::io::Read;
    let mut z = zip::ZipArchive::new(file).context("this is not a readable zip file")?;
    std::fs::create_dir_all(dest)?;
    let mut left = max;
    if z.len() > 200_000 {
        bail!("the archive has too many files");
    }
    for i in 0..z.len() {
        let mut e = z.by_index(i)?;
        if e.is_symlink() {
            continue;
        }
        let name = e.name()?.replace('\\', "/");
        let rel = if strip { name.split_once('/').map(|(_, r)| r.to_string()).unwrap_or_default() } else { name };
        if rel.trim_matches('/').is_empty() {
            continue;
        }
        let to = paths::target(dest, &rel).map_err(|er| anyhow::anyhow!("{}: {}", rel, er.message()))?;
        if e.is_dir() {
            std::fs::create_dir_all(&to)?;
            continue;
        }
        if let Some(p) = to.parent() {
            std::fs::create_dir_all(p)?;
        }
        let mut out = std::fs::File::create(&to)?;
        let n = std::io::copy(&mut (&mut e).take(left.saturating_add(1)), &mut out)?;
        if n > left {
            drop(out);
            let _ = std::fs::remove_file(&to);
            bail!("the archive needs more space than the account has left");
        }
        left -= n;
        #[cfg(unix)]
        if e.unix_mode().unwrap_or(0) & 0o100 != 0 {
            use std::os::unix::fs::PermissionsExt;
            out.set_permissions(std::fs::Permissions::from_mode(0o755))?;
        }
    }
    Ok(max - left)
}

pub async fn install(app: &S, what: &str) -> anyhow::Result<()> {
    if super::runtimes::known(what) { return super::runtimes::install(app, what).await }
    if what == "roundcube" { return super::roundcube::install(app).await }
    #[cfg(unix)]
    if what != "phpmyadmin" { return super::packages::install(app, what).await }
    let cache = app.cfg.data_dir.join("cache");
    #[cfg(windows)]
    let native = if let Some(branch) = what.strip_prefix("php-") {
        let r = php_releases(app).await?.into_iter().find(|r| r["branch"] == branch).context("this PHP version is not available")?;
        let f = r.s("file");
        Some((format!("{PHP_BASE}{f}"), r.s("sha256"), f, super::php::root(app).join(branch), false))
    } else if what == "mariadb" {
        let j: Value = app.http.get(MARIADB).send().await?.error_for_status()?.json().await?;
        let files = j["releases"].as_object().and_then(|o| o.values().next()).and_then(|r| r["files"].as_array()).context("unexpected release list")?;
        let f = files.iter().find(|f| f["file_name"].as_str().map(|n| n.ends_with("-winx64.zip")).unwrap_or(false)).context("no Windows build found")?;
        Some((f.s("file_download_url").replacen("http://", "https://", 1), f["checksum"].s("sha256sum"), f.s("file_name"), app.cfg.runtime().join("mariadb"), true))
    } else { None };
    #[cfg(unix)]
    let native = None;
    let (url, sha, file, dest, strip) = if let Some(n) = native {
        n
    } else if what == "phpmyadmin" {
        // Both may have been chosen together during the first setup.
        while app.jobs.lock().unwrap().iter().any(|(k, j)| k.starts_with("php-") && j.state == "running") {
            app.job(what, "running", 0, "Waiting for PHP");
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
        if super::php::versions(app).is_empty() {
            bail!("install a PHP version first")
        }
        let j: Value = app.http.get(PMA_VERSION).send().await?.error_for_status()?.json().await?;
        let v = j.s("version");
        if v.is_empty() || !v.bytes().all(|c| c.is_ascii_digit() || c == b'.') {
            bail!("unexpected release list")
        }
        let f = format!("phpMyAdmin-{v}-all-languages.zip");
        let url = format!("{PMA_FILES}{v}/{f}");
        let sum = app.http.get(format!("{url}.sha256")).send().await?.error_for_status()?.text().await?;
        (url, sum.split_whitespace().next().unwrap_or("").to_string(), f, super::pma::root(app), true)
    } else {
        bail!("unknown component")
    };
    if sha.len() != 64 || !paths::valid_name(&file) {
        bail!("the release list has no usable checksum");
    }
    let zip = cache.join(&file);
    download(app, what, &url, Some(&sha), &zip).await?;
    app.job(what, "running", 85, "Unpacking");
    if what == "mariadb" {
        super::stop(app, "mysql").await
    } else if what == "phpmyadmin" {
        super::stop(app, what).await;
        app.php.reset(super::web::PMA_ID)
    } else {
        app.php.reset_all()
    }
    // Unpack next to the target, then swap, so a failure leaves the old copy in place.
    let new = dest.with_extension("new");
    let _ = std::fs::remove_dir_all(&new);
    let (z, n) = (std::fs::File::open(&zip)?, new.clone());
    tokio::task::spawn_blocking(move || unzip(z, &n, strip, 4 << 30)).await??;
    if dest.exists() {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        std::fs::remove_dir_all(&dest).context("the old version is still in use; try again in a moment")?;
    }
    std::fs::rename(&new, &dest)?;
    let _ = std::fs::remove_file(zip);
    if what == "mariadb" {
        app.job(what, "running", 92, "Preparing the database server");
        super::start(app, "mysql").await.map_err(|e| anyhow::anyhow!(e))?;
    }
    if what == "phpmyadmin" {
        super::start(app, what).await.map_err(|e| anyhow::anyhow!(e))?;
    }
    Ok(())
}

pub fn spawn_install(app: &S, what: String) {
    app.job(&what, "running", 0, "Starting");
    let app = app.clone();
    tokio::spawn(async move {
        match install(&app, &what).await {
            Ok(_) => { app.job(&what, "done", 100, "Installed"); super::notify::note_admins(&app, "good", &format!("{what} was installed"), "", "software") }
            Err(e) => { super::notify::note_admins(&app, "bad", &format!("{what} could not be installed"), &format!("{e:#}"), "software"); app.job(&what, "failed", 0, format!("{e:#}")) }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn make(entries: &[(&str, &[u8])]) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("sora-z-{}.zip", rand::random::<u32>()));
        let mut z = zip::ZipWriter::new(std::fs::File::create(&p).unwrap());
        for (n, d) in entries {
            z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(d).unwrap();
        }
        z.finish().unwrap();
        p
    }
    #[test]
    fn zip_rules() {
        let out = std::env::temp_dir().join(format!("sora-o-{}", rand::random::<u32>()));
        let z = make(&[("top/a.txt", b"hello"), ("top/sub/b.txt", b"x")]);
        assert_eq!(unzip(std::fs::File::open(&z).unwrap(), &out, true, 100).unwrap(), 6);
        assert!(out.join("sub/b.txt").exists());
        assert!(unzip(std::fs::File::open(&z).unwrap(), &out, true, 3).is_err(), "must respect the size limit");
        let evil = make(&[("../evil.txt", b"x")]);
        assert!(unzip(std::fs::File::open(&evil).unwrap(), &out, false, 100).is_err());
        assert!(!out.parent().unwrap().join("evil.txt").exists());
        for f in [z, evil] {
            std::fs::remove_file(f).unwrap()
        }
        std::fs::remove_dir_all(out).unwrap();
    }
}
