//! Moving in from Plesk and DirectAdmin: upload a backup, see what is inside, choose, import.
//! Everything goes through the same checks as if the account had made it by hand.
use super::{accounts, databases, domains, hosting};
use crate::{auth::{self, Ctx}, db::J, error::*, os, paths, secret, services::{backup, dns as dnsd, imap, mail, moving::{self, Goes, Look, Pw, Site}, mysql, notify, php, tls, web}, state::S};
use axum::{extract::{Multipart, Path, State}, Json};
use rusqlite::params;
use serde_json::{json, Value};
use std::{collections::{HashMap, HashSet}, io::{Read, Write}, path::PathBuf, sync::Arc};

const DAYS: i64 = 3;
/// The databases of one backup, unpacked.
const DUMPS: u64 = 20 << 30;
/// Space on the disk that always stays free for the server.
const SPARE: u64 = 2 << 30;

fn folder(app: &S) -> std::io::Result<PathBuf> {
    let d = app.cfg.data_dir.join("moves");
    std::fs::create_dir_all(&d)?;
    #[cfg(unix)]
    { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700))?; }
    Ok(d)
}
fn file_of(app: &S, id: i64) -> PathBuf { app.cfg.data_dir.join("moves").join(id.to_string()) }
fn job(id: i64) -> String { format!("move-{id}") }
fn free(app: &S) -> u64 {
    let d = sysinfo::Disks::new_with_refreshed_list();
    let n = d.iter().filter(|d| app.cfg.data_dir.starts_with(d.mount_point())).max_by_key(|d| d.mount_point().as_os_str().len()).map(|d| d.available_space()).unwrap_or(u64::MAX);
    n.saturating_sub(SPARE)
}
/// Only whoever brought a backup sees it. It can hold the data of many accounts.
fn mine(app: &S, ctx: &Ctx, id: i64) -> Result<Value, E> {
    app.db.row("SELECT * FROM moves WHERE id=? AND user_id=?", [id, ctx.id])?.ok_or_else(|| not_found("This import is no longer here"))
}

pub async fn list(State(app): State<S>, ctx: Ctx) -> R {
    let mut v = app.db.rows("SELECT id,name,size,status,note,created_at FROM moves WHERE user_id=? ORDER BY id DESC", [ctx.id])?;
    for m in &mut v { m["job"] = app.job_json(&job(m.i("id"))); }
    Ok(Json(json!({"moves": v, "days": DAYS})))
}
fn room_for_one(app: &S, ctx: &Ctx) -> Result<u64, E> {
    let most = if ctx.role == "user" { 2 } else { 40 };
    if app.db.int("SELECT COUNT(*) FROM moves WHERE user_id=? AND status IN('reading','ready','running')", [ctx.id])? >= most { return Err(bad("Too many backups are waiting. Remove one of them first.")) }
    Ok(app.room(ctx.id).min(free(app)))
}
pub async fn upload(State(app): State<S>, ctx: Ctx, mut m: Multipart) -> R {
    let max = room_for_one(&app, &ctx)?;
    folder(&app)?;
    while let Some(f) = m.next_field().await.map_err(|_| bad("The upload was interrupted"))? {
        if f.file_name().is_none() { continue }
        let (tmp, name, size) = super::receive(&app, f, max, None).await?;
        return add(&app, &ctx, &name, size, |to| Ok(std::fs::rename(&tmp, to)?));
    }
    Err(bad("Choose a backup file"))
}
/// A file that is already in the account, for example brought by FTP. Browsers give up on very large ones.
pub async fn from_file(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    let max = room_for_one(&app, &ctx)?.max(if app.quota(ctx.id).is_none() { 0 } else { free(&app) });
    folder(&app)?;
    let home = app.cfg.home(&ctx.username);
    let path = b.s("path");
    let (mut f, size) = os::by(ctx.id, || { let p = paths::existing(&home, &path)?; let f = std::fs::File::open(p)?; let m = f.metadata()?; if !m.is_file() { return Err(bad("Choose a backup file")) } Ok::<_, E>((f, m.len())) })?;
    if size > max { return Err(bad("The disk of the server has too little space left for this")) }
    let name = path.rsplit('/').next().unwrap_or("").to_string();
    let tmp = app.cfg.data_dir.join("cache").join(format!("up-{}", secret::random(16)));
    let t = tmp.clone();
    tokio::task::spawn_blocking(move || { let mut o = std::fs::File::create_new(&t)?; std::io::copy(&mut (&mut f).take(size), &mut o) }).await??;
    add(&app, &ctx, &name, size, |to| Ok(std::fs::rename(&tmp, to)?))
}
fn add(app: &S, ctx: &Ctx, name: &str, size: u64, put: impl FnOnce(&std::path::Path) -> Result<(), E>) -> R {
    let name: String = name.chars().filter(|c| !c.is_control()).take(200).collect();
    let id = app.db.insert("INSERT INTO moves(user_id,name,size,created_at) VALUES(?,?,?,?)", params![ctx.id, name, size as i64, chrono::Utc::now().timestamp()])?;
    if let Err(e) = put(&file_of(app, id)) { let _ = app.db.exec("DELETE FROM moves WHERE id=?", [id]); return Err(e) }
    ctx.log(app, "import.upload", &name);
    app.job(&job(id), "running", 0, "Looking into the file");
    let app = app.clone();
    tokio::spawn(async move {
        let _turn = turn().lock().await;
        let f = file_of(&app, id);
        let r = tokio::task::spawn_blocking(move || moving::look(&f)).await.map_err(|_| "This backup is incomplete or damaged".to_string()).and_then(|r| r.map_err(|e| e.to_string()));
        match r {
            Ok(l) => { let _ = app.db.exec("UPDATE moves SET status='ready',look=? WHERE id=?", params![public(&l).to_string(), id]); app.job(&job(id), "done", 100, ""); }
            Err(e) => {
                let _ = std::fs::remove_file(file_of(&app, id));
                let _ = app.db.exec("UPDATE moves SET status='failed',note=? WHERE id=?", params![e, id]);
                app.job(&job(id), "failed", 100, e);
            }
        }
    });
    Ok(Json(json!({"id": id})))
}
/// One backup at a time, so that imports never take the server away from the websites.
fn turn() -> &'static tokio::sync::Mutex<()> {
    static T: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
    T.get_or_init(Default::default)
}
/// What the pages show. Passwords stay out of it.
fn public(l: &Look) -> Value {
    json!({"from": if l.from == moving::From::Plesk { "Plesk" } else { "DirectAdmin" }, "accounts": l.accts.iter().map(|a| json!({
        "name": a.name, "person": a.person, "email": a.email, "reseller": a.reseller, "parent": a.parent, "password": a.pw != Pw::None, "suspended": a.suspended, "suggest": username(&a.name),
        "sites": a.sites.iter().map(|s| json!({"name": s.name, "kind": s.kind, "files": s.files, "size": s.bytes, "dns": s.dns.len(), "boxes": s.boxes.len(), "mails": s.boxes.iter().map(|b| b.mails).sum::<u64>(), "mail_size": s.boxes.iter().map(|b| b.bytes).sum::<u64>(), "forwards": s.forwards.len()})).collect::<Vec<_>>(),
        "databases": a.dbs.iter().map(|d| json!({"name": d.name, "size": d.size})).collect::<Vec<_>>(), "tasks": a.crons.len(),
    })).collect::<Vec<_>>()})
}
/// A name of another panel in the form this one uses.
fn username(old: &str) -> String {
    let s: String = old.split('@').next().unwrap_or("").to_lowercase().chars().filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit()).skip_while(|c| c.is_ascii_digit()).take(16).collect();
    if s.len() < 3 { format!("{s}web") } else { s }
}
pub async fn get(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let m = mine(&app, &ctx, id)?;
    let mut look: Value = serde_json::from_str(&m.s("look")).unwrap_or(Value::Null);
    for a in look["accounts"].as_array_mut().into_iter().flatten() {
        let n = a.s("suggest");
        a["taken"] = json!(app.db.int("SELECT COUNT(*) FROM users WHERE username=?", [&n])? > 0 || app.cfg.home(&n).exists());
        for s in a["sites"].as_array_mut().into_iter().flatten() {
            // Whether a name is here is told to everybody who tries to add it, whose it is only to its staff.
            let o = app.db.row("SELECT user_id FROM domains WHERE name=?", [s.s("name")])?;
            s["here"] = match o { None => Value::Null, Some(o) if ctx.user(&app, o.i("user_id")).is_ok() => json!(o.i("user_id")), _ => json!(0) };
        }
    }
    let result: Value = if m.s("result").is_empty() { Value::Null } else { serde_json::from_str(&app.vault.unseal(&m.s("result"))).unwrap_or(Value::Null) };
    Ok(Json(json!({"id": id, "name": m["name"], "size": m["size"], "status": m["status"], "note": m["note"], "created_at": m["created_at"], "job": app.job_json(&job(id)), "look": look, "result": result})))
}
pub async fn remove(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let m = mine(&app, &ctx, id)?;
    if app.job_running(&job(id)) { return Err(bad("Wait until this import has finished")) }
    let _ = std::fs::remove_file(file_of(&app, id));
    app.db.exec("DELETE FROM moves WHERE id=?", [id])?;
    ctx.log(&app, "import.delete", m.s("name"));
    ok()
}
/// Backups hold everything somebody owns, so they do not stay here for long.
pub fn tick(app: &S) {
    for m in app.db.rows("SELECT id,status,created_at FROM moves", []).unwrap_or_default() {
        let id = m.i("id");
        if app.job_running(&job(id)) { continue }
        if matches!(m.s("status").as_str(), "reading" | "running") { let _ = app.db.exec("UPDATE moves SET status='failed',note='The panel was restarted in the middle of it. Start again.' WHERE id=?", [id]); }
        if m.i("created_at") < chrono::Utc::now().timestamp() - DAYS * 86400 { let _ = std::fs::remove_file(file_of(app, id)); let _ = app.db.exec("DELETE FROM moves WHERE id=?", [id]); }
    }
    let known: HashSet<String> = app.db.rows("SELECT id FROM moves", []).unwrap_or_default().iter().map(|m| m.s("id")).collect();
    for f in std::fs::read_dir(app.cfg.data_dir.join("moves")).into_iter().flatten().flatten() { if !known.contains(f.file_name().to_string_lossy().as_ref()) { let _ = std::fs::remove_file(f.path()); } }
}

// ---- Import ----
#[derive(Default)]
struct Report { lines: Vec<Value>, logins: Vec<Value>, accounts: Vec<Value> }
impl Report {
    fn say(&mut self, level: &str, what: &str, name: impl Into<String>, text: impl Into<String>) { if self.lines.len() < 2000 { self.lines.push(json!({"level": level, "what": what, "name": name.into(), "text": text.into()})) } }
    fn login(&mut self, what: &str, name: &str, pass: &str) { self.logins.push(json!({"what": what, "name": name, "password": pass})) }
}
struct Home { uid: i64, user: String, dir: PathBuf, room: u64, sites: HashSet<usize>, boxes: HashMap<(usize, String), Value>, ids: HashMap<usize, i64> }
struct Want { files: bool, dbs: bool, mail: bool, dns: bool, tasks: bool, over: bool }

pub async fn run(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let m = mine(&app, &ctx, id)?;
    if m["status"] != "ready" || app.job_running(&job(id)) { return Err(bad("This backup is not ready to be imported")) }
    let look: Value = serde_json::from_str(&m.s("look")).unwrap_or_default();
    let known = look["accounts"].as_array().cloned().unwrap_or_default();
    let mut names = HashSet::new();
    let chosen: Vec<Value> = b["accounts"].as_array().into_iter().flatten().filter(|a| !a.s("to").is_empty()).cloned().collect();
    if chosen.is_empty() { return Err(bad("Choose at least one account")) }
    for a in &chosen {
        let Some(k) = known.get(a.i("i") as usize) else { return Err(bad("This account is not in the backup")) };
        if a["to"] == "new" {
            ctx.staff()?;
            let n = a.s("username").to_lowercase();
            auth::valid_username(&n)?;
            if !names.insert(n.clone()) || app.db.int("SELECT COUNT(*) FROM users WHERE username=?", [&n])? > 0 || app.cfg.home(&n).exists() { return Err(bad(format!("The username {n} is already taken"))) }
            if k["reseller"] == true && !ctx.is_admin() { return Err(forbidden("Only an administrator can import resellers. Choose one of your accounts for these websites.")) }
            if a.i("plan_id") <= 0 { return Err(bad("Choose a plan for every new account")) }
        } else { ctx.user(&app, a.i("to"))?; }
    }
    app.db.exec("UPDATE moves SET status='running' WHERE id=?", [id])?;
    app.job(&job(id), "running", 1, "Waiting for another import to finish");
    ctx.log(&app, "import.start", m.s("name"));
    let want = Want { files: b.b("files"), dbs: b.b("databases"), mail: b.b("mail"), dns: b.b("dns"), tasks: b.b("tasks"), over: b.b("over") };
    tokio::spawn(async move {
        let _turn = turn().lock().await;
        let mut rep = Report::default();
        // A task of its own, so that even a crash in here ends with an answer.
        let (a, c) = (app.clone(), ctx.clone());
        let r = tokio::spawn(async move { let r = go(&a, &c, id, chosen, want, &mut rep).await; (r, rep) }).await;
        let (r, mut rep) = r.unwrap_or_else(|_| (Err(bad("Something went wrong on the server. Details are in the panel log.")), Report::default()));
        if let Err(e) = &r { rep.say("bad", "Import", "", e.message()) }
        let trouble = rep.lines.iter().any(|l| l["level"] == "bad");
        let out = json!({"lines": rep.lines, "logins": rep.logins, "accounts": rep.accounts, "at": chrono::Utc::now().timestamp()});
        let _ = app.db.exec("UPDATE moves SET status='done',result=? WHERE id=?", params![app.vault.seal(&out.to_string()), id]);
        let _ = std::fs::remove_file(file_of(&app, id));
        app.refresh_usage().await;
        app.job(&job(id), "done", 100, "");
        notify::note(&app, ctx.id, if trouble { "bad" } else { "good" }, if trouble { "The import finished, but some parts need a look" } else { "The import finished" }, "", &format!("import/{id}"));
    });
    ok()
}

/// "shop_wp" of the old account "shop" becomes "{account}_wp".
fn rename(old: &str, old_user: &str, user: &str) -> String {
    let o = old.to_lowercase();
    let o = o.strip_prefix(&format!("{user}_")).or(o.strip_prefix(&format!("{}_", old_user.to_lowercase()))).unwrap_or(&o);
    let n: String = o.chars().map(|c| if c.is_ascii_lowercase() || c.is_ascii_digit() { c } else { '_' }).take(20).collect();
    format!("{user}_{}", if n.trim_matches('_').is_empty() { "db".into() } else { n })
}
/// The same name, or with a number behind it when it is in use.
fn unused(app: &S, table: &str, col: &str, name: &str) -> Result<String, E> {
    for n in 1..1000 {
        let x = if n == 1 { name.to_string() } else { format!("{name}{n}") };
        if app.db.int(&format!("SELECT COUNT(*) FROM {table} WHERE {col}=?"), [&x])? == 0 { return Ok(x) }
    }
    Err(bad("This name is already taken"))
}

async fn go(app: &S, ctx: &Ctx, id: i64, chosen: Vec<Value>, want: Want, rep: &mut Report) -> Result<(), E> {
    let job = job(id);
    app.job(&job, "running", 2, "Reading the backup");
    let f = file_of(app, id);
    let look = { let f = f.clone(); Arc::new(tokio::task::spawn_blocking(move || moving::look(&f)).await?.map_err(|e| bad(e.to_string()))?) };
    let (mut homes, mut made) = (HashMap::<usize, Home>::new(), HashMap::<String, i64>::new());
    // Resellers first, their customers belong below them.
    let mut order: Vec<&Value> = chosen.iter().filter(|c| (c.i("i") as usize) < look.accts.len()).collect();
    order.sort_by_key(|c| !look.accts[c.i("i") as usize].reseller);
    for c in order {
        let i = c.i("i") as usize;
        let a = &look.accts[i];
        let uid = if c["to"] == "new" {
            match account(app, ctx, c, a, &made, rep) { Ok(u) => { if a.reseller { made.insert(a.name.clone(), u); } u } Err(e) => { rep.say("bad", "Account", c.s("username"), e.message()); continue } }
        } else { c.i("to") };
        let u = ctx.user(app, uid)?;
        rep.accounts.push(json!({"id": uid, "username": u["username"]}));
        let skip: HashSet<String> = c["skip"].as_array().into_iter().flatten().filter_map(|s| s.as_str().map(String::from)).collect();
        // A second piece of the backup may go into an account that already got one.
        let room = app.room(uid).min(free(app));
        let mut h = Home { uid, user: u.s("username"), dir: app.cfg.home(&u.s("username")), room, sites: HashSet::new(), boxes: HashMap::new(), ids: HashMap::new() };
        let need: u64 = a.sites.iter().filter(|s| !skip.contains(&s.name)).map(|s| if want.files { s.bytes } else { 0 } + if want.mail { s.boxes.iter().map(|b| b.bytes).sum() } else { 0 }).sum();
        if need > room { rep.say("bad", "Account", &h.user, "The plan or the server has too little disk space for this account. Nothing of it was imported."); continue }
        for kind in ["domain", "subdomain", "alias"] {
            for (n, s) in a.sites.iter().enumerate().filter(|(_, s)| s.kind == kind && !skip.contains(&s.name)) {
                if !s.parent.is_empty() && skip.contains(&s.parent) { continue }
                match site(app, ctx, &mut h, n, s, want.over) {
                    Ok(true) => { if want.mail { boxes(app, ctx, &mut h, n, s, rep) } if want.dns { dns(app, h.ids[&n], s, rep) } }
                    Ok(false) => rep.say("warn", "Website", &s.name, "It was already in this account and stayed as it is."),
                    Err(e) => rep.say("bad", "Website", &s.name, e.message()),
                }
            }
        }
        for n in &a.notes { rep.say("warn", "Note", "", n) }
        homes.insert(i, h);
    }
    if homes.is_empty() { return Ok(()) }
    let ids: Vec<i64> = homes.values().map(|h| h.uid).collect::<HashSet<_>>().into_iter().collect();
    let mut held = vec![];
    for u in &ids { held.push(backup::busy(app, *u)?); crate::services::scan::mark(*u); }

    // ---- Files, mail and databases come out in one go ----
    let tmp = app.cfg.data_dir.join("cache").join(format!("move-{}", secret::random(10)));
    std::fs::create_dir_all(&tmp)?;
    let r = async {
        app.job(&job, "running", 5, "Copying files and mail");
        let (a, l, t, j) = (app.clone(), look.clone(), tmp.clone(), job.clone());
        let (files, dbs) = (want.files, want.dbs);
        let (homes, done) = tokio::task::spawn_blocking(move || unpack(&a, &f, &l, homes, &t, files, dbs, &j)).await??;
        for (i, h) in &homes {
            let a = &look.accts[*i];
            let mut ns: Vec<&usize> = h.sites.iter().collect();
            ns.sort();
            for n in ns {
                let s = &a.sites[*n];
                if s.kind == "alias" { rep.say("good", "Alias", &s.name, ""); continue }
                let c = done.files.get(&(*i, *n)).copied().unwrap_or(0);
                rep.say("good", if s.kind == "domain" { "Website" } else { "Subdomain" }, &s.name, if c == 0 { String::new() } else { format!("{c} files") });
                if s.kind == "domain" && want.files && s.files == 0 { rep.say("warn", "Website", &s.name, "The backup holds no files for this website.") }
            }
            for ((n, local), _) in &h.boxes { let c = done.mails.get(&(*i, *n, local.clone())).copied().unwrap_or(0); rep.say("good", "Mailbox", format!("{local}@{}", a.sites[*n].name), format!("{c} messages")) }
        }
        for (p, e) in &done.failed { rep.say("bad", "File", p, e) }
        if done.more > 0 { rep.say("bad", "File", "", format!("{} more files could not be copied", done.more)) }
        if done.full { rep.say("bad", "File", "", "The disk space ran out. The files after that are missing.") }
        for (i, h) in &homes {
            let a = &look.accts[*i];
            if want.dbs { bases(app, &job, h, *i, a, &tmp, rep).await }
            let old = if look.from == moving::From::Plesk { String::new() } else { format!("/home/{}", a.name) };
            if want.tasks { tasks(app, h, a, &old, rep) }
            for (n, id) in &h.ids {
                if let Some((c, k)) = &a.sites[*n].cert {
                    // Only one that is still good. The panel asks for its own later.
                    let has = app.db.int("SELECT COUNT(*) FROM domains WHERE id=? AND ssl_type<>''", [id]).unwrap_or(1) > 0;
                    if !has && tls::expiry(c).is_ok_and(|e| e > chrono::Utc::now()) && tls::install(app, *id, "custom", c, k).is_ok() { rep.say("good", "Certificate", &a.sites[*n].name, "") }
                }
            }
        }
        Ok::<_, E>(())
    }.await;
    let _ = std::fs::remove_dir_all(&tmp);
    drop(held);
    app.php.reset_all();
    web::reload(app);
    r
}

fn account(app: &S, ctx: &Ctx, c: &Value, a: &moving::Acct, made: &HashMap<String, i64>, rep: &mut Report) -> Result<i64, E> {
    let boss = if !ctx.is_admin() || a.reseller { ctx.id } else if c.i("parent_id") > 0 { c.i("parent_id") } else {
        match made.get(&a.parent) { Some(b) => *b, None => app.db.row("SELECT id FROM users WHERE username=? AND role='reseller'", [&a.parent])?.map(|u| u.i("id")).unwrap_or(ctx.id) }
    };
    let email = if auth::valid_person("", &a.email).is_ok() { a.email.clone() } else { String::new() };
    let person: String = a.person.chars().filter(|c| !c.is_control()).take(100).collect();
    let (pass, kept) = match &a.pw { Pw::Plain(p) if auth::valid_password(p).is_ok() => (p.clone(), true), Pw::Hash(h) if secret::foreign(h) => (secret::random(20), true), _ => (secret::random(16), false) };
    let uid = accounts::make(app, ctx, &json!({"username": c["username"], "password": pass, "name": person, "email": email, "role": if a.reseller { "reseller" } else { "user" }, "parent_id": boss, "plan_id": c["plan_id"], "must_change": !kept}))?;
    if let Pw::Hash(h) = &a.pw { if kept { app.db.exec("UPDATE users SET password=? WHERE id=?", params![h, uid])?; } }
    if a.suspended { app.db.exec("UPDATE users SET status='suspended' WHERE id=?", [uid])?; }
    let n = c.s("username").to_lowercase();
    rep.say("good", if a.reseller { "Reseller" } else { "Account" }, &n, if kept { "Signs in with the password it had before" } else { "Has a new password" });
    if !kept { rep.login("Panel", &n, &pass) }
    Ok(uid)
}
/// Create a website. False: it is here already and was not to be touched.
fn site(app: &S, ctx: &Ctx, h: &mut Home, n: usize, s: &Site, over: bool) -> Result<bool, E> {
    let here = app.db.row("SELECT id,user_id FROM domains WHERE name=?", [&s.name])?;
    let id = match here {
        Some(d) if d.i("user_id") != h.uid => return Err(bad("This domain is already on the server")),
        Some(_) if !over => return Ok(false),
        Some(d) => d.i("id"),
        None => {
            let parent = if s.parent.is_empty() { 0 } else { app.db.row("SELECT id FROM domains WHERE name=? AND user_id=?", params![s.parent, h.uid])?.ok_or_else(|| bad("Its main domain is missing"))?.i("id") };
            let (id, _) = domains::add(app, ctx, &json!({"kind": s.kind, "name": s.name, "user_id": h.uid, "parent_id": parent}))?;
            // The page that greets on new websites would hide the real one.
            if s.kind != "alias" { os::by(h.uid, || { if let Ok(p) = paths::existing(&h.dir, &format!("domains/{}/public_html/index.html", s.name)) { let _ = std::fs::remove_file(p); } }); }
            id
        }
    };
    if s.kind != "alias" {
        let root = os::by(h.uid, || { let p = paths::target(&h.dir, &s.docroot)?; std::fs::create_dir_all(&p)?; Ok::<_, E>(paths::rel(&h.dir, &p)) })?;
        if !root.starts_with("domains/") { return Err(bad("Its folder has a name that cannot be used here")) }
        app.db.exec("UPDATE domains SET docroot=? WHERE id=?", params![root, id])?;
        if !s.php.is_empty() && php::versions(app).contains(&s.php) { app.db.exec("UPDATE domains SET php_version=? WHERE id=?", params![s.php, id])?; }
    }
    h.sites.insert(n);
    h.ids.insert(n, id);
    Ok(true)
}
fn boxes(app: &S, ctx: &Ctx, h: &mut Home, n: usize, s: &Site, rep: &mut Report) {
    let dom = h.ids[&n];
    for b in &s.boxes {
        let full = format!("{}@{}", b.local, s.name);
        let r = (|| {
            if !mail::valid_local(&b.local) { return Err(bad("This address cannot be used here")) }
            if app.db.int("SELECT (SELECT COUNT(*) FROM mailboxes WHERE domain_id=?1 AND local=?2)+(SELECT COUNT(*) FROM mail_aliases WHERE domain_id=?1 AND local=?2)", params![dom, b.local])? > 0 { return Err(bad("It was already there and stayed as it is.")) }
            auth::check_limit(app, h.uid, "mailboxes")?;
            let (hash, fresh) = match &b.pw {
                Pw::Hash(x) if secret::foreign(x) => (x.clone(), None),
                Pw::Plain(p) if !p.is_empty() && p.len() <= 200 => (secret::hash_password(p), None),
                _ => { let p = secret::random(16); (secret::hash_password(&p), Some(p)) }
            };
            let mb = ((b.quota >> 20).max((b.bytes >> 20) * 3 / 2 + 1)).clamp(if b.quota == 0 { 1024 } else { 50 }, 102_400) as i64;
            let id = app.db.insert("INSERT INTO mailboxes(domain_id,local,password,quota_mb) VALUES(?,?,?,?)", params![dom, b.local, hash, mb])?;
            if let Some(p) = fresh { rep.login("Mailbox", &full, &p) }
            h.boxes.insert((n, b.local.clone()), ctx.own_via_domain(app, "mailboxes", id)?);
            Ok(())
        })();
        if let Err(e) = r { rep.say("warn", "Mailbox", full, e.message()) }
    }
    let mut count = 0;
    for (l, to) in s.forwards.iter().take(200) {
        let taken = app.db.int("SELECT COUNT(*) FROM mailboxes WHERE domain_id=? AND local=?", params![dom, l]).unwrap_or(1) > 0;
        if l == "*" { rep.say("warn", "Forwarder", format!("*@{}", s.name), "Catch-all addresses are not available here."); continue }
        if taken || !mail::valid_local(l) || !mail::valid_address(to) || *to == format!("{l}@{}", s.name) { rep.say("warn", "Forwarder", format!("{l}@{}", s.name), if taken { "A mailbox with this address exists. Forwarding needs an address of its own." } else { "This address cannot be used here" }); continue }
        if app.db.exec("INSERT OR IGNORE INTO mail_aliases(domain_id,local,dest) VALUES(?,?,?)", params![dom, l, to]).is_ok() { count += 1 }
    }
    if count > 0 { rep.say("good", "Forwarder", &s.name, format!("{count} addresses")) }
}
/// Take over the records that say something of their own. What pointed to the old server points here.
fn dns(app: &S, id: i64, s: &Site, rep: &mut Report) {
    if s.kind != "domain" || s.dns.is_empty() { return }
    let ip = app.db.setting("server_ip");
    let old: Vec<&str> = s.dns.iter().filter(|r| r.name == "@" && matches!(r.kind.as_str(), "A" | "AAAA")).map(|r| r.value.as_str()).collect();
    let (mut n, mut cleared) = (0, HashSet::new());
    for r in s.dns.iter().take(400) {
        let (mut v, k) = (r.value.clone(), r.kind.as_str());
        let here = matches!(k, "A" | "AAAA") && old.contains(&v.as_str());
        match k {
            "A" | "AAAA" if here => { if matches!(r.name.as_str(), "@" | "www" | "ftp" | "mail") || k == "AAAA" || ip.is_empty() || ip.contains(':') { continue } v = ip.clone() }
            "A" | "AAAA" | "SRV" | "CAA" => {}
            "CNAME" => if v == s.name { v = "@".into(); if matches!(r.name.as_str(), "www" | "ftp" | "mail") { continue } },
            "MX" => if v == s.name || v.ends_with(&format!(".{}", s.name)) { continue },
            "TXT" if r.name.ends_with("_domainkey") && matches!(r.name.split('.').next(), Some("x" | "default")) => continue,
            "TXT" if v.starts_with("v=spf1") => for o in &old { if !ip.is_empty() { v = v.replace(o, &ip) } },
            "TXT" => {}
            _ => continue,
        }
        let Ok((name, kind, value, ttl, prio)) = domains::dns_values(&json!({"name": r.name, "type": k, "value": v, "ttl": r.ttl.clamp(60, 604_800), "prio": r.prio}), &s.name) else { continue };
        // Something else than the panel's own choice replaces it, once.
        let group = match kind.as_str() { "A" | "AAAA" | "CNAME" if matches!(name.as_str(), "www" | "ftp" | "mail") => "type IN('A','AAAA','CNAME')", "MX" if name == "@" => "type='MX'", "TXT" if name == "_dmarc" => "type='TXT'", "TXT" if value.starts_with("v=spf1") => "type='TXT' AND value LIKE 'v=spf1%'", _ => "" };
        if !group.is_empty() && cleared.insert((name.clone(), group)) { let _ = app.db.exec(&format!("DELETE FROM dns_records WHERE domain_id=? AND name=? AND {group}"), params![id, name]); }
        let same = app.db.int("SELECT COUNT(*) FROM dns_records WHERE domain_id=? AND name=? AND type=? AND (value=? OR ?)", params![id, name, kind, value, here]).unwrap_or(1) > 0;
        if same || domains::cname_clash(app, id, 0, &name, &kind).is_err() { continue }
        if app.db.exec("INSERT INTO dns_records(domain_id,name,type,value,ttl,prio) VALUES(?,?,?,?,?,?)", params![id, name, kind, value, ttl, prio]).is_ok() { n += 1 }
    }
    dnsd::bump(app);
    if n > 0 { rep.say("good", "DNS", &s.name, format!("{n} records")) }
}

#[derive(Default)]
struct Done { files: HashMap<(usize, usize), u64>, mails: HashMap<(usize, usize, String), u64>, failed: Vec<(String, String)>, more: u64, full: bool }
/// Stream the backup once and put every entry in its place.
#[allow(clippy::too_many_arguments)]
fn unpack(app: &S, file: &std::path::Path, look: &Look, mut homes: HashMap<usize, Home>, tmp: &std::path::Path, files: bool, dbs: bool, job: &str) -> anyhow::Result<(HashMap<usize, Home>, Done)> {
    let mut d = Done::default();
    let mut links: Vec<(usize, usize, String, bool, String)> = vec![];
    let total: u64 = look.accts.iter().flat_map(|a| a.sites.iter().map(|s| s.bytes + s.boxes.iter().map(|b| b.bytes).sum::<u64>()).chain(a.dbs.iter().map(|d| d.size))).sum::<u64>().max(1);
    let (mut sum, mut shown, mut dumps) = (0u64, 5u8, DUMPS.min(free(app) / 2));
    let fail = |d: &mut Done, p: String, e: String| if d.failed.len() < 50 { d.failed.push((p, e)) } else { d.more += 1 };
    moving::walk(file, look, &mut |g, i, r| {
        sum += i.size;
        let pct = (5 + sum.saturating_mul(65) / total).min(70) as u8;
        if pct > shown { shown = pct; app.job(job, "running", pct, "Copying files and mail") }
        match g {
            Goes::File { acct, site, to } if files => {
                let Some(h) = homes.get_mut(&acct).filter(|h| h.sites.contains(&site)) else { return Ok(()) };
                if let Some((sym, t)) = &i.link { if links.len() < 20_000 { links.push((acct, site, to, *sym, t.clone())) } return Ok(()) }
                if d.full { return Ok(()) }
                let _as = os::act(h.uid);
                let r = (|| -> anyhow::Result<u64> {
                    let p = paths::target(&h.dir, &to).map_err(|e| anyhow::anyhow!(e.message()))?;
                    if i.dir { std::fs::create_dir_all(&p)?; return Ok(0) }
                    std::fs::create_dir_all(p.parent().unwrap_or(&h.dir))?;
                    let mut out = std::fs::File::create(&p)?;
                    let n = std::io::copy(&mut r.take(h.room.saturating_add(1)), &mut out)?;
                    if n > h.room { drop(out); let _ = std::fs::remove_file(&p); d.full = true; return Ok(0) }
                    if i.at > 0 { let _ = out.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(i.at as u64)); }
                    #[cfg(unix)]
                    { use std::os::unix::fs::PermissionsExt; out.set_permissions(std::fs::Permissions::from_mode(i.mode & 0o755 | 0o600))?; }
                    Ok(n)
                })();
                match r {
                    Ok(n) => { h.room -= n.min(h.room); if !i.dir && !d.full { *d.files.entry((acct, site)).or_default() += 1 } }
                    // A damaged archive ends everything, a file with an impossible name only itself.
                    Err(e) if e.to_string().contains("damaged") || e.to_string().contains("far more") => return Err(e),
                    Err(e) => fail(&mut d, to, e.to_string()),
                }
            }
            Goes::Mail { acct, site, local, folder, seen, at } => {
                let Some(h) = homes.get_mut(&acct) else { return Ok(()) };
                let Some(m) = h.boxes.get(&(site, local.clone())) else { return Ok(()) };
                if i.size > 100 << 20 || i.size > h.room { fail(&mut d, format!("{local}: {}", i.path.rsplit('/').next().unwrap_or("")), "This message is too large".into()); return Ok(()) }
                let mut raw = vec![];
                r.read_to_end(&mut raw)?;
                let known = imap::folders(app, m.i("id"));
                if !known.contains(&folder) { if known.len() < 200 { app.db.exec("INSERT OR IGNORE INTO mail_folders VALUES(?,?)", params![m.i("id"), folder])?; } }
                let id = mail::put(app, m, &folder, "", &raw, seen)?;
                let when = chrono::DateTime::from_timestamp(at, 0).unwrap_or_default().format("%Y-%m-%d %H:%M:%S").to_string();
                app.db.exec("UPDATE mail_messages SET created_at=? WHERE id=?", params![when, id])?;
                h.room -= raw.len() as u64;
                *d.mails.entry((acct, site, local)).or_default() += 1;
            }
            Goes::Dump { acct, db } if dbs && homes.contains_key(&acct) => {
                let mut out = std::fs::OpenOptions::new().create(true).append(true).open(tmp.join(format!("{acct}-{db}.sql")))?;
                dumps -= moving::launder(std::io::BufReader::with_capacity(1 << 16, r), &mut out, dumps)?.min(dumps);
                out.flush()?;
            }
            _ => {}
        }
        Ok(())
    })?;
    // Links last, so nothing is ever written through one of them.
    for (acct, site, to, sym, target) in links {
        let h = &homes[&acct];
        let _as = os::act(h.uid);
        if !sym {
            // A second name for a file that came before: make a copy.
            let item = moving::Item { path: target.trim_start_matches("./").into(), dir: false, size: 0, mode: 0, at: 0, link: None };
            let from = to.rsplit_once('/').and_then(|(d, _)| Some(format!("{d}/{}", item.path.rsplit('/').next()?)));
            let ok = from.and_then(|f| paths::existing(&h.dir, &f).ok()).is_some_and(|f| paths::target(&h.dir, &to).is_ok_and(|t| f != t && std::fs::copy(f, t).is_ok()));
            if ok { *d.files.entry((acct, site)).or_default() += 1 } else { fail(&mut d, to, "This link could not be made".into()) }
            continue;
        }
        let Some(_inside) = within(&to, &target) else { continue };
        #[cfg(unix)]
        if let Ok(p) = paths::target(&h.dir, &to) { if std::fs::symlink_metadata(&p).is_err() { if let Some(d) = p.parent() { let _ = std::fs::create_dir_all(d); } let _ = std::os::unix::fs::symlink(&target, &p); } }
    }
    Ok((homes, d))
}
/// Where a relative link leads, if that is still inside the account.
fn within(at: &str, target: &str) -> Option<String> {
    if target.is_empty() || target.starts_with('/') || target.contains('\0') { return None }
    let mut v: Vec<&str> = at.split('/').collect();
    v.pop();
    for p in target.split('/') { match p { "" | "." => {} ".." => { v.pop()?; } p => v.push(p) } }
    (!v.is_empty()).then(|| v.join("/"))
}

/// Settings files of the websites of one account: path and text.
fn settings(h: &Home, a: &moving::Acct) -> Vec<(PathBuf, String)> {
    let _as = os::act(h.uid);
    let mut v = vec![];
    for n in &h.sites {
        let s = &a.sites[*n];
        if s.kind == "alias" { continue }
        let Ok(root) = paths::existing(&h.dir, &format!("domains/{}", s.name)) else { continue };
        let all = walkdir::WalkDir::new(root).max_depth(6).into_iter().filter_entry(|e| !(e.file_type().is_dir() && matches!(e.file_name().to_str(), Some("node_modules" | "vendor" | ".git" | "uploads" | "cache"))));
        for e in all.flatten().take(200_000).filter(|e| e.file_type().is_file() && moving::SETTINGS.iter().any(|n| e.file_name() == *n)) {
            if v.len() >= 2000 { break }
            if e.metadata().is_ok_and(|m| m.len() < 1 << 20) { if let Ok(t) = std::fs::read_to_string(e.path()) { v.push((e.path().to_path_buf(), t)) } }
        }
    }
    v
}
async fn bases(app: &S, job: &str, h: &Home, i: usize, a: &moving::Acct, tmp: &std::path::Path, rep: &mut Report) {
    let found = settings(h, a);
    // Old name, new name, and the logins in the same way.
    let mut map: Vec<(String, String, Vec<(String, String)>)> = vec![];
    for (n, d) in a.dbs.iter().enumerate() {
        app.job(job, "running", (70 + n * 28 / a.dbs.len().max(1)) as u8, format!("Importing the database {}", d.name));
        let sql = tmp.join(format!("{i}-{n}.sql"));
        let r = async {
            auth::check_limit(app, h.uid, "databases")?;
            let name = unused(app, "databases", "name", &rename(&d.name, &a.name, &h.user))?;
            let id = databases::make(app, h.uid, &name).await?;
            let row = app.db.row("SELECT * FROM databases WHERE id=?", [id])?.unwrap_or_default();
            let mut note = String::new();
            if sql.exists() {
                if let Err(e) = mysql::import(app, &name, &row.s("console_user"), &app.vault.unseal(&row.s("console_pass")), &sql).await { rep.say("bad", "Database", &name, format!("The data could not be read in completely: {}", e.message())) }
            } else { note = "The backup holds no data for it".into() }
            let mut logins = vec![];
            let mut users = d.users.clone();
            users.dedup_by(|a, b| a.0 == b.0);
            if users.is_empty() { users.push((d.name.clone(), Pw::None)) }
            for (u, pw) in users.iter().take(20) {
                let new = unused(app, "db_users", "username", &rename(u, &a.name, &h.user))?;
                let pw = match pw { Pw::None => found.iter().find(|f| names_db(&f.1, &d.name)).and_then(|f| moving::password_in(&f.1)).map(Pw::Plain).unwrap_or(Pw::None), p => p.clone() };
                match &pw {
                    Pw::Hash(x) => mysql::create_user_scrambled(app, &name, &new, x).await?,
                    Pw::Plain(p) if p.len() <= 200 && !p.chars().any(|c| c.is_control()) => mysql::create_user(app, &name, &new, p).await?,
                    _ => { let p = secret::random(20); mysql::create_user(app, &name, &new, &p).await?; rep.login("Database", &new, &p) }
                }
                app.db.exec("INSERT INTO db_users(database_id,username) VALUES(?,?)", params![id, new])?;
                logins.push((u.clone(), new));
            }
            rep.say("good", "Database", &name, if note.is_empty() && name != d.name { format!("Was {}", d.name) } else { note });
            map.push((d.name.clone(), name, logins));
            Ok::<_, E>(())
        }.await;
        let _ = std::fs::remove_file(&sql);
        if let Err(e) = r { rep.say("bad", "Database", &d.name, e.message()) }
    }
    let roots: Vec<(String, String)> = h.sites.iter().map(|n| &a.sites[*n]).filter(|s| s.kind != "alias").map(|s| (s.old_root.clone(), h.dir.join(&s.docroot).to_string_lossy().into_owned())).collect();
    let home = h.dir.to_string_lossy().into_owned();
    let _as = os::act(h.uid);
    for (p, t) in found {
        let mut names = vec![];
        for (old, new, logins) in &map { if names_db(&t, old) { names.push((old.clone(), new.clone())); names.extend(logins.iter().filter(|l| l.0 != *old).cloned()); } }
        let new = moving::rename(&t, &names, &roots);
        if new == t { continue }
        let shown = p.strip_prefix(&home).unwrap_or(&p).to_string_lossy().trim_start_matches('/').to_string();
        // Written in place, so the rights of the file stay.
        match std::fs::write(&p, new) { Ok(()) => rep.say("good", "Settings file", shown, "Uses the new names now"), Err(e) => rep.say("bad", "Settings file", shown, e.to_string()) }
    }
}
fn names_db(text: &str, db: &str) -> bool { moving::rename(text, &[(db.to_string(), "\u{1}".into())], &[]).contains('\u{1}') }

/// Scheduled tasks arrive turned off: the old server may still run them.
fn tasks(app: &S, h: &Home, a: &moving::Acct, old: &str, rep: &mut Report) {
    let mut n = 0;
    let u = json!({"id": h.uid, "username": h.user});
    for (when, cmd) in a.crons.iter().take(100) {
        let r = (|| {
            auth::check_limit(app, h.uid, "cron")?;
            let (kind, command) = task(cmd, old);
            let name: String = command.rsplit('/').next().filter(|n| !n.is_empty()).unwrap_or("Task").chars().take(60).collect();
            let v = hosting::cron_values(app, &u, &json!({"name": name, "schedule": when, "kind": kind, "command": command}))?;
            app.db.exec("INSERT INTO cron_jobs(user_id,name,schedule,kind,command,php_version,enabled) VALUES(?,?,?,?,?,?,0)", params![h.uid, v.0, v.1, v.2, v.3, v.4])?;
            Ok::<_, E>(())
        })();
        match r { Ok(()) => n += 1, Err(e) => rep.say("warn", "Scheduled task", cmd.chars().take(200).collect::<String>(), e.message()) }
    }
    if n > 0 { rep.say("good", "Scheduled task", "", format!("{n} tasks, turned off until you switch them on")) }
}
fn task(cmd: &str, old: &str) -> (&'static str, String) {
    let cmd = cmd.split(" >").next().unwrap_or(cmd).split(" 2>").next().unwrap_or(cmd).trim();
    let w: Vec<&str> = cmd.split_whitespace().map(|w| w.trim_matches(['"', '\''])).collect();
    let prog = w.first().and_then(|p| p.rsplit('/').next()).unwrap_or("");
    if matches!(prog, "wget" | "curl" | "lynx") { if let Some(u) = w.iter().find(|x| x.starts_with("http://") || x.starts_with("https://")) { return ("url", u.to_string()) } }
    if prog.starts_with("php") { if let Some(f) = w[1..].iter().find(|x| !old.is_empty() && x.starts_with(old) && x.ends_with(".php")) { if w.last() == Some(f) { return ("php", f[old.len()..].trim_start_matches('/').into()) } } }
    ("command", cmd.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names() {
        assert_eq!((username("My.Shop_1"), username("42ab"), username("x")), ("myshop1".into(), "abweb".into(), "xweb".into()));
        assert_eq!((rename("bob_wp", "bob", "rob"), rename("WP-1", "bob", "rob"), rename("rob_x", "bob", "rob")), ("rob_wp".into(), "rob_wp_1".into(), "rob_x".into()));
    }
    #[test]
    fn links() {
        assert_eq!(within("domains/a/public_html/storage", "../storage/app").as_deref(), Some("domains/a/storage/app"));
        assert!(within("domains/a/x", "/etc/passwd").is_none() && within("domains/a/x", "../../../../etc").is_none() && within("domains/a/x", "../../..").is_none());
    }
    #[test]
    fn jobs() {
        assert_eq!(task("/usr/local/bin/php -q /home/bob/domains/x/a.php >/dev/null 2>&1", "/home/bob"), ("php", "domains/x/a.php".into()));
        assert_eq!(task("wget -q -O- \"https://x.org/cron.php\" > /dev/null", ""), ("url", "https://x.org/cron.php".into()));
        assert_eq!(task("/home/bob/run.sh a", "/home/bob").0, "command");
    }
}
