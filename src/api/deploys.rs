//! Websites and applications that take their files from GitHub.
use crate::{auth::Ctx, db::J, error::*, secret, services::deploy, state::S};
use axum::{body::Bytes, extract::{ConnectInfo, Path, Query, State}, http::HeaderMap, Json};
use rusqlite::params;
use serde_json::{json, Value};

/// The application or website a request is about: (column, its id, its row).
fn subject(app: &S, ctx: &Ctx, q: &Value) -> Result<(&'static str, i64, Value), E> {
    let (a, d) = (q.i("app"), q.i("domain"));
    if a > 0 { return Ok(("app_id", a, ctx.own(app, "apps", a)?)) }
    let x = ctx.own(app, "domains", d)?;
    if x["kind"] == "alias" { return Err(bad("An alias follows the settings of its main domain")) }
    Ok(("domain_id", d, x))
}
pub async fn get(State(app): State<S>, ctx: Ctx, Query(q): Query<Value>) -> R {
    let (col, id, _) = subject(&app, &ctx, &q)?;
    let Some(mut d) = app.db.row(&format!("SELECT * FROM deploys WHERE {col}=?"), [id])? else { return Ok(Json(json!({"deploy": null}))) };
    d["has_token"] = json!(!d.s("token").is_empty());
    d.as_object_mut().unwrap().remove("token");
    // Programs with an API token have no use for it.
    if ctx.session.is_empty() { d.as_object_mut().unwrap().remove("secret"); }
    let id = d.i("id");
    Ok(Json(json!({"deploy": d, "job": app.job_json(&deploy::job(id)), "hook": format!("/api/hooks/github/{id}"), "runs": app.db.rows("SELECT * FROM deploy_runs WHERE deploy_id=? ORDER BY id DESC LIMIT 20", [id])?})))
}
pub async fn save(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    let (col, id, x) = subject(&app, &ctx, &b)?;
    let uid = x.i("user_id");
    if col == "app_id" && !crate::auth::apps_allowed(&app, uid) { return Err(forbidden("This plan does not allow running programs")) }
    let old = app.db.row(&format!("SELECT * FROM deploys WHERE {col}=?"), [id])?;
    let repo = deploy::repository(&b.s("repo")).ok_or_else(|| bad("Enter the address of a repository on GitHub, such as https://github.com/name/project"))?;
    let folder = crate::paths::clean(&b.s("folder"))?.to_string_lossy().to_string();
    let typed = b.s("token");
    if typed.len() > 400 || typed.chars().any(|c| c.is_whitespace() || c.is_control()) { return Err(bad("This is not an access token")) }
    // An empty field leaves the token alone. It never goes along to somebody else's repository.
    let same = old.as_ref().is_some_and(|o| o.s("repo").split('/').next() == repo.split('/').next());
    let token = if !typed.is_empty() { typed } else if same && !b.b("forget_token") { app.vault.unseal(&old.as_ref().unwrap().s("token")) } else { String::new() };
    let mut branch = b.s("branch");
    if branch.is_empty() { branch = deploy::default_branch(&app, &repo, &token).await?; }
    if !deploy::valid_branch(&branch) { return Err(bad("This is not a valid branch name")) }
    deploy::commit(&app, &repo, &branch, &token).await?;
    let auto = !b.has("auto") || b.b("auto");
    let sealed = if token.is_empty() { String::new() } else { app.vault.seal(&token) };
    let isnew = old.is_none();
    let new = match old {
        Some(o) => {
            app.db.exec("UPDATE deploys SET repo=?,branch=?,folder=?,token=?,auto=? WHERE id=?", params![repo, branch, folder, sealed, auto, o.i("id")])?;
            o.i("id")
        }
        None => app.db.insert(&format!("INSERT INTO deploys(user_id,{col},repo,branch,folder,token,secret,auto) VALUES(?,?,?,?,?,?,?,?)"), params![uid, id, repo, branch, folder, sealed, secret::random(40), auto])?,
    };
    if isnew { deploy::forget(&app, new); }
    ctx.log(&app, "deploy.connect", format!("{}: {repo}", x.s("name")));
    if b.b("run") { deploy::start(&app, new, None, ctx.username.clone(), ctx.is_admin())?; }
    Ok(Json(json!({"id": new, "branch": branch})))
}
fn mine(app: &S, ctx: &Ctx, id: i64) -> Result<Value, E> {
    let mut d = ctx.own(app, "deploys", id)?;
    d["name"] = json!(app.db.row("SELECT COALESCE((SELECT name FROM apps WHERE id=?),(SELECT name FROM domains WHERE id=?)) AS n", params![d["app_id"].as_i64(), d["domain_id"].as_i64()])?.unwrap_or_default().s("n"));
    Ok(d)
}
pub async fn run(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let d = mine(&app, &ctx, id)?;
    let sha = b.s("sha");
    // Only versions this place has had before.
    if !sha.is_empty() && app.db.int("SELECT COUNT(*) FROM deploy_runs WHERE deploy_id=? AND sha=?", params![id, sha])? == 0 { return Err(bad("Unknown version")) }
    deploy::start(&app, id, Some(sha).filter(|s| !s.is_empty()), ctx.username.clone(), ctx.is_admin())?;
    ctx.log(&app, "deploy.run", d.s("name"));
    ok()
}
pub async fn renew_secret(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    mine(&app, &ctx, id)?;
    app.db.exec("UPDATE deploys SET secret=?,heard=NULL WHERE id=?", params![secret::random(40), id])?;
    ok()
}
pub async fn remove(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let d = mine(&app, &ctx, id)?;
    if app.job_running(&deploy::job(id)) { return Err(bad("Wait until the current update has finished")) }
    app.db.exec("DELETE FROM deploys WHERE id=?", [id])?;
    deploy::forget(&app, id);
    ctx.log(&app, "deploy.disconnect", d.s("name"));
    ok()
}

/// GitHub calls this after a push. It proves itself with the secret, and only says that there is
/// something new: what is fetched is decided here.
pub async fn hook(State(app): State<S>, Path(id): Path<i64>, ConnectInfo(peer): ConnectInfo<std::net::SocketAddr>, h: HeaderMap, body: Bytes) -> R {
    // Per place as well: GitHub sends for everybody from the same few addresses.
    let key = format!("hook:{id}:{}", peer.ip().to_canonical());
    if app.throttled(&key) { return Err(forbidden("Too many failed attempts. Try again in 15 minutes.")) }
    let of = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let d = app.db.row("SELECT * FROM deploys WHERE id=?", [id])?.unwrap_or_default();
    if !deploy::signed(&d.s("secret"), &body, &of("x-hub-signature-256")) {
        app.failed(&key);
        return Err(forbidden("The signature is not valid"));
    }
    app.db.exec("UPDATE deploys SET heard=CURRENT_TIMESTAMP WHERE id=?", [id])?;
    if of("x-github-event") != "push" { return Ok(Json(json!({"ok": true, "started": false}))) }
    let b: Value = serde_json::from_slice(&body).map_err(|_| bad("Choose application/json as the content type"))?;
    let go = d.b("auto") && b.s("ref") == format!("refs/heads/{}", d.s("branch"));
    if go { deploy::start(&app, id, None, "GitHub".into(), false)?; }
    Ok(Json(json!({"ok": true, "started": go})))
}
