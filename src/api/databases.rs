use crate::{auth::{self, Ctx}, db::J, error::*, services::{self, mysql, pma}, state::S};
use axum::{extract::{Multipart, Path, State}, response::Response, Json};
use rusqlite::params;
use serde_json::{json, Value};

pub async fn list(State(app): State<S>, ctx: Ctx) -> R {
    let mut v = app.db.rows(&format!("SELECT d.id,d.name,d.user_id,d.created_at,u.username AS owner FROM databases d JOIN users u ON u.id=d.user_id WHERE {} ORDER BY d.name", ctx.scope("d.user_id")), [])?;
    if let Some(h) = &ctx.help { v.retain(|d| h.dbs.contains(&d.i("id"))) }
    let sizes = if v.is_empty() { Default::default() } else { mysql::sizes(&app).await.unwrap_or_default() };
    for d in &mut v {
        let (size, tables) = sizes.get(&d.s("name")).copied().unwrap_or_default();
        d["size"] = json!(size);
        d["tables"] = json!(tables);
        d["users"] = json!(app.db.rows("SELECT id,username FROM db_users WHERE database_id=? ORDER BY username", [d.i("id")])?);
    }
    let (host, port) = mysql::address(&app);
    Ok(Json(json!({"databases": v, "running": mysql::running(&app), "host": host, "port": port, "phpmyadmin": pma::installed(&app)})))
}

/// Create a database and remember its console login.
pub async fn make(app: &S, uid: i64, name: &str) -> Result<i64, E> {
    let (cu, cp) = mysql::create_db(app, name).await?;
    let r = app.db.insert("INSERT INTO databases(user_id,name,console_user,console_pass) VALUES(?,?,?,?)", params![uid, name, cu, app.vault.seal(&cp)]);
    if r.is_err() {
        let _ = mysql::drop_db(app, name).await;
        let _ = mysql::drop_user(app, &cu).await;
    }
    Ok(r?)
}

/// Every database and login starts with the account name, so accounts cannot collide.
fn full(owner: &str, n: &str) -> Result<String, E> {
    let n = n.to_lowercase();
    let p = format!("{owner}_");
    let n = n.strip_prefix(&p).unwrap_or(&n);
    if n.is_empty() || n.len() > 24 || !mysql::valid_ident(n) {
        return Err(bad("Use up to 24 lowercase letters, digits or underscores"));
    }
    Ok(format!("{p}{n}"))
}

pub async fn create(State(app): State<S>, ctx: Ctx, Json(b): Json<Value>) -> R {
    let u = ctx.owner(&app, &b)?;
    auth::check_limit(&app, u.i("id"), "databases")?;
    let name = full(&u.s("username"), &b.s("name"))?;
    let user = if b.s("username").is_empty() { None } else { Some(full(&u.s("username"), &b.s("username"))?) };
    let pass = b["password"].as_str().unwrap_or("");
    if let Some(x) = &user {
        auth::valid_password(pass)?;
        if app.db.int("SELECT COUNT(*) FROM db_users WHERE username=?", [x])? > 0 {
            return Err(bad("This database user already exists"));
        }
    }
    if app.db.int("SELECT COUNT(*) FROM databases WHERE name=?", [&name])? > 0 {
        return Err(bad("This database already exists"));
    }
    let id = make(&app, u.i("id"), &name).await?;
    ctx.log(&app, "database.create", &name);
    if let Some(x) = user {
        mysql::create_user(&app, &name, &x, pass).await?;
        app.db.exec("INSERT INTO db_users(database_id,username) VALUES(?,?)", params![id, x])?;
    }
    Ok(Json(json!({"id": id, "name": name})))
}

pub async fn destroy(app: &S, d: &Value) -> Result<(), E> {
    for u in app.db.rows("SELECT username FROM db_users WHERE database_id=?", [d.i("id")])? {
        mysql::drop_user(app, &u.s("username")).await?;
    }
    mysql::drop_user(app, &d.s("console_user")).await?;
    mysql::drop_db(app, &d.s("name")).await?;
    app.db.exec("DELETE FROM databases WHERE id=?", [d.i("id")])?;
    Ok(())
}
pub async fn remove(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let d = ctx.own(&app, "databases", id)?;
    destroy(&app, &d).await?;
    ctx.log(&app, "database.delete", d.s("name"));
    ok()
}

pub async fn add_user(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let d = ctx.own(&app, "databases", id)?;
    let name = full(&d.s("owner"), &b.s("username"))?;
    let pass = b["password"].as_str().unwrap_or("");
    auth::valid_password(pass)?;
    if app.db.int("SELECT COUNT(*) FROM db_users WHERE database_id=?", [id])? >= 20 {
        return Err(bad("A database can have 20 users"));
    }
    if app.db.int("SELECT COUNT(*) FROM db_users WHERE username=?", [&name])? > 0 {
        return Err(bad("This database user already exists"));
    }
    mysql::create_user(&app, &d.s("name"), &name, pass).await?;
    app.db.exec("INSERT INTO db_users(database_id,username) VALUES(?,?)", params![id, name])?;
    ctx.log(&app, "dbuser.create", &name);
    ok()
}
fn own_user(app: &S, ctx: &Ctx, id: i64) -> Result<Value, E> {
    let u = app.db.row("SELECT * FROM db_users WHERE id=?", [id])?.ok_or_else(|| not_found("Database user not found"))?;
    ctx.own(app, "databases", u.i("database_id"))?;
    Ok(u)
}
pub async fn user_password(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let u = own_user(&app, &ctx, id)?;
    let pass = b["password"].as_str().unwrap_or("");
    auth::valid_password(pass)?;
    mysql::set_password(&app, &u.s("username"), pass).await?;
    ctx.log(&app, "dbuser.password", u.s("username"));
    ok()
}
pub async fn remove_user(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let u = own_user(&app, &ctx, id)?;
    mysql::drop_user(&app, &u.s("username")).await?;
    app.db.exec("DELETE FROM db_users WHERE id=?", [id])?;
    ctx.log(&app, "dbuser.delete", u.s("username"));
    ok()
}

pub async fn query(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let d = ctx.own(&app, "databases", id)?;
    let sql = b.s("sql");
    if sql.is_empty() || sql.len() > 1 << 20 {
        return Err(bad("Type an SQL statement"));
    }
    let (name, user, pass) = (d.s("name"), d.s("console_user"), app.vault.unseal(&d.s("console_pass")));
    if b.b("look") { return Ok(Json(mysql::look(&app, &name, &user, &pass, &sql).await?)) }
    let none = vec![];
    Ok(Json(match b["params"].as_array().or(b.b("whole").then_some(&none)) {
        Some(v) => mysql::console_with(&app, &name, &user, &pass, &sql, v, b.b("whole")).await?,
        None => mysql::console(&app, &name, &user, &pass, &sql).await?,
    }))
}
pub async fn schema(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let d = ctx.own(&app, "databases", id)?;
    Ok(Json(mysql::schema(&app, &d.s("name"), &d.s("console_user"), &app.vault.unseal(&d.s("console_pass"))).await?))
}

/// A one-time link that opens phpMyAdmin for this database.
pub async fn phpmyadmin(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let d = ctx.own(&app, "databases", id)?;
    if ctx.session.is_empty() {
        return Err(forbidden("phpMyAdmin opens from a browser session only"));
    }
    if !pma::installed(&app) {
        return Err(bad("phpMyAdmin is not installed. An administrator can install it under Software."));
    }
    if !services::running(&app, "phpmyadmin") {
        return Err(bad("phpMyAdmin is stopped. An administrator can start it under Services."));
    }
    if !mysql::running(&app) {
        return Err(bad("The database server is not running"));
    }
    ctx.log(&app, "database.phpmyadmin", d.s("name"));
    Ok(Json(json!({"port": app.cfg.pma_port, "tls": app.cfg.panel_tls, "path": pma::link(&app, &ctx, id)})))
}

pub async fn export(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> Result<Response, E> {
    let d = ctx.own(&app, "databases", id)?;
    let dir = app.cfg.data_dir.join("cache");
    std::fs::create_dir_all(&dir)?;
    let tmp = dir.join(format!("ex-{}.sql", crate::secret::random(16)));
    let r = mysql::dump(&app, &d.s("name"), &d.s("console_user"), &app.vault.unseal(&d.s("console_pass")), &tmp).await;
    let res = match r {
        Ok(_) => super::send_file(&tmp, &format!("{}.sql", d.s("name"))).await,
        Err(e) => Err(e),
    };
    // The open handle keeps the data readable; the name is cleaned up once it closes.
    tokio::spawn(async move {
        for _ in 0..120 {
            if std::fs::remove_file(&tmp).is_ok() || !tmp.exists() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        }
    });
    ctx.log(&app, "database.export", d.s("name"));
    res
}

pub async fn import(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, mut m: Multipart) -> R {
    let d = ctx.own(&app, "databases", id)?;
    while let Some(f) = m.next_field().await.map_err(|_| bad("The upload was interrupted"))? {
        if f.file_name().is_none() {
            continue;
        }
        let (tmp, name, _) = super::receive(&app, f, app.room(d.i("user_id")).min(1 << 30), None).await?;
        let r = if name.to_lowercase().ends_with(".sql") {
            mysql::import(&app, &d.s("name"), &d.s("console_user"), &app.vault.unseal(&d.s("console_pass")), &tmp).await
        } else {
            Err(bad("Choose an .sql file"))
        };
        let _ = std::fs::remove_file(tmp);
        r?;
        ctx.log(&app, "database.import", d.s("name"));
        return ok();
    }
    Err(bad("Choose an .sql file"))
}

/// Queries that took long, why, and which index would help.
pub async fn slow(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    let d = ctx.own(&app, "databases", id)?;
    if !mysql::running(&app) { return Err(bad("The database server is not running")) }
    let mut r = services::slow::look(&app, &d).await?;
    r["job"] = app.job_json(&format!("index-{id}"));
    Ok(Json(r))
}
pub async fn clear_slow(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>) -> R {
    ctx.own(&app, "databases", id)?;
    app.db.exec("DELETE FROM slow_queries WHERE database_id=?", [id])?;
    ok()
}
pub async fn add_index(State(app): State<S>, ctx: Ctx, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let d = ctx.own(&app, "databases", id)?;
    let cols: Vec<(String, i64)> = b["columns"].as_array().into_iter().flatten().filter_map(|c| Some((c[0].as_str()?.to_string(), c[1].as_i64().unwrap_or(0)))).collect();
    let (sql, running) = services::slow::index(&app, &d, &b.s("table"), &cols).await?;
    ctx.log(&app, "database.index", format!("{}: {}", d.s("name"), b.s("table")));
    Ok(Json(json!({"sql": sql, "running": running})))
}
