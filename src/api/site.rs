//! More for one website: PHP extensions and functions, error pages, protection of pictures and Laravel.
use crate::{auth::Ctx, db::J, error::*, services::{errors, laravel, packages, php, web}, state::S};
use axum::{extract::{Path, State}, Json};
use rusqlite::params;
use serde_json::{json, Value};

fn site(app: &S, ctx: &Ctx, id: i64) -> Result<Value, E> {
    let d = ctx.own(app, "domains", id)?;
    if d["kind"] == "alias" { return Err(bad("An alias follows the settings of its main domain")) }
    Ok(d)
}
fn settings(d: &Value) -> Value { serde_json::from_str(&d.s("php_settings")).unwrap_or_else(|_| json!({})) }

// ---- PHP extensions and functions ----
pub async fn php_get(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let d = site(&app, &ctx, id)?;
    let set = settings(&d);
    let v = php::pick(&app, &d.s("php_version")).unwrap_or_default();
    let all = php::extensions(&v);
    let on: Vec<String> = php::chosen(&all, &set).into_iter().map(|e| e.name).collect();
    let list: Vec<Value> = all.iter().map(|e| {
        let by: Vec<&str> = php::needed_by(&e.name).into_iter().filter(|n| on.iter().any(|o| o == n)).collect();
        json!({"name": e.name, "on": on.contains(&e.name), "default": e.default, "needed_by": by})
    }).collect();
    let funcs: Vec<Value> = php::FUNCS.iter().map(|f| json!({"name": f, "on": set["funcs"].as_array().is_some_and(|a| a.iter().any(|x| x == f))})).collect();
    let extra = if ctx.is_admin() && !v.is_empty() { packages::extras(&v, &all).await } else { vec![] };
    Ok(Json(json!({"version": v, "extensions": list, "functions": funcs, "may_run": php::may_run_programs(&app, d.i("user_id")), "policy": app.db.setting("php_exec") == "1", "extra": extra, "job": app.job_json(&format!("phpext-{v}"))})))
}
pub async fn php_save(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let d = site(&app, &ctx, id)?;
    let mut set = settings(&d);
    let v = php::pick(&app, &d.s("php_version")).ok_or_else(|| bad("This PHP version is not installed"))?;
    let all = php::extensions(&v);
    if let Some(m) = b["ext"].as_object() {
        let mut keep = serde_json::Map::new();
        for (k, on) in m {
            let e = all.iter().find(|e| e.name == *k).ok_or_else(|| bad(format!("{k} is not an extension of PHP {v}")))?;
            let on = on.as_bool().ok_or_else(|| bad("Turn extensions on or off"))?;
            // Only differences from the default are kept, so new defaults of the server still arrive.
            if on != e.default { keep.insert(k.clone(), on.into()); }
        }
        set["ext"] = keep.into();
    }
    if let Some(a) = b["funcs"].as_array() {
        if ctx.help.is_some() { return Err(forbidden("Only the owner can change which functions PHP may use")) }
        let list: Vec<&str> = a.iter().filter_map(|f| f.as_str()).collect();
        if list.iter().any(|f| !php::FUNCS.contains(f)) { return Err(bad("Unknown function")) }
        if !list.is_empty() && !php::may_run_programs(&app, d.i("user_id")) { return Err(forbidden("Only an administrator can allow these functions on this server")) }
        set["funcs"] = json!(list);
    }
    app.db.exec("UPDATE domains SET php_settings=? WHERE id=?", params![set.to_string(), id])?;
    app.php.reset(id);
    web::reload(&app);
    ctx.log(&app, "domain.php", d.s("name"));
    ok()
}
/// Install one more extension for a version of PHP, for every website.
pub async fn php_install(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    ctx.admin()?;
    let (v, name) = (b.s("version"), b.s("name"));
    if !php::versions(&app).contains(&v) { return Err(bad("This PHP version is not installed")) }
    if !packages::EXTRA.iter().any(|e| e.0 == name) { return Err(bad("This extension cannot be installed from here")) }
    let job = format!("phpext-{v}");
    if app.job_running(&job) { return Err(bad("An installation for this version is already running")) }
    app.job(&job, "running", 0, format!("Installing {name}"));
    let a = app.clone();
    tokio::spawn(async move {
        match packages::extension(&a, &v, &name).await {
            Ok(_) => a.job(&job, "done", 100, format!("{name} installed")),
            Err(e) => a.job(&job, "failed", 0, format!("{e:#}")),
        }
    });
    ctx.log(&app, "php.extension", b.s("name"));
    ok()
}
/// Whether customers may give PHP the functions that start programs.
pub async fn php_policy(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    ctx.admin()?;
    app.db.set_setting("php_exec", if b.b("allow") { "1" } else { "0" })?;
    app.php.reset_all();
    ctx.log(&app, "php.policy", if b.b("allow") { "allow" } else { "deny" });
    ok()
}

// ---- Error pages ----
fn stored(d: &Value, col: &str) -> Value { serde_json::from_str(&d.s(col)).ok().filter(|v: &Value| v.is_object()).unwrap_or_else(|| json!({})) }
pub async fn pages_get(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let d = site(&app, &ctx, id)?;
    let mut e = stored(&d, "error_pages");
    if e.s("style").is_empty() { e = json!({"on": false, "style": "soft", "color": "#6a3bd1", "logo": "", "home": true}) }
    Ok(Json(json!({"errors": e, "hotlink": stored(&d, "hotlink")})))
}
pub async fn pages_save(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let d = site(&app, &ctx, id)?;
    let e = errors::clean(&b).map_err(bad)?;
    app.db.exec("UPDATE domains SET error_pages=? WHERE id=?", params![e.to_string(), id])?;
    web::reload(&app);
    ctx.log(&app, "domain.errors", d.s("name"));
    ok()
}
/// The page as it would look, for the preview next to the form.
pub async fn pages_preview(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    site(&app, &ctx, id)?;
    let e = errors::clean(&b).map_err(bad)?;
    Ok(Json(json!({"html": errors::render(if b.i("code") == 500 { 500 } else { 404 }, &e, b.s("lang") == "th")})))
}
pub async fn hotlink_save(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let d = site(&app, &ctx, id)?;
    let allow = b.s("allow");
    if allow.len() > 2000 { return Err(bad("The list is too long")) }
    for n in allow.split([' ', ',', '\n']).map(str::trim).filter(|x| !x.is_empty()) {
        let n = n.trim_start_matches("*.");
        if !n.contains('.') || !n.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'.' || c == b'-') { return Err(bad(format!("{n} is not a domain name"))) }
    }
    let h = json!({"on": b.b("on"), "allow": allow.trim(), "engines": b.b("engines")});
    app.db.exec("UPDATE domains SET hotlink=? WHERE id=?", params![h.to_string(), id])?;
    web::reload(&app);
    ctx.log(&app, "domain.hotlink", d.s("name"));
    ok()
}

// ---- Laravel ----
pub async fn laravel_get(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let d = site(&app, &ctx, id)?;
    Ok(Json(laravel::describe(&app, &d)))
}
pub async fn laravel_act(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let d = site(&app, &ctx, id)?;
    if d["mode"] != "php" { return Err(bad("Laravel needs a PHP website")) }
    laravel::act(&app, &ctx, &d, &b).await?;
    ctx.log(&app, "laravel", format!("{} {}", d.s("name"), b.s("action")));
    ok()
}
