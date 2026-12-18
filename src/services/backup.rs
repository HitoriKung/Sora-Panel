//! Account backups: one zip with files/ and databases/<name>.sql.
use super::{components, mysql};
use crate::{db::J, error::*, os, state::S};
use serde_json::Value;
use std::{io::Write, path::{Path, PathBuf}};

pub fn dir(app: &S, username: &str) -> PathBuf {
    app.cfg.data_dir.join("backups").join(username)
}

/// Marks an account as busy so a backup and a restore never overlap.
pub struct Busy<'a>(&'a S, i64);
impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.busy_users.lock().unwrap().remove(&self.1);
    }
}
pub fn busy(app: &S, uid: i64) -> Result<Busy<'_>, E> {
    if !app.busy_users.lock().unwrap().insert(uid) {
        return Err(bad("A backup or restore is already running for this account"));
    }
    Ok(Busy(app, uid))
}

/// What a backup holds: "all", "files", "sql" (databases only) or "import" for a file somebody brought along.
pub const KINDS: &[&str] = &["all", "files", "sql"];
/// The end of the file name tells the kind, also for copies in the cloud.
pub fn kind_of(file: &str) -> &'static str {
    ["sql", "files", "import"].into_iter().find(|k| file.ends_with(&format!("-{k}.zip"))).unwrap_or("all")
}
/// `only` is one database; without it an SQL backup holds all of them.
pub async fn create(app: &S, user: &Value, note: &str, kind: &str, only: Option<&str>) -> Result<i64, E> {
    let uid = user.i("id");
    let _busy = busy(app, uid)?;
    let name = user.s("username");
    let folder = dir(app, &name);
    std::fs::create_dir_all(&folder)?;
    let end = if kind == "all" { String::new() } else { format!("-{kind}") };
    let file = format!("{name}-{}{end}.zip", chrono::Local::now().format("%Y%m%d-%H%M%S"));
    let id = app.db.insert("INSERT INTO backups(user_id,file,note,kind) VALUES(?,?,?,?)", rusqlite::params![uid, file, note, kind])?;
    let r = build(app, uid, &app.cfg.home(&name), &folder.join(&file), kind, only).await;
    match r {
        Ok((size, warn)) => {
            app.db.exec("UPDATE backups SET size=?, status='ready', note=? WHERE id=?", rusqlite::params![size as i64, if warn.is_empty() { note.to_string() } else { warn }, id])?;
            prune(app, uid, &folder, kind);
            match note { "Manual" => super::notify::note(app, uid, "good", "The backup is ready", "", "backups"), "Automatic" | "Scheduled" => super::notify::note(app, uid, "good", "The automatic backup finished", "", "backups"), _ => {} }
            if super::drive::connected(app) && app.db.setting("drive_on") == "1" {
                let app = app.clone();
                tokio::spawn(async move {
                    if let Err(e) = super::drive::upload(&app, uid, &name, &file).await { tracing::warn!("Google Drive, {file}: {e:#}") }
                });
            }
            Ok(id)
        }
        Err(e) => {
            let _ = std::fs::remove_file(folder.join(&file));
            app.db.exec("UPDATE backups SET status='failed', note=? WHERE id=?", rusqlite::params![e.message(), id])?;
            // Automatic ones that fail are reported by the schedule, with an email.
            if note == "Manual" { super::notify::note(app, uid, "bad", "A backup could not be made", &e.message(), "backups") }
            Err(e)
        }
    }
}

/// How many backups an account may have. Its own schedule can ask for fewer.
pub fn keep(app: &S) -> i64 { app.db.setting("backup_keep").parse::<i64>().unwrap_or(5).max(1) }
/// Keep the newest backups of one kind only, so a daily SQL backup never pushes out a complete one.
pub fn prune(app: &S, uid: i64, folder: &Path, kind: &str) {
    let most = keep(app);
    let keep = app.db.int("SELECT COALESCE((SELECT keep FROM backup_schedules WHERE user_id=? AND enabled=1),?)", [uid, most]).unwrap_or(most).clamp(1, most);
    for b in app.db.rows("SELECT id,file FROM backups WHERE user_id=? AND kind=? AND status='ready' ORDER BY id DESC LIMIT -1 OFFSET ?", rusqlite::params![uid, kind, keep]).unwrap_or_default() {
        let _ = std::fs::remove_file(folder.join(b.s("file")));
        let _ = app.db.exec("DELETE FROM backups WHERE id=?", [b.i("id")]);
    }
}

async fn build(app: &S, uid: i64, home: &Path, out: &Path, kind: &str, only: Option<&str>) -> Result<(u64, String), E> {
    let tmp = app.cfg.data_dir.join("cache").join(format!("dump-{}", crate::secret::random(10)));
    std::fs::create_dir_all(&tmp)?;
    let (mut dumps, mut skipped) = (vec![], vec![]);
    let dbs = if kind == "files" { vec![] } else { app.db.rows("SELECT * FROM databases WHERE user_id=?", [uid])? };
    for d in dbs.into_iter().filter(|d| only.is_none_or(|o| d.s("name") == o)) {
        let f = tmp.join(format!("{}.sql", d.s("name")));
        match mysql::dump(app, &d.s("name"), &d.s("console_user"), &app.vault.unseal(&d.s("console_pass")), &f).await {
            Ok(_) => dumps.push(f),
            Err(_) => skipped.push(d.s("name")),
        }
    }
    if kind == "sql" && dumps.is_empty() {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(bad(if skipped.is_empty() { "This account has no databases yet".to_string() } else { format!("These databases could not be saved: {}", skipped.join(", ")) }));
    }
    let (home, dest) = ((kind != "sql").then(|| home.to_path_buf()), out.to_path_buf());
    let saved = !dumps.is_empty();
    let r = tokio::task::spawn_blocking(move || zip_all(uid, home.as_deref(), &dumps, &dest)).await?;
    let _ = std::fs::remove_dir_all(&tmp);
    let size = r?;
    Ok((size, if skipped.is_empty() { String::new() } else { format!("{}These databases could not be saved: {}", if saved { "" } else { "Files only. " }, skipped.join(", ")) }))
}

fn zip_all(uid: i64, home: Option<&Path>, dumps: &[PathBuf], out: &Path) -> anyhow::Result<u64> {
    let mut z = zip::ZipWriter::new(std::io::BufWriter::new(std::fs::File::create(out)?));
    if let Some(home) = home { os::by(uid, || zip_tree(&mut z, home, "files", worth))?; }
    for d in dumps {
        z.start_file(format!("databases/{}", d.file_name().unwrap_or_default().to_string_lossy()), opts())?;
        std::io::copy(&mut std::fs::File::open(d)?, &mut z)?;
    }
    z.finish()?.flush()?;
    Ok(std::fs::metadata(out)?.len())
}
/// Temporary files stay out, and so do the libraries of applications: "Install again" brings them back.
fn worth(rel: &str) -> bool {
    let p: Vec<&str> = rel.splitn(4, '/').collect();
    p[0] != "tmp" && p[0] != ".trash" && !(p[0] == "apps" && p.len() > 2 && ["node_modules", ".venv", ".next"].contains(&p[2]))
}
fn opts() -> zip::write::SimpleFileOptions {
    zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).large_file(true)
}
/// Add a folder to a zip. Links are skipped, so nothing outside the folder is included.
pub fn zip_tree<W: std::io::Write + std::io::Seek>(z: &mut zip::ZipWriter<W>, root: &Path, prefix: &str, keep: impl Fn(&str) -> bool) -> anyhow::Result<()> {
    for e in walkdir::WalkDir::new(root).into_iter().filter_map(|e| e.ok()) {
        let rel = e.path().strip_prefix(root)?.to_string_lossy().replace('\\', "/");
        if rel.is_empty() || !keep(&rel) {
            continue;
        }
        let name = if prefix.is_empty() { rel } else { format!("{prefix}/{rel}") };
        if e.file_type().is_dir() {
            z.add_directory(name, opts())?;
        } else if e.file_type().is_file() {
            // a file another program holds open is skipped instead of failing everything
            let Ok(mut f) = std::fs::File::open(e.path()) else { continue };
            #[cfg(unix)]
            let o = opts().unix_permissions(std::os::unix::fs::MetadataExt::mode(&f.metadata()?) & 0o777);
            #[cfg(not(unix))]
            let o = opts();
            z.start_file(name, o)?;
            std::io::copy(&mut f, z)?;
        }
    }
    Ok(())
}

/// Put files back over the current ones and reload every database that still exists.
pub async fn restore(app: &S, user: &Value, file: &Path) -> Result<String, E> {
    let uid = user.i("id");
    let _busy = busy(app, uid)?;
    let tmp = app.cfg.data_dir.join("cache").join(format!("restore-{}", crate::secret::random(10)));
    let (f, t) = (std::fs::File::open(file)?, tmp.clone());
    let max = app.quota(uid).map(|q| q.saturating_mul(2)).unwrap_or(u64::MAX / 2);
    let r = async {
        tokio::task::spawn_blocking(move || components::unzip(f, &t, false, max)).await?.map_err(|e| bad(format!("{e:#}")))?;
        let (from, to) = (tmp.join("files"), app.cfg.home(&user.s("username")));
        if from.exists() {
            tokio::task::spawn_blocking(move || copy_tree(&from, &to, None, uid)).await??;
        }
        let mut failed = vec![];
        for d in app.db.rows("SELECT * FROM databases WHERE user_id=?", [uid])? {
            let sql = tmp.join("databases").join(format!("{}.sql", d.s("name")));
            if sql.exists() {
                if let Err(e) = mysql::import(app, &d.s("name"), &d.s("console_user"), &app.vault.unseal(&d.s("console_pass")), &sql).await {
                    failed.push(format!("{}: {}", d.s("name"), e.message()));
                }
            }
        }
        Ok::<_, E>(if failed.is_empty() { "Backup restored".into() } else { format!("Files restored, but some databases failed. {}", failed.join("; ")) })
    }
    .await;
    let _ = std::fs::remove_dir_all(&tmp);
    r
}

/// What is inside a folder of a backup, and its databases.
pub fn content(file: &Path, dir: &str) -> Result<(Vec<Value>, Vec<Value>), E> {
    let broken = |_| bad("This backup cannot be read");
    let mut z = zip::ZipArchive::new(std::fs::File::open(file)?).map_err(broken)?;
    let dir = crate::paths::clean(dir)?.to_string_lossy().replace('\\', "/");
    let start = if dir.is_empty() { "files/".to_string() } else { format!("files/{dir}/") };
    let (mut items, mut dbs) = (std::collections::BTreeMap::<String, (bool, u64, u64)>::new(), vec![]);
    for i in 0..z.len() {
        let e = z.by_index_raw(i).map_err(broken)?;
        let name = e.name().map_err(broken)?;
        if let Some(d) = name.strip_prefix("databases/").and_then(|n| n.strip_suffix(".sql")) { dbs.push(serde_json::json!({"name": d, "size": e.size()})); }
        let Some(rest) = name.strip_prefix(&start).filter(|r| !r.is_empty()) else { continue };
        match rest.split_once('/') {
            Some((d, inner)) => {
                let x = items.entry(d.into()).or_insert((true, 0, 0));
                x.0 = true;
                if !inner.is_empty() && !e.is_dir() { x.1 += e.size(); x.2 += 1 }
            }
            None => { items.insert(rest.into(), (e.is_dir(), e.size(), 1)); }
        }
    }
    let mut v: Vec<_> = items.into_iter().map(|(n, (d, s, c))| serde_json::json!({"name": n, "dir": d, "size": s, "files": c})).collect();
    v.sort_by_key(|x| (!x["dir"].as_bool().unwrap_or(false), x.s("name").to_lowercase()));
    Ok((v, dbs))
}
/// Put back only some files and databases. `beside` is a new folder for the files, so that the current ones stay.
pub async fn restore_part(app: &S, user: &Value, file: &Path, files: Vec<String>, dbs: Vec<String>, beside: Option<String>) -> Result<(), E> {
    let uid = user.i("id");
    let _busy = busy(app, uid)?;
    let tmp = app.cfg.data_dir.join("cache").join(format!("restore-{}", crate::secret::random(10)));
    let (f, t, room, wanted) = (std::fs::File::open(file)?, tmp.clone(), app.room(uid), dbs.clone());
    let mut want = vec![];
    for p in &files { want.push(format!("files/{}", crate::paths::clean(p)?.to_string_lossy().replace('\\', "/"))); }
    let r = async {
        let n = tokio::task::spawn_blocking(move || pick(f, &t, room, |name| {
            let file = want.iter().any(|w| name == *w || name.strip_prefix(w.trim_end_matches('/')).is_some_and(|r| r.starts_with('/')));
            let db = name.strip_prefix("databases/").and_then(|n| n.strip_suffix(".sql")).is_some_and(|n| wanted.iter().any(|w| w == n));
            (file || db).then(|| name.to_string())
        })).await??;
        if !files.is_empty() && n == 0 { return Err(not_found("These files are not in the backup")) }
        let from = tmp.join("files");
        if from.exists() {
            let mut to = app.cfg.home(&user.s("username"));
            if let Some(b) = &beside {
                to = os::by(uid, || { let p = crate::paths::target(&to, b)?; std::fs::create_dir_all(&p)?; Ok::<_, E>(p) })?;
            }
            tokio::task::spawn_blocking(move || copy_tree(&from, &to, None, uid)).await??;
        }
        let mut failed = vec![];
        for name in &dbs {
            let d = app.db.row("SELECT * FROM databases WHERE user_id=? AND name=?", rusqlite::params![uid, name])?;
            let sql = tmp.join("databases").join(format!("{name}.sql"));
            let Some(d) = d.filter(|_| sql.exists()) else { failed.push(name.clone()); continue };
            if let Err(e) = mysql::import(app, name, &d.s("console_user"), &app.vault.unseal(&d.s("console_pass")), &sql).await { failed.push(format!("{name}: {}", e.message())) }
        }
        if failed.is_empty() { Ok(()) } else { Err(bad(format!("These databases could not be restored: {}", failed.join("; ")))) }
    }.await;
    let _ = std::fs::remove_dir_all(&tmp);
    r
}
/// The most that databases in one file may take when they are unpacked.
const DUMPS: u64 = 10 << 30;
/// Unpack the entries that `place` gives a new name. Everything under files/ has to fit into `room`.
fn pick(f: std::fs::File, to: &Path, room: u64, place: impl Fn(&str) -> Option<String>) -> Result<usize, E> {
    let broken = |_| bad("This backup cannot be read");
    let mut z = zip::ZipArchive::new(f).map_err(broken)?;
    if z.len() > 400_000 { return Err(bad("This file holds too many files")) }
    let (mut n, mut left, mut dumps) = (0, room, DUMPS);
    std::fs::create_dir_all(to)?;
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(broken)?;
        if e.is_symlink() { continue }
        let Some(name) = place(e.name().map_err(broken)?.replace('\\', "/").trim_end_matches('/')) else { continue };
        let file = name == "files" || name.starts_with("files/");
        let p = crate::paths::target(to, &name)?;
        if e.is_dir() { std::fs::create_dir_all(&p)?; n += 1; continue }
        std::fs::create_dir_all(p.parent().unwrap_or(to))?;
        let mut out = std::fs::File::create(&p)?;
        // The size an entry claims to have can be wrong, so what arrives is counted.
        let budget = if file { n += 1; &mut left } else { &mut dumps };
        let got = std::io::copy(&mut std::io::Read::take(&mut e, budget.saturating_add(1)), &mut out)?;
        if got > *budget { return Err(bad(if file { "The account has not enough disk space left" } else { "The databases in this file are too large" })) }
        *budget -= got;
        #[cfg(unix)]
        if let Some(m) = e.unix_mode().filter(|_| file) {
            use std::os::unix::fs::PermissionsExt;
            out.set_permissions(std::fs::Permissions::from_mode(m & 0o777 | 0o600))?;
        }
    }
    Ok(n)
}

// ---- Files brought along from elsewhere ----
/// Left behind by computers, of no use on a website.
fn junk(p: &str) -> bool { p.starts_with("__MACOSX/") || p.ends_with(".DS_Store") || p.ends_with("Thumbs.db") }
/// What an uploaded zip holds: one of our own backups, or any website with SQL files.
pub fn inspect(file: &Path) -> Result<Value, E> {
    let broken = |_| bad("This is not a readable .zip file");
    let mut z = zip::ZipArchive::new(std::fs::File::open(file)?).map_err(broken)?;
    let mut all: Vec<(String, u64)> = vec![];
    for i in 0..z.len() {
        let e = z.by_index_raw(i).map_err(broken)?;
        let name = e.name().map_err(broken)?.replace('\\', "/");
        if !e.is_dir() && !e.is_symlink() && !junk(&name) { all.push((name, e.size())) }
    }
    if all.is_empty() { return Err(bad("This .zip file is empty")) }
    let dump = |n: &str| n.to_lowercase().ends_with(".sql");
    let own = all.iter().all(|(n, _)| n.starts_with("files/") || (n.starts_with("databases/") && dump(n)));
    let depth = |n: &str| n.matches('/').count();
    let mut sql: Vec<&(String, u64)> = all.iter().filter(|(n, _)| dump(n) && if own { n.starts_with("databases/") } else { depth(n) <= 2 }).collect();
    sql.sort_by_key(|(n, _)| (depth(n), n.clone()));
    sql.truncate(50);
    // "my-site/index.php" and so on: the folder around everything is not part of the website.
    let top = match all.iter().filter(|(n, _)| !dump(n)).map(|(n, _)| n.split_once('/').map(|x| x.0)).collect::<std::collections::BTreeSet<_>>() {
        s if !own && s.len() == 1 => s.into_iter().next().flatten().map(|t| format!("{t}/")).unwrap_or_default(),
        _ => String::new(),
    };
    let files = all.iter().filter(|(n, _)| if own { n.starts_with("files/") } else { !sql.iter().any(|s| s.0 == *n) });
    let (count, size) = files.fold((0, 0), |(c, s), f| (c + 1, s + f.1));
    Ok(serde_json::json!({"own": own, "top": top, "files": count, "size": size, "sql": sql.iter().map(|(n, s)| serde_json::json!({"path": n, "size": s})).collect::<Vec<_>>()}))
}
/// Put an uploaded zip in place: its files under `to` (a folder of the account) and its SQL files into databases.
pub async fn place(app: &S, user: &Value, file: &Path, to: Option<String>, dbs: Vec<(String, Value)>) -> Result<(), E> {
    let uid = user.i("id");
    let x = { let f = file.to_path_buf(); tokio::task::spawn_blocking(move || inspect(&f)).await?? };
    let (own, top) = (x["own"] == true, x.s("top"));
    if to.as_ref().is_some_and(|t| t.is_empty() != own) { return Err(bad("Choose where the files of this import go")) }
    let known: Vec<String> = x["sql"].as_array().into_iter().flatten().map(|s| s.s("path")).collect();
    if dbs.iter().any(|d| !known.contains(&d.0)) { return Err(not_found("This database is not in the file")) }
    let _busy = busy(app, uid)?;
    let tmp = app.cfg.data_dir.join("cache").join(format!("place-{}", crate::secret::random(10)));
    let (f, t, room, want, files) = (std::fs::File::open(file)?, tmp.clone(), app.room(uid), dbs.iter().map(|d| d.0.clone()).collect::<Vec<_>>(), to.is_some());
    let r = async {
        tokio::task::spawn_blocking(move || pick(f, &t, room, |name| {
            if let Some(i) = want.iter().position(|w| w == name) { return Some(format!("sql/{i}.sql")) }
            // A copy of a database must never end up where visitors could download it.
            if !files || junk(name) || known.iter().any(|k| k == name) { return None }
            if own { return name.starts_with("files/").then(|| name.to_string()) }
            name.strip_prefix(top.as_str()).filter(|r| !r.is_empty()).map(|r| format!("files/{r}"))
        })).await??;
        let from = tmp.join("files");
        if let Some(to) = to.filter(|_| from.exists()) {
            let home = app.cfg.home(&user.s("username"));
            let to = os::by(uid, || { let p = crate::paths::target(&home, &to)?; std::fs::create_dir_all(&p)?; Ok::<_, E>(p) })?;
            tokio::task::spawn_blocking(move || copy_tree(&from, &to, None, uid)).await??;
        }
        let mut failed = vec![];
        for (i, (path, d)) in dbs.iter().enumerate() {
            let sql = tmp.join(format!("sql/{i}.sql"));
            if let Err(e) = mysql::import(app, &d.s("name"), &d.s("console_user"), &app.vault.unseal(&d.s("console_pass")), &sql).await { failed.push(format!("{path}: {}", e.message())) }
        }
        if failed.is_empty() { Ok(()) } else { Err(bad(format!("These databases could not be imported: {}", failed.join("; ")))) }
    }.await;
    let _ = std::fs::remove_dir_all(&tmp);
    r
}

/// Copy a folder into the files of account `to_uid`, reading as `from_uid` or, for the panel's own
/// files, as the panel.
pub fn copy_tree(from: &Path, to: &Path, from_uid: impl Into<Option<i64>>, to_uid: i64) -> anyhow::Result<u64> {
    let from_uid = from_uid.into();
    let mut n = 0;
    for e in walkdir::WalkDir::new(from).into_iter().filter_map(|e| e.ok()) {
        let rel = e.path().strip_prefix(from)?.to_string_lossy().to_string();
        let mut src = match e.file_type().is_file() {
            true => {
                let _as = from_uid.map(os::act);
                Some(std::fs::File::open(e.path())?)
            }
            false => None,
        };
        let _as = os::act(to_uid);
        let dst = crate::paths::target(to, &rel).map_err(|e| anyhow::anyhow!(e.message()))?;
        if e.file_type().is_dir() {
            std::fs::create_dir_all(&dst)?;
        } else if let Some(src) = &mut src {
            let mut out = std::fs::File::create(&dst)?;
            n += std::io::copy(src, &mut out)?;
            #[cfg(unix)]
            out.set_permissions(src.metadata()?.permissions())?;
        }
    }
    Ok(n)
}
