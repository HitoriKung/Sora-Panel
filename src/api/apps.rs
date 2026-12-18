//! Applications of customers: Node.js, Python and others, made from a template or uploaded.
use crate::{auth::{self, Ctx}, db::J, error::*, os, paths, services::{apps as sup, components, discord, guard, limits, runtimes as rt, web as sites}, state::S};
use axum::{extract::{Path, Query, State}, Json};
use rusqlite::params;
use serde_json::{json, Value};

pub async fn runtimes(State(app): State<S>, ctx: Ctx) -> R {
    let templates: Vec<_> = rt::TEMPLATES.iter().map(|t| json!({"id": t.id, "lang": t.lang, "web": t.web})).collect();
    Ok(Json(json!({"runtimes": rt::list(&app).await, "can_install": ctx.is_admin(), "templates": templates})))
}
pub async fn list(State(app): State<S>, ctx: Ctx) -> R {
    let mut v = super::hosting::all(&app, &ctx, "apps", "t.id,t.name,t.cwd,t.command,t.env,t.port,t.enabled,t.kind,t.runtime,t.setup,t.pending,t.cpu_pct,t.ram_mb,t.web,t.open", "t.name")?;
    for a in &mut v {
        let (id, uid) = (a.i("id"), a.i("user_id"));
        let (s, pid) = sup::status(&app, id);
        if s == "installing" {
            if let Some(j) = app.jobs.lock().unwrap().get(&a.s("runtime")).filter(|j| j.state == "running") { a["step"] = json!({"pct": j.pct, "msg": j.msg}) }
        }
        a["state"] = json!(s);
        a["pid"] = json!(pid);
        if pid > 0 {
            if let Some((ram, cpu)) = sup::usage(&app, uid, id) {
                a["ram"] = json!(ram);
                a["cpu"] = json!((cpu * 10.0).round() / 10.0);
            }
        }
        a["deploy"] = app.db.row("SELECT d.repo,d.branch,d.sha,d.auto,(SELECT status FROM deploy_runs r WHERE r.deploy_id=d.id ORDER BY r.id DESC LIMIT 1) AS status FROM deploys d WHERE d.app_id=?", [id])?.unwrap_or(Value::Null);
        let sites = app.db.rows("SELECT id,name,ssl_type FROM domains WHERE app_id=? AND mode='proxy' ORDER BY name", [id])?;
        a["domains"] = json!(sites.iter().map(|d| d.s("name")).collect::<Vec<_>>());
        a["sites"] = json!(sites);
    }
    Ok(Json(json!(v)))
}

fn may_run(app: &S, uid: i64) -> Result<(), E> {
    if auth::apps_allowed(app, uid) { Ok(()) } else { Err(forbidden("This plan does not allow running programs")) }
}
/// Limits of one application, inside those of the plan.
fn limits_of(b: &Value, old: &Value) -> Result<(i64, i64), E> {
    let pick = |k: &str| if b.has(k) { b.i(k) } else if old.has(k) { old.i(k) } else { -1 };
    let (cpu, ram) = (pick("cpu_pct"), pick("ram_mb"));
    if (cpu != -1 && !(1..=100).contains(&cpu)) || (ram != -1 && !(64..=10_000_000).contains(&ram)) {
        return Err(bad("CPU is 1 to 100 percent and memory at least 64 MB, or -1 for unlimited"));
    }
    Ok((cpu, ram))
}
fn name_of(b: &Value) -> Result<String, E> {
    let n = b.s("name");
    if n.is_empty() || n.chars().count() > 60 || n.chars().any(|c| c.is_control()) { return Err(bad("Give the application a name of up to 60 characters")) }
    Ok(n)
}
/// A free folder for a new application, named after it.
fn new_folder(app: &S, u: &Value, name: &str) -> Result<String, E> {
    let s: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let s = s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    let s = if s.is_empty() { "app" } else { s[..s.len().min(40)].trim_end_matches('-') };
    os::by(u.i("id"), || {
        let home = app.cfg.home(&u.s("username"));
        for n in 1..1000 {
            let rel = if n == 1 { format!("apps/{s}") } else { format!("apps/{s}-{n}") };
            let p = paths::target(&home, &rel)?;
            if !p.exists() {
                std::fs::create_dir_all(&p)?;
                return Ok(rel);
            }
        }
        Err(bad("Choose another name"))
    })
}
/// The folder the panel made for an application. Only such a folder may be emptied or deleted.
fn made_folder(app: &S, a: &Value) -> Result<String, E> {
    let parts: Vec<String> = a.s("cwd").split('/').map(String::from).collect();
    if a.s("kind").is_empty() || parts.len() < 2 || parts[0] != "apps" || parts[1].is_empty() {
        return Err(bad("The panel did not create this folder, so it leaves it alone. Use the file manager."));
    }
    let top = parts[..2].join("/");
    let others = app.db.rows("SELECT cwd FROM apps WHERE user_id=? AND id<>?", [a.i("user_id"), a.i("id")])?;
    if others.iter().any(|o| o.s("cwd") == top || o.s("cwd").starts_with(&format!("{top}/"))) { return Err(bad("Another application uses the same folder")) }
    Ok(top)
}
async fn clear(app: &S, a: &Value, username: &str) -> Result<(), E> {
    let (home, rel) = (app.cfg.home(username), made_folder(app, a)?);
    os::work(a.i("user_id"), move || {
        let p = paths::target(&home, &rel)?;
        match std::fs::remove_dir_all(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok::<_, E>(()),
        }
    })
    .await?
}
fn write_files(app: &S, uid: i64, username: &str, cwd: &str, t: &rt::Template) -> Result<(), E> {
    os::by(uid, || {
        let dir = paths::target(&app.cfg.home(username), cwd)?;
        for (name, text) in t.files {
            let f = dir.join(name);
            std::fs::create_dir_all(f.parent().unwrap())?;
            std::fs::write(f, text.replace("\r\n", "\n"))?;
        }
        Ok(())
    })
}
/// Make sure a language is there. An administrator has it installed on the way.
fn ready(app: &S, ctx: &Ctx, name: &str) -> Result<(), E> {
    if name.is_empty() || rt::version(app, name).is_some() || app.job_running(name) { return Ok(()) }
    if !ctx.is_admin() { return Err(bad("This language is not installed on the server yet. Ask your hosting provider to add it.")) }
    ctx.log(app, "component.install", name);
    components::spawn_install(app, name.to_string());
    Ok(())
}
fn runtime_of(b: &Value) -> Result<String, E> {
    let r = b.s("runtime");
    if r.is_empty() || rt::known(&r) { Ok(r) } else { Err(bad("Unknown language")) }
}
async fn choose(app: &S, lang: &str) -> Result<String, E> {
    rt::choose(app, lang).await.ok_or_else(|| bad("The release list is not available. Check the internet connection of this server."))
}
/// Send the visitors of a website to an application. A name that is not on the server yet is added,
/// as a subdomain where that fits.
fn attach(app: &S, ctx: &Ctx, uid: i64, id: i64, b: &Value) -> Result<String, E> {
    let name = b.s("domain").to_lowercase();
    let d = if b.i("domain_id") > 0 { Some(ctx.own(app, "domains", b.i("domain_id"))?) } else { app.db.row("SELECT * FROM domains WHERE name=? AND user_id=?", params![name, uid])? };
    let d = match d {
        Some(d) => d,
        None => {
            let parent = app.db.row("SELECT id FROM domains WHERE user_id=?1 AND kind='domain' AND ?2 LIKE '%.'||name ORDER BY LENGTH(name) DESC LIMIT 1", params![uid, name])?;
            let new = match parent {
                Some(p) => json!({"kind": "subdomain", "parent_id": p["id"], "name": name}),
                None => json!({"kind": "domain", "user_id": uid, "name": name}),
            };
            ctx.own(app, "domains", super::domains::add(app, ctx, &new)?.0)?
        }
    };
    if d.i("user_id") != uid { return Err(bad("The domain and the application belong to different accounts")) }
    if d["kind"] == "alias" { return Err(bad("An alias follows the settings of its main domain")) }
    app.db.exec("UPDATE domains SET mode='proxy',app_id=? WHERE id=?", [id, d.i("id")])?;
    app.db.exec("UPDATE apps SET web=1 WHERE id=?", [id])?;
    app.php.reset(d.i("id"));
    sites::reload(app);
    Ok(d.s("name"))
}

pub async fn create(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    let u = ctx.owner(&app, &b)?;
    let (uid, owner) = (u.i("id"), u.s("username"));
    may_run(&app, uid)?;
    let (name, kind, (cpu, ram)) = (name_of(&b)?, b.s("kind"), limits_of(&b, &Value::Null)?);
    auth::check_limit(&app, uid, "apps")?;
    // A port that another program on this server listens on is passed over.
    let port = app.db.rows("WITH RECURSIVE n(p) AS (SELECT 20001 UNION ALL SELECT p+1 FROM n WHERE p<29999) SELECT p FROM n WHERE p NOT IN (SELECT port FROM apps)", [])?
        .iter().map(|r| r.i("p")).find(|p| std::net::TcpListener::bind(("127.0.0.1", *p as u16)).is_ok()).ok_or_else(|| bad("No free application port is left"))?;
    let t = if kind.is_empty() || kind == "own" { None } else { Some(rt::template(&kind).ok_or_else(|| bad("Unknown kind of application"))?) };
    let mut runtime = runtime_of(&b)?;
    let (mut setup, mut command) = (b.s("setup"), b.s("command"));
    if let Some(t) = t {
        if !runtime.is_empty() && runtime.split('-').next() != Some(t.lang) { return Err(bad("Unknown language")) }
        if runtime.is_empty() { runtime = choose(&app, t.lang).await?; }
        (setup, command) = (t.setup.into(), t.command.into());
    } else if kind.is_empty() && sup::split(&command).is_empty() {
        return Err(bad("Enter a name and a start command"));
    }
    // A bot needs no address. Its token may come later, so it starts when it is there.
    let web = if b.has("web") { b.b("web") } else { t.is_none_or(|t| t.web) };
    let env = discord::with_token(&b.s("env"), &b.s("token"))?;
    let on = kind != "own" && (!discord::is(&kind) || discord::token(&env).is_some());
    ready(&app, &ctx, &runtime)?;
    let cwd = if kind.is_empty() { super::hosting::folder(&app, uid, &owner, &b.s("cwd"))? } else { new_folder(&app, &u, &name)? };
    if let Some(t) = t { write_files(&app, uid, &owner, &cwd, t)?; }
    let id = app.db.insert(
        "INSERT INTO apps(user_id,name,cwd,command,env,port,kind,runtime,setup,pending,cpu_pct,ram_mb,enabled,web,open) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
        params![uid, name, cwd, command, env, port, kind, runtime, setup, !setup.is_empty() || t.is_some(), cpu, ram, on, web, kind.is_empty() || b.b("open")],
    )?;
    let site = if b.i("domain_id") > 0 || !b.s("domain").is_empty() { attach(&app, &ctx, uid, id, &b) } else { Ok(String::new()) };
    let site = match site {
        Ok(s) => s,
        Err(e) => {
            let a = ctx.own(&app, "apps", id)?;
            if !kind.is_empty() { let _ = clear(&app, &a, &owner).await; }
            app.db.exec("DELETE FROM apps WHERE id=?", [id])?;
            return Err(e);
        }
    };
    guard::reload(&app);
    if on { sup::start(&app, id); }
    ctx.log(&app, "app.create", format!("{name}: {}", if kind.is_empty() { &command } else { &kind }));
    Ok(Json(json!({"id": id, "port": port, "cwd": cwd, "domain": site})))
}

pub async fn update(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let a = ctx.own(&app, "apps", id)?;
    let uid = a.i("user_id");
    may_run(&app, uid)?;
    let text = |k: &str| if b.has(k) { b.s(k) } else { a.s(k) };
    let name = if b.has("name") { name_of(&b)? } else { a.s("name") };
    let (cpu, ram) = limits_of(&b, &a)?;
    let command = text("command");
    // Variables can be set before the files of a project have arrived.
    if b.has("command") && sup::split(&command).is_empty() { return Err(bad("Enter a name and a start command")) }
    let cwd = if b.has("cwd") { super::hosting::folder(&app, uid, &a.s("owner"), &b.s("cwd"))? } else { a.s("cwd") };
    let runtime = if b.has("runtime") { runtime_of(&b)? } else { a.s("runtime") };
    let setup = text("setup");
    let switched = runtime != a.s("runtime");
    if switched { ready(&app, &ctx, &runtime)?; }
    // Libraries are made for one version of a language.
    let flag = |k: &str| if b.has(k) { b.b(k) } else { a.b(k) };
    let (web, open) = (flag("web"), flag("open"));
    if !web && app.db.int("SELECT COUNT(*) FROM domains WHERE app_id=? AND mode='proxy'", [id])? > 0 { return Err(bad("Disconnect the websites of this application first")) }
    let pending = a.b("pending") || switched || (setup != a.s("setup") && !setup.is_empty());
    app.db.exec(
        "UPDATE apps SET name=?,cwd=?,command=?,env=?,runtime=?,setup=?,pending=?,cpu_pct=?,ram_mb=?,web=?,open=? WHERE id=?",
        params![name, cwd, command, text("env"), runtime, setup, pending, cpu, ram, web, open, id],
    )?;
    if a.b("enabled") { sup::start(&app, id); }
    ctx.log(&app, "app.update", format!("{name}: {command}"));
    ok()
}

/// Install the libraries again. `clean` first puts the files back as they were at the beginning,
/// `detect` works out the commands from the files that are there.
pub async fn install(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let a = ctx.own(&app, "apps", id)?;
    let (uid, owner) = (a.i("user_id"), a.s("owner"));
    may_run(&app, uid)?;
    let (mut cwd, mut runtime, mut setup, mut command) = (a.s("cwd"), a.s("runtime"), a.s("setup"), a.s("command"));
    if b.b("clean") {
        let t = rt::template(&a.s("kind")).ok_or_else(|| bad("Only an application made from a template can start over"))?;
        cwd = made_folder(&app, &a)?;
        sup::stop(&app, id);
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        clear(&app, &a, &owner).await?;
        write_files(&app, uid, &owner, &cwd, t)?;
        (setup, command) = (t.setup.into(), t.command.into());
    } else if b.b("detect") {
        let home = app.cfg.home(&owner);
        let from = made_folder(&app, &a).unwrap_or(cwd);
        let (found, lang, s, c) = os::by(uid, || {
            let mut dir = paths::existing(&home, &from)?;
            // Many archives hold one folder with everything in it.
            let names: Vec<_> = std::fs::read_dir(&dir)?.flatten().filter(|e| e.file_name() != "__MACOSX" && e.file_name() != sup::ASIDE).collect();
            if let [one] = &names[..] {
                if one.file_type().is_ok_and(|t| t.is_dir()) { dir = one.path() }
            }
            let (lang, s, c) = rt::detect(&dir);
            Ok::<_, E>((paths::rel(&home.canonicalize()?, &dir), lang, s, c))
        })?;
        if s.is_empty() && c.is_empty() { return Err(bad("No known project was found. Upload the files, or enter the start command in the settings.")) }
        (cwd, setup, command) = (found, s, c);
        runtime = if lang.is_empty() { String::new() } else { choose(&app, lang).await? };
    }
    ready(&app, &ctx, &runtime)?;
    // A bot without its token is only made ready: it installs when it starts.
    let on = !discord::is(&a.s("kind")) || discord::token(&a.s("env")).is_some();
    app.db.exec("UPDATE apps SET cwd=?,runtime=?,setup=?,command=?,pending=1,enabled=? WHERE id=?", params![cwd, runtime, setup, command, on, id])?;
    if on { sup::start(&app, id) }
    ctx.log(&app, "app.install", a.s("name"));
    Ok(Json(json!({"command": command, "setup": setup, "runtime": runtime})))
}

pub async fn connect(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let a = ctx.own(&app, "apps", id)?;
    let name = attach(&app, &ctx, a.i("user_id"), id, &b)?;
    ctx.log(&app, "app.connect", format!("{}: {name}", a.s("name")));
    Ok(Json(json!({"domain": name})))
}
/// The website goes back to the files in its own folder.
pub async fn disconnect(State(app): State<S>, ctx: Ctx, Path((id, domain)): Path<(i64, i64)>) -> R {
    let a = ctx.own(&app, "apps", id)?;
    app.db.exec("UPDATE domains SET mode='php',app_id=NULL WHERE id=? AND app_id=?", [domain, id])?;
    sites::reload(&app);
    ctx.log(&app, "app.disconnect", a.s("name"));
    ok()
}
pub async fn action(State(app): State<S>, ctx: Ctx, Path((id, action)): Path<(i64, String)>) -> R {
    let a = ctx.own(&app, "apps", id)?;
    let on = match action.as_str() {
        "start" | "restart" => true,
        "stop" => false,
        _ => return Err(not_found("Unknown action")),
    };
    if on {
        may_run(&app, a.i("user_id"))?;
        if discord::is(&a.s("kind")) && discord::token(&a.s("env")).is_none() { return Err(bad("Enter the token of your bot first")) }
    }
    app.db.exec("UPDATE apps SET enabled=? WHERE id=?", params![on, id])?;
    if on { sup::start(&app, id) } else { sup::stop(&app, id) }
    ctx.log(&app, &format!("app.{action}"), a.s("name"));
    ok()
}
pub async fn log(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    ctx.own(&app, "apps", id)?;
    Ok(Json(json!({"text": super::domains::tail(&sup::log_file(&app, id))})))
}
/// What is new in the console since the last time.
pub async fn console(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Query(q): Query<Value>) -> R {
    ctx.own(&app, "apps", id)?;
    let (text, at) = sup::console(&app, id, q.has("from").then(|| q.i("from").max(0) as u64));
    Ok(Json(json!({"text": text, "at": at, "state": sup::status(&app, id).0})))
}
/// A line for the running program. It goes to the program itself, never to a shell.
pub async fn input(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let a = ctx.own(&app, "apps", id)?;
    may_run(&app, a.i("user_id"))?;
    let line = b["text"].as_str().unwrap_or("").trim_end_matches(['\r', '\n']);
    if line.len() > 4000 || line.chars().any(|c| c.is_control() && c != '\t') { return Err(bad("One line of up to 4000 characters can be sent")) }
    sup::type_in(&app, id, line).await?;
    // Without the line, which may hold a password.
    ctx.log(&app, "app.input", a.s("name"));
    ok()
}
pub async fn usage(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Query(q): Query<Value>) -> R {
    ctx.own(&app, "apps", id)?;
    Ok(Json(json!(super::dashboard::history(&app, -id, &q.s("range"))?)))
}
pub async fn remove(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Query(q): Query<Value>) -> R {
    let a = ctx.own(&app, "apps", id)?;
    let files = q.b("files");
    if files { made_folder(&app, &a)?; }
    sup::stop(&app, id);
    limits::forget_app(&app, a.i("user_id"), id);
    // Its websites show their own folder again instead of an error.
    app.db.exec("UPDATE domains SET mode='php',app_id=NULL WHERE app_id=?", [id])?;
    sites::reload(&app);
    if files {
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        clear(&app, &a, &a.s("owner")).await?;
    }
    app.db.exec("DELETE FROM apps WHERE id=?", [id])?;
    app.db.exec("DELETE FROM use_history WHERE who=?", [-id])?;
    guard::reload(&app);
    let _ = std::fs::remove_file(sup::log_file(&app, id));
    ctx.log(&app, "app.delete", a.s("name"));
    ok()
}

/// Everything the page for a Discord bot shows. The token itself never comes back.
pub async fn bot(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let a = ctx.own(&app, "apps", id)?;
    let token = discord::token(&a.s("env"));
    let (about, error) = match &token {
        None => (Value::Null, String::new()),
        Some(t) => match discord::look(&app, t).await { Ok(v) => (v, String::new()), Err(e) => (Value::Null, e.message()) },
    };
    let design = os::by(a.i("user_id"), || discord::read(&app.cfg.home(&a.s("owner")), &a.s("cwd")));
    Ok(Json(json!({"has_token": token.is_some(), "bot": about, "error": error, "design": design})))
}
/// A new token, a new design, or both. The bot starts again with them.
pub async fn set_bot(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let a = ctx.own(&app, "apps", id)?;
    may_run(&app, a.i("user_id"))?;
    let mut about = Value::Null;
    if !b.s("token").is_empty() {
        let env = discord::with_token(&a.s("env"), &b.s("token"))?;
        about = discord::look(&app, &discord::token(&env).unwrap_or_default()).await?;
        app.db.exec("UPDATE apps SET env=?,enabled=1 WHERE id=?", params![env, id])?;
    }
    if b.has("design") {
        let d = discord::design(&b["design"])?;
        os::by(a.i("user_id"), || discord::write(&app.cfg.home(&a.s("owner")), &a.s("cwd"), &d))?;
    }
    if a.b("enabled") || !about.is_null() { sup::start(&app, id) }
    ctx.log(&app, "app.bot", a.s("name"));
    Ok(Json(json!({"ok": true, "bot": about})))
}
