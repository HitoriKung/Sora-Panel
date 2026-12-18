//! Copies of backups in Google Drive. Files are encrypted here, so Google only ever holds ciphertext.
//!
//! Sign in uses Google's flow for devices: the administrator types a short code on google.com, so the
//! panel needs no public address. The scope is drive.file, which shows the panel its own files only.
use super::backup;
use crate::{db::J, error::*, secret, state::S};
use aes_gcm::{aead::{Aead, KeyInit}, Aes256Gcm, Nonce};
use anyhow::{bail, Context};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use rand::RngCore;
use rusqlite::params;
use serde_json::{json, Value};
use std::{io::{Read, Write}, path::Path, time::{Duration, Instant}};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

const SCOPE: &str = "https://www.googleapis.com/auth/drive.file";
const STEP: u64 = 8 << 20;

fn url(host: &str, path: &str) -> String {
    // The test stands in for Google; release builds always talk to Google itself.
    #[cfg(debug_assertions)]
    if let Ok(b) = std::env::var("SORA_TEST_GOOGLE") { return format!("{b}{path}") }
    format!("https://{host}{path}")
}

// ---- Encryption ----
// Layout: "SORABAK1", 7 random bytes, then blocks of 1 MB plus their 16 byte tag. The nonce of a block
// is the random part, its number and a marker for the last one, so blocks cannot be moved or cut off.
const MAGIC: &[u8; 8] = b"SORABAK1";
const BLOCK: usize = 1 << 20;

fn cipher(key: &str) -> anyhow::Result<Aes256Gcm> {
    let k = B64.decode(key.trim()).ok().filter(|k| k.len() == 32).context("this is not a valid recovery key")?;
    Ok(Aes256Gcm::new_from_slice(&k).expect("32 bytes"))
}
pub fn valid_key(key: &str) -> bool { cipher(key).is_ok() }
fn new_key() -> String {
    let mut k = [0u8; 32];
    rand::rng().fill_bytes(&mut k);
    B64.encode(k)
}
fn nonce(prefix: &[u8], n: u32, last: bool) -> [u8; 12] {
    let mut v = [0u8; 12];
    v[..7].copy_from_slice(prefix);
    v[7..11].copy_from_slice(&n.to_be_bytes());
    v[11] = last as u8;
    v
}
/// Fill as much of the buffer as the file still has.
fn fill(r: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..])? { 0 => break, k => n += k }
    }
    Ok(n)
}
pub fn encrypt(key: &str, from: &Path, to: &Path) -> anyhow::Result<()> {
    let c = cipher(key)?;
    let mut r = std::io::BufReader::new(std::fs::File::open(from)?);
    let mut w = std::io::BufWriter::new(std::fs::File::create(to)?);
    let mut prefix = [0u8; 7];
    rand::rng().fill_bytes(&mut prefix);
    w.write_all(MAGIC)?;
    w.write_all(&prefix)?;
    let (mut cur, mut next) = (vec![0; BLOCK], vec![0; BLOCK]);
    let mut len = fill(&mut r, &mut cur)?;
    for n in 0.. {
        let more = fill(&mut r, &mut next)?;
        w.write_all(&c.encrypt(Nonce::from_slice(&nonce(&prefix, n, more == 0)), &cur[..len]).map_err(|_| anyhow::anyhow!("encryption failed"))?)?;
        if more == 0 { break }
        std::mem::swap(&mut cur, &mut next);
        len = more;
    }
    Ok(w.flush()?)
}
pub fn decrypt(key: &str, from: &Path, to: &Path) -> anyhow::Result<()> {
    let c = cipher(key)?;
    let mut r = std::io::BufReader::new(std::fs::File::open(from)?);
    let mut head = [0u8; 15];
    r.read_exact(&mut head).ok().filter(|_| &head[..8] == MAGIC).context("this is not an encrypted SORA PANEL backup")?;
    let mut w = std::io::BufWriter::new(std::fs::File::create(to)?);
    let (mut cur, mut next) = (vec![0; BLOCK + 16], vec![0; BLOCK + 16]);
    let mut len = fill(&mut r, &mut cur)?;
    for n in 0.. {
        let more = fill(&mut r, &mut next)?;
        w.write_all(&c.decrypt(Nonce::from_slice(&nonce(&head[8..], n, more == 0)), &cur[..len]).map_err(|_| anyhow::anyhow!("the recovery key does not fit this backup, or the file is damaged"))?)?;
        if more == 0 { break }
        std::mem::swap(&mut cur, &mut next);
        len = more;
    }
    Ok(w.flush()?)
}

// ---- Account ----
pub fn connected(app: &S) -> bool { !app.db.setting("drive_refresh").is_empty() }
/// The recovery key, made on first use.
pub fn key(app: &S) -> anyhow::Result<String> {
    let k = app.vault.unseal(&app.db.setting("drive_key"));
    if !k.is_empty() { return Ok(k) }
    let k = new_key();
    app.db.set_setting("drive_key", &app.vault.seal(&k))?;
    Ok(k)
}

fn reason(v: &Value) -> String {
    v["error_description"].as_str().or(v["error"]["message"].as_str()).or(v["error"].as_str()).unwrap_or("Google refused the request").to_string()
}
async fn form(app: &S, u: String, f: &[(&str, &str)]) -> anyhow::Result<(bool, Value)> {
    // Google wants these values as a form; the secret stays out of the address.
    let body = f.iter().map(|(k, v)| format!("{k}={}", percent_encoding::utf8_percent_encode(v, percent_encoding::NON_ALPHANUMERIC))).collect::<Vec<_>>().join("&");
    let r = app.http.post(u).header("content-type", "application/x-www-form-urlencoded").body(body).timeout(Duration::from_secs(30)).send().await.context("Google could not be reached")?;
    let good = r.status().is_success();
    Ok((good, r.json().await.unwrap_or(Value::Null)))
}

/// Ask Google for a code, then wait in the background until the administrator has typed it in.
pub async fn connect(app: &S, id: &str, secret: &str) -> Result<Value, E> {
    let (good, v) = form(app, url("oauth2.googleapis.com", "/device/code"), &[("client_id", id), ("scope", SCOPE)]).await.map_err(|e| bad(format!("{e:#}")))?;
    if !good { return Err(bad(format!("Google did not accept this client: {}", reason(&v)))) }
    let device = v.s("device_code");
    let (id, secret, a) = (id.to_string(), secret.to_string(), app.clone());
    let until = Instant::now() + Duration::from_secs(v.i("expires_in").clamp(60, 3600) as u64);
    let mut wait = v.i("interval").clamp(if cfg!(debug_assertions) { 1 } else { 5 }, 60) as u64;
    let run = secret::random(8);
    app.db.set_setting("drive_run", &run)?;
    app.job("drive", "running", 0, "Waiting for your approval at Google");
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(wait)).await;
            if a.db.setting("drive_run") != run { return } // a newer attempt took over
            if Instant::now() > until { return a.job("drive", "failed", 0, "The code has expired. Try again.") }
            let f = [("client_id", id.as_str()), ("client_secret", secret.as_str()), ("device_code", device.as_str()), ("grant_type", "urn:ietf:params:oauth:grant-type:device_code")];
            let Ok((good, v)) = form(&a, url("oauth2.googleapis.com", "/token"), &f).await else { continue };
            if good {
                let refresh = v.s("refresh_token");
                if refresh.is_empty() { return a.job("drive", "failed", 0, "Google did not give lasting access. Use a client of the type TVs and Limited Input devices.") }
                for (k, v) in [("drive_client_id", id.clone()), ("drive_client_secret", a.vault.seal(&secret)), ("drive_refresh", a.vault.seal(&refresh)), ("drive_error", String::new()), ("drive_folder", String::new())] {
                    let _ = a.db.set_setting(k, &v);
                }
                if a.db.setting("drive_on").is_empty() { let _ = a.db.set_setting("drive_on", "1"); }
                let _ = key(&a);
                *a.drive_token.lock().unwrap() = None;
                a.audit("system", "drive.connect", "", "");
                return a.job("drive", "done", 100, "Connected");
            }
            match v["error"].as_str() {
                Some("authorization_pending") => {}
                Some("slow_down") => wait += 5,
                Some("access_denied") => return a.job("drive", "failed", 0, "Access was not approved at Google"),
                _ => return a.job("drive", "failed", 0, reason(&v)),
            }
        }
    });
    Ok(json!({"code": v["user_code"], "url": v["verification_url"].as_str().unwrap_or("https://www.google.com/device")}))
}
pub async fn disconnect(app: &S) -> Result<(), E> {
    let t = app.vault.unseal(&app.db.setting("drive_refresh"));
    if !t.is_empty() { let _ = form(app, url("oauth2.googleapis.com", "/revoke"), &[("token", &t)]).await; }
    for k in ["drive_refresh", "drive_folder", "drive_error", "drive_run"] { app.db.set_setting(k, "")?; }
    *app.drive_token.lock().unwrap() = None;
    app.jobs.lock().unwrap().remove("drive");
    Ok(())
}

async fn token(app: &S) -> anyhow::Result<String> {
    if let Some((t, at)) = app.drive_token.lock().unwrap().as_ref() {
        if at.elapsed() < Duration::from_secs(3000) { return Ok(t.clone()) }
    }
    anyhow::ensure!(connected(app), "Google Drive is not connected");
    let (id, sec, refresh) = (app.db.setting("drive_client_id"), app.vault.unseal(&app.db.setting("drive_client_secret")), app.vault.unseal(&app.db.setting("drive_refresh")));
    let (good, v) = form(app, url("oauth2.googleapis.com", "/token"), &[("client_id", &id), ("client_secret", &sec), ("refresh_token", &refresh), ("grant_type", "refresh_token")]).await?;
    if !good {
        if v["error"] == "invalid_grant" { app.db.set_setting("drive_error", "Google has ended the access. Connect again in Settings.")?; }
        bail!("{}", reason(&v));
    }
    let t = v.s("access_token");
    *app.drive_token.lock().unwrap() = Some((t.clone(), Instant::now()));
    Ok(t)
}
async fn call(app: &S, m: reqwest::Method, path: &str, body: Option<Value>) -> anyhow::Result<(u16, Value)> {
    let mut r = app.http.request(m, url("www.googleapis.com", path)).bearer_auth(token(app).await?).timeout(Duration::from_secs(60));
    if let Some(b) = body { r = r.json(&b) }
    let r = r.send().await.context("Google could not be reached")?;
    Ok((r.status().as_u16(), r.json().await.unwrap_or(Value::Null)))
}
async fn folder(app: &S) -> anyhow::Result<String> {
    let f = app.db.setting("drive_folder");
    if !f.is_empty() {
        let (st, v) = call(app, reqwest::Method::GET, &format!("/drive/v3/files/{f}?fields=id,trashed"), None).await?;
        if st == 200 && v["trashed"] != true { return Ok(f) }
        if st != 404 && st != 200 { bail!("{}", reason(&v)) }
    }
    let (st, v) = call(app, reqwest::Method::POST, "/drive/v3/files?fields=id", Some(json!({"name": "SORA PANEL backups", "mimeType": "application/vnd.google-apps.folder"}))).await?;
    if st != 200 { bail!("{}", reason(&v)) }
    app.db.set_setting("drive_folder", &v.s("id"))?;
    Ok(v.s("id"))
}

/// Send a file in pieces, and pick up where Google left off after an interruption.
async fn send(app: &S, file: &Path, name: &str, account: &str) -> anyhow::Result<String> {
    let size = std::fs::metadata(file)?.len();
    let meta = json!({"name": format!("{name}.sora"), "parents": [folder(app).await?], "appProperties": {"sora": "1", "account": account, "file": name}});
    let r = app.http.post(url("www.googleapis.com", "/upload/drive/v3/files?uploadType=resumable&fields=id")).bearer_auth(token(app).await?)
        .header("x-upload-content-length", size).json(&meta).timeout(Duration::from_secs(60)).send().await.context("Google could not be reached")?;
    if !r.status().is_success() { bail!("{}", reason(&r.json().await.unwrap_or(Value::Null))) }
    let to = r.headers().get("location").and_then(|v| v.to_str().ok()).context("Google gave no upload address")?.to_string();
    let mut f = tokio::fs::File::open(file).await?;
    let (mut at, mut errors) = (0u64, 0);
    loop {
        let n = STEP.min(size - at);
        let mut buf = vec![0; n as usize];
        f.seek(std::io::SeekFrom::Start(at)).await?;
        f.read_exact(&mut buf).await?;
        let range = if errors > 0 { format!("bytes */{size}") } else { format!("bytes {at}-{}/{size}", at + n - 1) };
        let body = if errors > 0 { vec![] } else { buf };
        let r = app.http.put(&to).header("content-range", range).body(body).timeout(Duration::from_secs(600)).send().await;
        match r {
            Ok(r) if r.status().is_success() => return Ok(r.json::<Value>().await?.s("id")),
            Ok(r) if r.status().as_u16() == 308 => {
                at = r.headers().get("range").and_then(|v| v.to_str().ok()).and_then(|v| v.rsplit('-').next()).and_then(|v| v.parse::<u64>().ok()).map(|n| n + 1).unwrap_or(0);
                errors = 0;
            }
            Ok(r) if r.status().is_client_error() && r.status().as_u16() != 429 => bail!("{}", reason(&r.json().await.unwrap_or(Value::Null))),
            other => {
                errors += 1;
                if errors > 6 { bail!("the upload kept failing: {}", match other { Ok(r) => r.status().to_string(), Err(_) => "no connection".into() }) }
                tokio::time::sleep(Duration::from_secs(1 << errors)).await;
            }
        }
    }
}

/// Copy a finished backup to Drive. Returns the id of its row.
pub async fn upload(app: &S, uid: i64, account: &str, file: &str) -> anyhow::Result<()> {
    let id = app.db.insert("INSERT INTO cloud_backups(user_id,file) VALUES(?,?)", params![uid, file])?;
    let tmp = app.cfg.data_dir.join("cache").join(format!("up-{}", secret::random(12)));
    let r = async {
        // One at a time, so a night with many accounts does not fill the disk with copies.
        let _turn = app.drive_turn.lock().await;
        let (k, from, to) = (key(app)?, backup::dir(app, account).join(file), tmp.clone());
        tokio::task::spawn_blocking(move || encrypt(&k, &from, &to)).await??;
        let size = std::fs::metadata(&tmp)?.len();
        let rid = send(app, &tmp, file, account).await?;
        anyhow::Ok((rid, size))
    }.await;
    let _ = std::fs::remove_file(&tmp);
    match r {
        Ok((rid, size)) => {
            app.db.exec("UPDATE cloud_backups SET status='ready',remote_id=?,size=? WHERE id=?", params![rid, size as i64, id])?;
            let keep = app.db.setting("drive_keep").parse::<i64>().unwrap_or(14).max(1);
            let kind = backup::kind_of(file);
            for b in app.db.rows("SELECT * FROM cloud_backups WHERE user_id=? AND status='ready' ORDER BY file DESC", [uid])?.iter().filter(|b| backup::kind_of(&b.s("file")) == kind).skip(keep as usize) {
                let _ = delete(app, b).await;
            }
            let _ = app.db.exec("DELETE FROM cloud_backups WHERE user_id=? AND status='failed' AND id<?", params![uid, id]);
            Ok(())
        }
        Err(e) => {
            app.db.exec("UPDATE cloud_backups SET status='failed',note=? WHERE id=?", params![format!("{e:#}"), id])?;
            app.audit("system", "drive.failed", &format!("{file}: {e:#}"), "");
            super::notify::admins_at(app, "A backup could not be copied to Google Drive", &format!("{file}\n\n{e:#}"), "drive");
            Err(e)
        }
    }
}
pub async fn delete(app: &S, b: &Value) -> anyhow::Result<()> {
    if !b.s("remote_id").is_empty() {
        let (st, v) = call(app, reqwest::Method::DELETE, &format!("/drive/v3/files/{}", b.s("remote_id")), None).await?;
        if st >= 300 && st != 404 { bail!("{}", reason(&v)) }
    }
    app.db.exec("DELETE FROM cloud_backups WHERE id=?", [b.i("id")])?;
    Ok(())
}
/// Download, decrypt and restore. Progress is reported under the job "cloud-<id>".
pub async fn restore(app: &S, user: &Value, b: &Value) -> Result<String, E> {
    let job = format!("cloud-{}", b.i("id"));
    let tmp = app.cfg.data_dir.join("cache").join(format!("restore-{}", secret::random(12)));
    let zip = tmp.with_extension("zip");
    let r = async {
        let r = app.http.get(url("www.googleapis.com", &format!("/drive/v3/files/{}?alt=media", b.s("remote_id")))).bearer_auth(token(app).await?).send().await.context("Google could not be reached")?;
        if !r.status().is_success() { bail!("{}", reason(&r.json().await.unwrap_or(Value::Null))) }
        let total = r.content_length().unwrap_or(0).max(1);
        let (mut f, mut n, mut r) = (tokio::fs::File::create(&tmp).await?, 0u64, r);
        while let Some(c) = tokio::time::timeout(Duration::from_secs(120), r.chunk()).await?? {
            f.write_all(&c).await?;
            n += c.len() as u64;
            app.job(&job, "running", (n * 80 / total).min(80) as u8, "Downloading");
        }
        f.flush().await?;
        drop(f);
        app.job(&job, "running", 85, "Restoring");
        let (k, from, to) = (key(app)?, tmp.clone(), zip.clone());
        tokio::task::spawn_blocking(move || decrypt(&k, &from, &to)).await??;
        anyhow::Ok(())
    }.await;
    let r = match r { Ok(_) => backup::restore(app, user, &zip).await, Err(e) => Err(bad(format!("{e:#}"))) };
    let _ = std::fs::remove_file(&tmp);
    let _ = std::fs::remove_file(&zip);
    r
}
/// Find backups that another installation of this panel has put into the same Drive.
pub async fn scan(app: &S) -> anyhow::Result<usize> {
    let (mut page, mut found) = (String::new(), 0);
    loop {
        let q = "q=appProperties%20has%20%7B%20key%3D'sora'%20and%20value%3D'1'%20%7D%20and%20trashed%3Dfalse&pageSize=1000&fields=nextPageToken,files(id,size,createdTime,appProperties)";
        let next = if page.is_empty() { String::new() } else { format!("&pageToken={}", percent_encoding::utf8_percent_encode(&page, percent_encoding::NON_ALPHANUMERIC)) };
        let (st, v) = call(app, reqwest::Method::GET, &format!("/drive/v3/files?{q}{next}"), None).await?;
        if st != 200 { bail!("{}", reason(&v)) }
        for f in v["files"].as_array().into_iter().flatten() {
            let p = &f["appProperties"];
            let Some(u) = app.db.row("SELECT id FROM users WHERE username=?", [p.s("account")])? else { continue };
            if !crate::paths::valid_name(&p.s("file")) || app.db.int("SELECT COUNT(*) FROM cloud_backups WHERE remote_id=?", [f.s("id")])? > 0 { continue }
            let at = f.s("createdTime").get(..19).unwrap_or("").replace('T', " ");
            app.db.exec("INSERT INTO cloud_backups(user_id,file,remote_id,size,status,created_at) VALUES(?,?,?,?,'ready',?)", params![u.i("id"), p.s("file"), f.s("id"), f.i("size"), at])?;
            found += 1;
        }
        page = v.s("nextPageToken");
        if page.is_empty() { return Ok(found) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backups_are_sealed() {
        let d = std::env::temp_dir().join(format!("sora-{}", secret::random(8)));
        std::fs::create_dir_all(&d).unwrap();
        let (a, b, c) = (d.join("a"), d.join("b"), d.join("c"));
        let k = new_key();
        for n in [0, 5, BLOCK, BLOCK * 2 + 77] {
            let data: Vec<u8> = (0..n).map(|i| (i * 31 % 251) as u8).collect();
            std::fs::write(&a, &data).unwrap();
            encrypt(&k, &a, &b).unwrap();
            decrypt(&k, &b, &c).unwrap();
            assert_eq!(std::fs::read(&c).unwrap(), data);
            assert!(decrypt(&new_key(), &b, &c).is_err());
        }
        // cut off at a block border
        let mut v = std::fs::read(&b).unwrap();
        v.truncate(15 + BLOCK + 16);
        std::fs::write(&b, v).unwrap();
        assert!(decrypt(&k, &b, &c).is_err());
        std::fs::remove_dir_all(d).unwrap();
    }
}
