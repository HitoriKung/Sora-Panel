use crate::{auth::Ctx, db::J, error::*, os, paths, services::{backup, components}, state::S};
use axum::{extract::{Multipart, Path, Query, State}, response::Response, Json};
use serde_json::{json, Value};
use std::path::PathBuf;

const EDIT_MAX: u64 = 2 << 20;
/// Deleted files wait here for 30 days, each in a folder of its own with a note about its origin.
const TRASH: &str = ".trash";
/// Folders made by tools. Searching them would only get in the way.
const MADE: &[&str] = &[TRASH, "node_modules", ".git", ".venv", ".next", "__pycache__"];

fn changed(m: &std::fs::Metadata) -> i64 { m.modified().ok().map(|t| chrono::DateTime::<chrono::Utc>::from(t).timestamp_millis()).unwrap_or(0) }
fn mode(m: &std::fs::Metadata) -> String {
    #[cfg(unix)]
    { use std::os::unix::fs::PermissionsExt; return format!("{:03o}", m.permissions().mode() & 0o777); }
    #[cfg(windows)]
    { let _ = m; String::new() }
}
fn valid_id(i: &str) -> bool { i.len() < 40 && !i.is_empty() && i.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') }
/// Remove what is older than some days from the trash.
fn tidy(bin: &std::path::Path, days: i64) {
    let limit = chrono::Utc::now().timestamp() - days * 86400;
    for e in std::fs::read_dir(bin).into_iter().flatten().flatten() {
        let at = e.file_name().to_string_lossy().split('-').next().and_then(|t| t.parse::<i64>().ok());
        if at.is_some_and(|t| t < limit) { let _ = std::fs::remove_dir_all(e.path()); }
    }
}
/// "photo.jpg" becomes "photo (2).jpg" when the name is taken.
fn free_name(dir: &std::path::Path, name: &str, folder: bool) -> String {
    let there = |n: &str| std::fs::symlink_metadata(dir.join(n)).is_ok();
    if !there(name) { return name.into() }
    let (stem, end) = match name.rfind('.') { Some(i) if i > 0 && !folder => name.split_at(i), _ => (name, "") };
    (2..).map(|i| format!("{stem} ({i}){end}")).find(|n| !there(n)).unwrap()
}
/// What was replaced comes back when the new files did not arrive.
struct Aside(Option<(PathBuf, PathBuf)>);
impl Aside {
    fn gone(mut self) {
        if let Some((p, _)) = self.0.take() { let _ = if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) }; }
    }
}
impl Drop for Aside {
    fn drop(&mut self) {
        if let Some((aside, dst)) = self.0.take() {
            let _ = if dst.is_dir() { std::fs::remove_dir_all(&dst) } else { std::fs::remove_file(&dst) };
            let _ = std::fs::rename(aside, dst);
        }
    }
}

/// Move files of one folder into the trash. Runs with the rights of the account.
pub fn to_trash(root: &std::path::Path, dir: &str, list: Vec<String>) -> Result<Vec<String>, E> {
    let bin = paths::target(root, TRASH)?;
    std::fs::create_dir_all(&bin).map_err(io)?;
    tidy(&bin, 30);
    let parent = paths::existing(root, dir)?;
    let mut ids = vec![];
    for n in list {
        let from = parent.join(&n);
        let m = std::fs::symlink_metadata(&from).map_err(io)?;
        let id = format!("{}-{:08x}", chrono::Utc::now().timestamp(), rand::random::<u32>());
        let spot = bin.join(&id);
        std::fs::create_dir(&spot).map_err(io)?;
        let size = if m.is_dir() { paths::dir_size(&from) } else { m.len() };
        std::fs::write(spot.join("info.json"), json!({"name": n, "path": dir, "dir": m.is_dir(), "size": size}).to_string()).map_err(io)?;
        if let Err(e) = std::fs::rename(&from, spot.join("item")) {
            let _ = std::fs::remove_dir_all(&spot);
            return Err(io(e));
        }
        ids.push(id);
    }
    Ok(ids)
}

/// Keep a copy of a file in the trash before something else overwrites it.
pub fn keep_copy(app: &S, uid: i64, username: &str, path: &str) -> Result<(), E> {
    let root = app.cfg.home(username);
    os::by(uid, || {
        let Ok(from) = paths::existing(&root, path) else { return Ok(()) };
        let m = std::fs::metadata(&from).map_err(io)?;
        if !m.is_file() || m.len() > EDIT_MAX { return Ok(()) }
        let path = paths::rel(&paths::existing(&root, "")?, &from);
        let (dir, name) = path.rsplit_once('/').unwrap_or(("", &path));
        let bin = paths::target(&root, TRASH)?;
        std::fs::create_dir_all(&bin).map_err(io)?;
        tidy(&bin, 30);
        let spot = bin.join(format!("{}-{:08x}", chrono::Utc::now().timestamp(), rand::random::<u32>()));
        std::fs::create_dir(&spot).map_err(io)?;
        std::fs::write(spot.join("info.json"), json!({"name": name, "path": dir, "dir": false, "size": m.len()}).to_string()).map_err(io)?;
        std::fs::copy(&from, spot.join("item")).map_err(io)?;
        Ok(())
    })
}

struct Home {
    uid: i64,
    name: String,
    root: PathBuf,
    /// The account folder itself, and where `root` stands in it. They differ for somebody who was invited.
    top: PathBuf,
    at: String,
}
impl Home {
    /// The place as the activity log names it.
    fn say(&self, q: &Value) -> String { format!("{}:/{}{}{}", self.name, self.at, if self.at.is_empty() { "" } else { "/" }, q.s("path")) }
}
fn home(app: &S, ctx: &Ctx, q: &Value) -> Result<Home, E> {
    let u = ctx.owner(app, q)?;
    let name = u.s("username");
    let root = app.cfg.home(&name);
    if !root.exists() {
        os::home(app, u.i("id"), &name)?;
    }
    let (top, at) = (root.clone(), ctx.help.as_ref().map(|h| h.folder.clone()).unwrap_or_default());
    let root = match &ctx.help { Some(h) if h.folder.is_empty() => return Err(forbidden("This is not shared with you")), Some(h) => os::by(u.i("id"), || paths::existing(&top, &h.folder))?, None => root };
    Ok(Home { uid: u.i("id"), name, root, top, at })
}
fn io(e: std::io::Error) -> E {
    use std::io::ErrorKind::*;
    match e.kind() {
        NotFound => not_found("File or folder not found"),
        AlreadyExists => bad("Something with this name already exists"),
        DirectoryNotEmpty => bad("The folder is not empty"),
        _ => bad(format!("The file could not be changed: {e}")),
    }
}

pub async fn list(State(app): State<S>, ctx: Ctx, Query(q): Query<Value>) -> R {
    let h = home(&app, &ctx, &q)?;
    let _as = os::act(h.uid);
    let dir = paths::existing(&h.root, &q.s("path"))?;
    if !dir.is_dir() {
        return Err(bad("This is not a folder"));
    }
    let mut v: Vec<(bool, String, Value)> = vec![];
    for e in std::fs::read_dir(&dir).map_err(io)?.flatten() {
        let Ok(m) = e.metadata() else { continue };
        let n = e.file_name().to_string_lossy().to_string();
        if n == TRASH && q.s("path").is_empty() { continue }
        let t = m.modified().ok().map(|t| chrono::DateTime::<chrono::Utc>::from(t).timestamp()).unwrap_or(0);
        v.push((!m.is_dir(), n.to_lowercase(), json!({"name": n, "dir": m.is_dir(), "size": m.len(), "time": t, "mode": mode(&m)})));
    }
    v.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    Ok(Json(json!({"path": paths::rel(&h.root, &dir), "owner": h.name, "items": v.into_iter().map(|x| x.2).collect::<Vec<_>>(), "used": app.used(h.uid), "quota": app.quota(h.uid)})))
}

/// Find files by name, or with content=1 the lines of text files that hold the words.
pub async fn search(State(app): State<S>, ctx: Ctx, Query(q): Query<Value>) -> R {
    let h = home(&app, &ctx, &q)?;
    let (want, inside) = (q.s("q").to_lowercase(), q.b("content"));
    if want.is_empty() { return Ok(Json(json!({"items": [], "more": false}))) }
    let (items, more) = os::work(h.uid, move || -> Result<(Vec<Value>, bool), E> {
        let (start, top) = (paths::existing(&h.root, &q.s("path"))?, paths::existing(&h.root, "")?);
        let end = std::time::Instant::now() + std::time::Duration::from_secs(6);
        let mut v = vec![];
        for e in walkdir::WalkDir::new(start).min_depth(1).into_iter().filter_entry(|e| !e.file_name().to_str().is_some_and(|n| MADE.contains(&n))).filter_map(|e| e.ok()) {
            if v.len() >= 300 || std::time::Instant::now() > end { return Ok((v, true)) }
            let Ok(m) = e.metadata() else { continue };
            let path = paths::rel(&top, e.path());
            if !inside {
                if e.file_name().to_string_lossy().to_lowercase().contains(&want) { v.push(json!({"path": path, "dir": m.is_dir(), "size": m.len(), "time": changed(&m) / 1000, "mode": mode(&m)})) }
                continue;
            }
            if !m.is_file() || m.len() > 1 << 20 { continue }
            let Some(text) = std::fs::read(e.path()).ok().filter(|b| !b.contains(&0)).and_then(|b| String::from_utf8(b).ok()) else { continue };
            for (n, l) in text.lines().enumerate() {
                let Some(at) = l.to_lowercase().find(&want) else { continue };
                // A window around the hit, because some files are one endless line.
                let skip = l.char_indices().take_while(|c| c.0 < at).count().saturating_sub(40);
                v.push(json!({"path": path, "line": n + 1, "text": l.chars().skip(skip).take(160).collect::<String>().trim()}));
                if v.len() >= 300 { return Ok((v, true)) }
            }
        }
        Ok((v, false))
    })
    .await??;
    Ok(Json(json!({"items": items, "more": more})))
}

pub async fn trash(State(app): State<S>, ctx: Ctx, Query(q): Query<Value>) -> R {
    let h = home(&app, &ctx, &q)?;
    let v = os::work(h.uid, move || {
        let Ok(bin) = paths::existing(&h.root, TRASH) else { return vec![] };
        tidy(&bin, 30);
        let mut v: Vec<Value> = std::fs::read_dir(bin).into_iter().flatten().flatten().filter_map(|e| {
            let id = e.file_name().to_string_lossy().to_string();
            let mut i: Value = serde_json::from_slice(&std::fs::read(e.path().join("info.json")).ok()?).ok()?;
            i["time"] = json!(id.split('-').next()?.parse::<i64>().ok()?);
            i["id"] = json!(id);
            Some(i)
        }).collect();
        v.sort_by_key(|i| std::cmp::Reverse(i.i("time")));
        v
    })
    .await?;
    Ok(Json(json!({"items": v})))
}

pub async fn read(State(app): State<S>, ctx: Ctx, Query(q): Query<Value>) -> R {
    let h = home(&app, &ctx, &q)?;
    let _as = os::act(h.uid);
    let f = paths::existing(&h.root, &q.s("path"))?;
    let m = std::fs::metadata(&f).map_err(io)?;
    if !m.is_file() || m.len() > EDIT_MAX {
        return Err(bad("The editor opens files up to 2 MB. Download this one instead."));
    }
    let b = std::fs::read(&f).map_err(io)?;
    if b.contains(&0) {
        return Err(bad("This is not a text file. Download it instead."));
    }
    let text = String::from_utf8(b).map_err(|_| bad("This file is not UTF-8 text. Download it instead."))?;
    Ok(Json(json!({"text": text, "time": changed(&m)})))
}

pub async fn download(State(app): State<S>, ctx: Ctx, Query(q): Query<Value>) -> Result<Response, E> {
    let h = home(&app, &ctx, &q)?;
    let (f, name) = os::by(h.uid, || {
        let f = paths::existing(&h.root, &q.s("path"))?;
        if !f.is_file() {
            return Err(bad("Only files can be downloaded. Compress the folder first."));
        }
        Ok((std::fs::File::open(&f).map_err(io)?, f.file_name().unwrap_or_default().to_string_lossy().to_string()))
    })?;
    let mut r = super::send_open(f.into(), &name).await?;
    // Pictures for the file manager. It stays an attachment, so opening the address never shows it as a page.
    let kind = match name.rsplit('.').next().unwrap_or("").to_lowercase().as_str() {
        "png" => "image/png", "jpg" | "jpeg" => "image/jpeg", "gif" => "image/gif", "webp" => "image/webp", "avif" => "image/avif", "bmp" => "image/bmp", "ico" => "image/x-icon", "svg" => "image/svg+xml", _ => "",
    };
    if q.b("view") && !kind.is_empty() { r.headers_mut().insert("content-type", axum::http::HeaderValue::from_static(kind)); }
    Ok(r)
}

/// Multipart: file parts named "file", into the folder from the query string.
pub async fn upload(State(app): State<S>, ctx: Ctx, Query(q): Query<Value>, mut m: Multipart) -> R {
    let h = home(&app, &ctx, &q)?;
    let dir = os::by(h.uid, || paths::existing(&h.root, &q.s("path")))?;
    let (mut n, mut new) = (0, vec![]);
    while let Some(f) = m.next_field().await.map_err(|_| bad("The upload was interrupted"))? {
        if f.file_name().is_none() {
            continue;
        }
        let (tmp, name, size) = super::receive(&app, f, app.room(h.uid), Some((h.uid, &h.top))).await?;
        let r = os::by(h.uid, || {
            if !paths::valid_name(&name) {
                return Err(bad(format!("{name} is not an allowed file name")));
            }
            let to = paths::target(&h.root, &format!("{}/{name}", paths::rel(&h.root, &dir)))?;
            if to.is_dir() {
                return Err(bad(format!("{name} is a folder here")));
            }
            let _ = std::fs::remove_file(&to);
            std::fs::rename(&tmp, &to).map_err(io)
        });
        if r.is_err() {
            let _ = os::by(h.uid, || std::fs::remove_file(&tmp));
        }
        r?;
        app.add_usage(h.uid, size);
        new.push(format!("{}/{}/{name}", h.at, paths::rel(&h.root, &dir)).split('/').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("/"));
        n += 1;
    }
    let found = crate::services::scan::look_at(&app, h.uid, new).await;
    ctx.log(&app, "files.upload", format!("{} ({n} files)", h.say(&q)));
    Ok(Json(json!({"files": n, "found": found})))
}

fn sub(b: &Value, name: &str) -> String {
    format!("{}/{name}", b.s("path"))
}
fn names(b: &Value) -> Result<Vec<String>, E> {
    let v: Vec<String> = b["names"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    if v.is_empty() || v.iter().any(|n| !paths::valid_name(n)) {
        return Err(bad("Select at least one item"));
    }
    Ok(v)
}

pub async fn action(State(app): State<S>, ctx: Ctx, Path(op): Path<String>, Json(b): Json<Value>) -> R {
    let h = home(&app, &ctx, &b)?;
    let root = h.root.clone();
    let room = app.room(h.uid);
    if !matches!(op.as_str(), "delete" | "purge" | "create" | "chmod") { crate::services::scan::mark(h.uid) }
    match op.as_str() {
        "save" => {
            let _as = os::act(h.uid);
            let text = b["text"].as_str().unwrap_or("");
            if text.len() as u64 > room {
                return Err(bad("The account has no disk space left"));
            }
            let f = paths::target(&root, &b.s("path"))?;
            if f.is_dir() {
                return Err(bad("This is a folder"));
            }
            // The editor says which version it has, so the work of somebody else is not lost.
            if b.has("time") && std::fs::metadata(&f).is_ok_and(|m| changed(&m) != b.i("time")) {
                return Ok(Json(json!({"conflict": true})));
            }
            std::fs::write(&f, text).map_err(io)?;
            let time = std::fs::metadata(&f).map(|m| changed(&m)).unwrap_or(0);
            drop(_as);
            ctx.log(&app, "files.save", h.say(&b));
            return Ok(Json(json!({"ok": true, "time": time})));
        }
        "create" => {
            let _as = os::act(h.uid);
            let name = b.s("name");
            if !paths::valid_name(&name) {
                return Err(bad("This name is not allowed"));
            }
            let f = paths::target(&root, &sub(&b, &name))?;
            if b.b("dir") {
                std::fs::create_dir(&f).map_err(io)?;
            } else {
                std::fs::File::create_new(&f).map_err(io)?;
            }
        }
        "rename" => {
            let _as = os::act(h.uid);
            let (from, to) = (b.s("from"), b.s("to"));
            if !paths::valid_name(&from) || !paths::valid_name(&to) {
                return Err(bad("This name is not allowed"));
            }
            let (a, t) = (paths::existing(&root, &sub(&b, &from))?, paths::target(&root, &sub(&b, &to))?);
            if t.exists() && !from.eq_ignore_ascii_case(&to) {
                return Err(bad("Something with this name already exists"));
            }
            std::fs::rename(a, t).map_err(io)?;
        }
        "delete" if b.b("trash") && !b.s("path").trim_matches('/').starts_with(TRASH) => {
            let (dir, list) = (b.s("path"), names(&b)?);
            let ids = os::work(h.uid, move || to_trash(&root, &dir, list)).await??;
            ctx.log(&app, "files.delete", h.say(&b));
            return Ok(Json(json!({"ok": true, "ids": ids})));
        }
        "restore" | "purge" => {
            let ids: Vec<String> = b["ids"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
            if ids.iter().any(|i| !valid_id(i)) || (ids.is_empty() && !(op == "purge" && b.b("all"))) { return Err(bad("Select at least one item")) }
            let back = op == "restore";
            os::work(h.uid, move || -> Result<(), E> {
                let bin = paths::existing(&root, TRASH)?;
                if ids.is_empty() { tidy(&bin, -1); return Ok(()) }
                for id in ids {
                    let spot = bin.join(&id);
                    if back {
                        let i: Value = serde_json::from_slice(&std::fs::read(spot.join("info.json")).map_err(io)?).map_err(|_| bad("This item cannot be restored"))?;
                        if !paths::valid_name(&i.s("name")) { return Err(bad("This item cannot be restored")) }
                        let dir = paths::target(&root, &i.s("path"))?;
                        std::fs::create_dir_all(&dir).map_err(io)?;
                        let name = free_name(&dir, &i.s("name"), i.b("dir"));
                        std::fs::rename(spot.join("item"), dir.join(name)).map_err(io)?;
                    }
                    std::fs::remove_dir_all(&spot).map_err(io)?;
                }
                Ok(())
            })
            .await??;
        }
        #[cfg(unix)]
        "chmod" => {
            let _as = os::act(h.uid);
            let mode = u32::from_str_radix(&b.s("mode"), 8).ok().filter(|m| *m <= 0o777).ok_or_else(|| bad("Permissions are three digits from 0 to 7, such as 644"))?;
            for n in names(&b)? {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(paths::existing(&root, &sub(&b, &n))?, std::fs::Permissions::from_mode(mode)).map_err(io)?;
            }
        }
        "delete" => {
            for n in names(&b)? {
                // Work on the entry itself: a link is removed, its target is left alone.
                let (root, path) = (root.clone(), b.s("path"));
                os::work(h.uid, move || {
                    let f = paths::existing(&root, &path)?.join(&n);
                    let m = std::fs::symlink_metadata(&f).map_err(io)?;
                    let r = if m.file_type().is_symlink() {
                        std::fs::remove_file(&f).or_else(|_| std::fs::remove_dir(&f))
                    } else if m.is_dir() {
                        std::fs::remove_dir_all(f)
                    } else {
                        std::fs::remove_file(&f)
                    };
                    r.map_err(io)
                })
                .await??;
            }
        }
        "copy" | "move" => {
            let (dir, list, uid, moving, app) = (b.clone(), names(&b)?, h.uid, op == "move", app.clone());
            os::work(uid, move || -> Result<(), E> {
                let to = paths::existing(&root, &dir.s("to"))?;
                if !to.is_dir() {
                    return Err(bad("Choose a folder to place the items in"));
                }
                for n in list {
                    let from = paths::existing(&root, &sub(&dir, &n))?;
                    let mut dst = paths::target(&root, &format!("{}/{n}", paths::rel(&root, &to)))?;
                    if dst.starts_with(&from) && (dst != from || moving) {
                        if dst == from { continue }
                        return Err(bad("A folder cannot be placed inside itself"));
                    }
                    let mut old = None;
                    if dst.exists() {
                        match dir.s("clash").as_str() {
                            "keep" => dst = to.join(free_name(&to, &n, from.is_dir())),
                            // The old one leaves only after the new one has arrived.
                            "replace" if dst != from && !from.starts_with(&dst) => {
                                let aside = to.join(format!(".{:08x}.old", rand::random::<u32>()));
                                std::fs::rename(&dst, &aside).map_err(io)?;
                                old = Some((aside, dst.clone()));
                            }
                            _ => return Err(bad(format!("{n} already exists there"))),
                        }
                    }
                    let _old = Aside(old);
                    if moving {
                        std::fs::rename(&from, &dst).map_err(io)?;
                        _old.gone();
                        continue;
                    }
                    let size = if from.is_dir() { paths::dir_size(&from) } else { std::fs::metadata(&from).map_err(io)?.len() };
                    if size > app.room(uid) {
                        return Err(bad("The account has no disk space left for this copy"));
                    }
                    if from.is_dir() {
                        backup::copy_tree(&from, &dst, uid, uid)?;
                    } else {
                        std::fs::copy(&from, &dst).map_err(io)?;
                    }
                    _old.gone();
                    app.add_usage(uid, size);
                }
                Ok(())
            })
            .await??;
        }
        "zip" => {
            let name = b.s("name");
            if !paths::valid_name(&name) || !name.to_lowercase().ends_with(".zip") {
                return Err(bad("The archive name must end in .zip"));
            }
            let (dir, list) = (b.clone(), names(&b)?);
            let size = os::work(h.uid, move || -> Result<u64, E> {
                let out = paths::target(&root, &sub(&dir, &name))?;
                if out.exists() {
                    return Err(bad("Something with this name already exists"));
                }
                let mut items = vec![];
                for n in list {
                    items.push((paths::existing(&root, &sub(&dir, &n))?, n));
                }
                if items.iter().map(|i| if i.0.is_dir() { paths::dir_size(&i.0) } else { 0 }).sum::<u64>() > room {
                    return Err(bad("The account needs more free disk space for this archive"));
                }
                let tmp = out.with_extension("zip.part");
                let mut z = zip::ZipWriter::new(std::fs::File::create(&tmp)?);
                for (p, n) in items {
                    if p.is_dir() {
                        backup::zip_tree(&mut z, &p, &n, |_| true)?;
                    } else {
                        z.start_file(n, zip::write::SimpleFileOptions::default().large_file(true))?;
                        std::io::copy(&mut std::fs::File::open(p)?, &mut z)?;
                    }
                }
                z.finish()?;
                std::fs::rename(&tmp, &out)?;
                Ok(std::fs::metadata(out)?.len())
            })
            .await??;
            app.add_usage(h.uid, size);
        }
        "unzip" => {
            let dir = b.clone();
            let n = os::work(h.uid, move || -> Result<u64, E> {
                let (f, to) = (paths::existing(&root, &dir.s("file"))?, paths::existing(&root, &dir.s("path"))?);
                components::unzip(std::fs::File::open(f).map_err(io)?, &to, false, room).map_err(|e| bad(format!("{e:#}")))
            })
            .await??;
            app.add_usage(h.uid, n);
        }
        _ => return Err(not_found("Unknown file action")),
    }
    ctx.log(&app, &format!("files.{op}"), h.say(&b));
    ok()
}
