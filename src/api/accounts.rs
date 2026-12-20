use crate::{auth::{self, Ctx}, db::J, error::*, secret, services::{apps, drive, limits, tls, web}, state::S};
use axum::{extract::{Path, State}, Json};
use rusqlite::params;
use serde_json::{json, Value};

const COLS: &str = "u.id,u.username,u.name,u.email,u.role,u.parent_id,u.plan_id,u.status,u.totp_enabled,u.safety<>'{}' AS guarded,u.helper,u.api_access,u.created_at,p.name AS plan,b.username AS parent,
 (SELECT COUNT(*) FROM domains d WHERE d.user_id=u.id AND d.kind<>'alias') AS domains, (SELECT COUNT(*) FROM users c WHERE c.parent_id=u.id) AS customers";
const JOINS: &str = "users u LEFT JOIN plans p ON p.id=u.plan_id LEFT JOIN users b ON b.id=u.parent_id";

pub async fn list(State(app): State<S>, ctx: Ctx) -> R {
    let mut v = app.db.rows(&format!("SELECT {COLS} FROM {JOINS} WHERE {} ORDER BY u.username", ctx.scope("u.id")), [])?;
    for u in &mut v {
        u["disk"] = json!(app.used(u.i("id")));
    }
    Ok(Json(json!(v)))
}
pub async fn get(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    ctx.user(&app, id)?;
    let mut u = app.db.row(&format!("SELECT {COLS} FROM {JOINS} WHERE u.id=?"), [id])?.unwrap_or_default();
    u["usage"] = auth::usage_summary(&app, id)?;
    u["apps_access"] = json!(app.db.int("SELECT apps_access FROM users WHERE id=?", [id])?);
    u["apps_allowed"] = json!(auth::apps_allowed(&app, id));
    Ok(Json(u))
}

/// Check that a plan may be given to an account below `boss`.
fn plan_for(app: &S, ctx: &Ctx, plan: i64, role: &str, boss: i64) -> Result<Option<i64>, E> {
    if role == "admin" {
        return Ok(None);
    }
    let p = app.db.row("SELECT * FROM plans WHERE id=?", [plan])?.ok_or_else(|| bad("Choose a plan"))?;
    // Resellers hand out their own plans; the administrator also uses those when editing their customers.
    let good = if ctx.is_admin() { p.i("owner_id") == ctx.id || p.i("owner_id") == boss || is_admin(app, p.i("owner_id")) } else { p.i("owner_id") == ctx.id };
    if good { Ok(Some(plan)) } else { Err(bad("Choose one of your own plans")) }
}
fn is_admin(app: &S, id: i64) -> bool {
    app.db.int("SELECT COUNT(*) FROM users WHERE id=? AND role='admin'", [id]).unwrap_or(0) > 0
}

/// Nobody can hand out the API who may not use it.
fn api_value(app: &S, ctx: &Ctx, b: &Value, now: bool) -> Result<bool, E> {
    let want = if b.has("api_access") { b.b("api_access") } else { now };
    if want && !now && !ctx.is_admin() && !auth::api_allowed(app, ctx.id) {
        return Err(forbidden("Your own account has no API access, so you cannot give it to others"));
    }
    Ok(want)
}

pub async fn create(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R { Ok(Json(json!({"id": make(&app, &ctx, &b)?}))) }
pub fn make(app: &S, ctx: &Ctx, b: &Value) -> Result<i64, E> {
    ctx.staff()?;
    let name = b.s("username").to_lowercase();
    auth::valid_username(&name)?;
    let pass = b["password"].as_str().unwrap_or("");
    auth::valid_password(pass)?;
    auth::valid_person(&b.s("name"), &b.s("email"))?;
    let (role, boss) = if ctx.is_admin() {
        let role = b.s("role");
        if !["admin", "reseller", "user"].contains(&role.as_str()) {
            return Err(bad("Choose an account type"));
        }
        if role == "admin" {
            ctx.in_person()?;
        }
        let boss = if role == "user" && b.i("parent_id") > 0 { b.i("parent_id") } else { ctx.id };
        if boss != ctx.id && app.db.int("SELECT COUNT(*) FROM users WHERE id=? AND role IN('reseller','admin')", [boss])? == 0 {
            return Err(bad("The owner must be a reseller"));
        }
        (role, boss)
    } else {
        ("user".to_string(), ctx.id)
    };
    room_for_customer(app, boss)?;
    let plan = plan_for(app, ctx, b.i("plan_id"), &role, boss)?;
    if app.db.int("SELECT COUNT(*) FROM users WHERE username=?", [&name])? > 0 || app.cfg.home(&name).exists() {
        return Err(bad("This username is already taken"));
    }
    let id = app.db.insert(
        "INSERT INTO users(username,name,email,password,role,parent_id,plan_id,must_change,api_access) VALUES(?,?,?,?,?,?,?,?,?)",
        params![name, b.s("name"), b.s("email"), secret::hash_password(pass), role, boss, plan, b.b("must_change"), api_value(app, ctx, b, role == "admin")?],
    )?;
    crate::os::home(app, id, &name)?;
    ctx.log(app, "user.create", format!("{name} ({role})"));
    Ok(id)
}
fn room_for_customer(app: &S, boss: i64) -> Result<(), E> {
    let r = app.db.row("SELECT u.role,p.max_users,(SELECT COUNT(*) FROM users c WHERE c.parent_id=u.id) AS n FROM users u LEFT JOIN plans p ON p.id=u.plan_id WHERE u.id=?", [boss])?.ok_or_else(|| not_found("Account not found"))?;
    if r["role"] == "reseller" && r.i("max_users") >= 0 && r.i("n") >= r.i("max_users") {
        return Err(forbidden(format!("The reseller plan allows {} customers", r.i("max_users"))));
    }
    Ok(())
}

pub async fn update(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    ctx.staff()?;
    let u = ctx.user(&app, id)?;
    if id == ctx.id {
        return Err(bad("Change your own details on the Profile page"));
    }
    if u["role"] == "admin" {
        ctx.in_person()?;
    }
    let plan = if b.has("plan_id") && u["role"] != "admin" && !(u.b("helper") && b.i("plan_id") == 0) { plan_for(&app, &ctx, b.i("plan_id"), &u.s("role"), u.i("parent_id"))? } else { u["plan_id"].as_i64() };
    let own_apps = if b.has("apps_access") { b.i("apps_access") } else { u.i("apps_access") };
    if !(-1..=1).contains(&own_apps) {
        return Err(bad("Unknown value"));
    }
    if own_apps == 1 && u.i("apps_access") != 1 && !auth::apps_allowed(&app, ctx.id) {
        return Err(forbidden("Your own account may not use applications, so you cannot give them to others"));
    }
    let status = if b.has("status") { b.s("status") } else { u.s("status") };
    if !["active", "suspended"].contains(&status.as_str()) {
        return Err(bad("Unknown status"));
    }
    let (name, email) = (if b.has("name") { b.s("name") } else { u.s("name") }, if b.has("email") { b.s("email") } else { u.s("email") });
    if b.has("name") || b.has("email") { auth::valid_person(&name, &email)? }
    let pass = b["password"].as_str().unwrap_or("");
    if !pass.is_empty() {
        auth::valid_password(pass)?;
        app.db.exec("UPDATE users SET password=?,pass_at=unixepoch() WHERE id=?", params![secret::hash_password(pass), id])?;
        app.db.exec("DELETE FROM sessions WHERE user_id=?1 OR real_user_id=?1", [id])?;
        app.db.exec("DELETE FROM api_tokens WHERE user_id=?", [id])?;
        app.db.exec("DELETE FROM ai_links WHERE user_id=?", [id])?;
        app.db.exec("DELETE FROM passkeys WHERE user_id=?", [id])?;
        app.db.exec("DELETE FROM resets WHERE user_id=?", [id])?;
    }
    if b.b("reset_totp") {
        app.db.exec("UPDATE users SET totp_enabled=0,totp_secret='',codes='[]',safety='{}' WHERE id=?", [id])?;
    }
    // Somebody who only helped others gets hosting of their own with a plan.
    if u.b("helper") && plan.is_some() {
        if app.cfg.home(&u.s("username")).exists() { return Err(bad("This username is already taken")) }
        app.db.exec("UPDATE users SET helper=0 WHERE id=?", [id])?;
        crate::os::home(&app, id, &u.s("username"))?;
    }
    app.db.exec("UPDATE users SET name=?,email=?,plan_id=?,status=?,api_access=?,apps_access=? WHERE id=?", params![name, email, plan, status, api_value(&app, &ctx, &b, u.b("api_access"))?, own_apps, id])?;
    limits::refresh(&app);
    web::check_bandwidth(&app);
    web::reload(&app);
    apps::refresh_user(&app, id);
    let what = if status != u.s("status") { if status == "active" { "user.activate" } else { "user.suspend" } } else { "user.update" };
    ctx.log(&app, what, u.s("username"));
    ok()
}

pub async fn remove(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    ctx.staff()?;
    let u = ctx.user(&app, id)?;
    if id == ctx.id {
        return Err(bad("You cannot delete your own account"));
    }
    if u["role"] == "admin" {
        ctx.in_person()?;
    }
    if app.db.int("SELECT COUNT(*) FROM users WHERE parent_id=?", [id])? > 0 {
        return Err(bad("This account still has customers. Delete or move them first."));
    }
    if app.busy_users.lock().unwrap().contains(&id) {
        return Err(bad("A backup or restore is running for this account"));
    }
    // Databases first: if the server is down the account stays, instead of leaving orphans behind.
    for d in app.db.rows("SELECT * FROM databases WHERE user_id=?", [id])? {
        super::databases::destroy(&app, &d).await?;
    }
    for a in app.db.rows("SELECT id FROM apps WHERE user_id=?", [id])? {
        apps::stop(&app, a.i("id"));
        let _ = std::fs::remove_file(apps::log_file(&app, a.i("id")));
    }
    for d in app.db.rows("SELECT id FROM domains WHERE user_id=?", [id])? {
        super::domains::forget(&app, d.i("id"));
    }
    for d in app.db.rows("SELECT id FROM deploys WHERE user_id=?", [id])? { crate::services::deploy::forget(&app, d.i("id")); }
    crate::services::scan::forget(&app, id);
    app.db.exec("DELETE FROM use_history WHERE who=?1 OR who IN (SELECT -id FROM apps WHERE user_id=?1)", [id])?;
    super::brand::forget(&app, id);
    let copies = app.db.rows("SELECT 0 AS id,remote_id FROM cloud_backups WHERE user_id=? AND remote_id<>''", [id])?;
    let name = u.s("username");
    app.db.exec("DELETE FROM plans WHERE owner_id=? AND NOT EXISTS(SELECT 1 FROM users WHERE plan_id=plans.id)", [id])?;
    app.db.exec("DELETE FROM users WHERE id=?", [id])?;
    crate::services::brand::reload(&app);
    web::reload(&app);
    tls::reload(&app);
    if !copies.is_empty() {
        let a = app.clone();
        tokio::spawn(async move { for c in copies { let _ = drive::delete(&a, &c).await; } });
    }
    tokio::time::sleep(std::time::Duration::from_millis(300)).await; // let PHP let go of its files
    limits::forget(&app, id);
    let mut left = vec![];
    if !name.is_empty() {
        for d in [app.cfg.home(&name), app.cfg.data_dir.join("mail").join(&name), crate::services::backup::dir(&app, &name)] {
            if d.exists() && std::fs::remove_dir_all(&d).is_err() {
                left.push(d.display().to_string());
            }
        }
    }
    let _ = std::fs::remove_dir_all(app.cfg.data_dir.join("php-conf").join(format!("u{id}")));
    let _ = std::fs::remove_dir_all(app.cfg.logs().join(format!("u{id}")));
    app.usage.write().unwrap().remove(&id);
    crate::os::forget(id, &name);
    ctx.log(&app, "user.delete", &name);
    Ok(Json(json!({"ok": true, "warning": if left.is_empty() { String::new() } else { format!("Some files were in use and remain: {}", left.join(", ")) }})))
}

const LIMITS: &[&str] = &["disk_mb", "bandwidth_mb", "max_domains", "max_subdomains", "max_databases", "max_mailboxes", "max_ftp", "max_cron", "max_users", "cpu_pct", "ram_mb", "max_apps"];

pub async fn plans(State(app): State<S>, ctx: Ctx) -> R {
    ctx.staff()?;
    let w = if ctx.is_admin() { "1=1".into() } else { format!("p.owner_id={}", ctx.id) };
    let mut v = app.db.rows(&format!("SELECT p.*,u.username AS owner,u.role AS owner_role,(SELECT COUNT(*) FROM users x WHERE x.plan_id=p.id) AS accounts FROM plans p JOIN users u ON u.id=p.owner_id WHERE {w} ORDER BY p.name"), [])?;
    for p in &mut v {
        // Processor and memory in numbers are for the administrator only; a reseller picks a size.
        if ctx.is_admin() {
            let (c, r) = limits::sized(&p.s("level"), limits::room(&app, p.i("owner_id"))).unwrap_or((p.i("cpu_pct"), p.i("ram_mb")));
            p["effective"] = json!({"cpu_pct": c, "ram_mb": r, "cores": if c > 0 { (c * limits::cores()) as f64 / 100.0 } else { -1.0 }});
        } else if let Some(o) = p.as_object_mut() { o.remove("cpu_pct"); o.remove("ram_mb"); }
    }
    Ok(Json(json!(v)))
}
/// What the signed in account can share out in its plans, for the plan editor.
pub async fn plan_room(State(app): State<S>, ctx: Ctx) -> R {
    ctx.staff()?;
    let levels: Vec<Value> = limits::LEVELS.iter().map(|(n, share)| json!({"name": n, "share": share})).collect();
    let mut out = json!({"levels": levels, "own": auth::usage_summary(&app, ctx.id)?});
    if ctx.is_admin() {
        let room = limits::room(&app, ctx.id);
        let sized: Vec<Value> = limits::LEVELS.iter().filter_map(|(n, _)| limits::sized(n, room).map(|(c, r)| json!({"name": n, "cpu_pct": c, "ram_mb": r, "cores": (c * limits::cores()) as f64 / 100.0}))).collect();
        let disks = sysinfo::Disks::new_with_refreshed_list();
        let data = std::fs::canonicalize(&app.cfg.data_dir).unwrap_or(app.cfg.data_dir.clone());
        let disk = disks.list().iter().filter(|d| data.starts_with(d.mount_point())).max_by_key(|d| d.mount_point().as_os_str().len());
        out["server"] = json!({"cores": limits::cores(), "ram_mb": limits::memory_mb(), "disk_total": disk.map(|d| d.total_space()), "disk_free": disk.map(|d| d.available_space()), "accounts": app.db.int("SELECT COUNT(*) FROM users WHERE role<>'admin'", [])?});
        out["sized"] = json!(sized);
    }
    Ok(Json(out))
}
fn plan_values(ctx: &Ctx, b: &Value) -> Result<(String, Vec<i64>, String), E> {
    let n = b.s("name");
    if n.is_empty() || n.len() > 60 {
        return Err(bad("Give the plan a name"));
    }
    // A size, or exact numbers. The pages offer sizes; numbers stay for programs that use the API.
    let level = b.s("level");
    if !level.is_empty() && !limits::LEVELS.iter().any(|l| l.0 == level) { return Err(bad("Choose one of the sizes")) }
    let mut v = vec![];
    for k in LIMITS {
        // Programs written before these two existed leave them out.
        let x = match *k { "cpu_pct" | "ram_mb" if !b.has(k) => -1, "max_apps" if !b.has(k) => 20, _ => b.i(k) };
        if !(-1..=1_000_000_000).contains(&x) {
            return Err(bad("Limits are 0 or more, or -1 for unlimited"));
        }
        // A website needs some room to start at all.
        if (*k == "cpu_pct" && x != -1 && !(1..=100).contains(&x)) || (*k == "ram_mb" && x != -1 && x < 128) {
            return Err(bad("CPU is 1 to 100 percent and memory at least 128 MB, or -1 for unlimited"));
        }
        v.push(if *k == "max_users" && !ctx.is_admin() { 0 } else { x });
    }
    if !level.is_empty() { v[9] = -1; v[10] = -1; }
    v.push(b.b("allow_apps") as i64);
    Ok((n, v, level))
}
fn dup(e: rusqlite::Error) -> E {
    if e.to_string().contains("UNIQUE") { bad("You already have a plan with this name") } else { e.into() }
}
pub async fn create_plan(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    ctx.staff()?;
    let (n, v, level) = plan_values(&ctx, &b)?;
    let id = app
        .db
        .insert(
            "INSERT INTO plans(owner_id,name,disk_mb,bandwidth_mb,max_domains,max_subdomains,max_databases,max_mailboxes,max_ftp,max_cron,max_users,cpu_pct,ram_mb,max_apps,allow_apps,level) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
            params![ctx.id, n, v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7], v[8], v[9], v[10], v[11], v[12], level],
        )
        .map_err(dup)?;
    ctx.log(&app, "plan.create", n);
    Ok(Json(json!({"id": id})))
}
fn own_plan(app: &S, ctx: &Ctx, id: i64) -> Result<Value, E> {
    ctx.staff()?;
    app.db.row("SELECT * FROM plans WHERE id=?", [id])?.filter(|p| ctx.is_admin() || p.i("owner_id") == ctx.id).ok_or_else(|| not_found("Plan not found"))
}
pub async fn update_plan(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    own_plan(&app, &ctx, id)?;
    let (n, v, level) = plan_values(&ctx, &b)?;
    app.db
        .exec(
            "UPDATE plans SET name=?,disk_mb=?,bandwidth_mb=?,max_domains=?,max_subdomains=?,max_databases=?,max_mailboxes=?,max_ftp=?,max_cron=?,max_users=?,cpu_pct=?,ram_mb=?,max_apps=?,allow_apps=?,level=? WHERE id=?",
            params![n, v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7], v[8], v[9], v[10], v[11], v[12], level, id],
        )
        .map_err(dup)?;
    limits::refresh(&app);
    web::check_bandwidth(&app);
    for u in app.db.rows("SELECT id FROM users WHERE plan_id=?", [id])? {
        apps::refresh_user(&app, u.i("id"));
    }
    ctx.log(&app, "plan.update", n);
    ok()
}
pub async fn delete_plan(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let p = own_plan(&app, &ctx, id)?;
    if app.db.int("SELECT COUNT(*) FROM users WHERE plan_id=?", [id])? > 0 {
        return Err(bad("Accounts still use this plan. Move them to another plan first."));
    }
    app.db.exec("DELETE FROM plans WHERE id=?", [id])?;
    ctx.log(&app, "plan.delete", p.s("name"));
    ok()
}
