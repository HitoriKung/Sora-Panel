//! MariaDB, either the copy the panel installs and runs, or an external MySQL/MariaDB server.
use crate::{error::*, secret, state::S};
use mysql_async::{prelude::*, Conn, OptsBuilder, Row, Value as V};
use serde_json::{json, Value};
use std::{path::{Path, PathBuf}, process::Stdio, sync::Mutex, time::Duration};

static CHILD: Mutex<Option<tokio::process::Child>> = Mutex::new(None);

pub fn external(app: &S) -> bool {
    app.db.setting("mysql_mode") == "external"
}
/// A program of MariaDB, from the panel's own copy on Windows and from the system package on Linux.
pub fn bin(app: &S, name: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    let p = { let p = app.cfg.runtime().join("mariadb").join("bin").join(format!("{name}.exe")); p.exists().then_some(p) };
    #[cfg(unix)]
    let p = { let _ = app; crate::os::has(name) };
    p
}
/// For websites that connect to "localhost", which means this file to PHP on Linux.
#[cfg(unix)]
pub fn socket(app: &S) -> PathBuf {
    app.cfg.data_dir.join("mysql-run").join("mysqld.sock")
}
pub fn installed(app: &S) -> bool {
    bin(app, "mariadbd").is_some()
}
pub fn running(app: &S) -> bool {
    if external(app) {
        return !app.db.setting("mysql_host").is_empty();
    }
    let mut c = CHILD.lock().unwrap();
    c.as_mut().map(|c| matches!(c.try_wait(), Ok(None))).unwrap_or(false)
}
pub fn address(app: &S) -> (String, u16) {
    if external(app) {
        (app.db.setting("mysql_host"), app.db.setting("mysql_port").parse().unwrap_or(3306))
    } else {
        ("127.0.0.1".into(), app.cfg.mysql_port)
    }
}

pub(super) async fn connect(app: &S, user: &str, pass: &str, db: Option<&str>) -> Result<Conn, E> {
    if !running(app) {
        return Err(bad("The database server is not running. An administrator can install or start it under Server."));
    }
    let (host, port) = address(app);
    let o = OptsBuilder::default().ip_or_hostname(host).tcp_port(port).user(Some(user)).pass(Some(pass)).db_name(db).prefer_socket(false);
    tokio::time::timeout(Duration::from_secs(8), Conn::new(o)).await.map_err(|_| bad("The database server did not answer"))?.map_err(sql_err)
}
pub(super) fn sql_err(e: mysql_async::Error) -> E {
    match e {
        mysql_async::Error::Server(s) => bad(format!("MySQL error {}: {}", s.code, s.message)),
        e => bad(format!("Database connection failed: {e}")),
    }
}
pub(super) async fn root(app: &S) -> Result<Conn, E> {
    let user = if external(app) { app.db.setting("mysql_user") } else { "root".into() };
    connect(app, &user, &app.vault.unseal(&app.db.setting("mysql_pass")), None).await
}
pub async fn test(app: &S) -> Result<String, E> {
    let mut c = root(app).await?;
    let v: Option<String> = c.query_first("SELECT VERSION()").await.map_err(sql_err)?;
    Ok(v.unwrap_or_default())
}

/// Only names like user_thing reach SQL, so quoting is simple and total.
pub fn valid_ident(n: &str) -> bool {
    !n.is_empty() && n.len() <= 48 && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}
fn ident(n: &str) -> Result<&str, E> {
    if valid_ident(n) { Ok(n) } else { Err(bad("Names may only use lowercase letters, digits and underscores")) }
}
fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "''"))
}

pub async fn create_db(app: &S, name: &str) -> Result<(String, String), E> {
    let name = ident(name)?;
    let mut c = root(app).await?;
    c.query_drop(format!("CREATE DATABASE `{name}` CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci")).await.map_err(sql_err)?;
    // The console and backups use their own login, limited to this one database.
    let (user, pass) = (format!("sp_{}", secret::random(20).to_lowercase()), secret::random(32));
    if let Err(e) = create_user_on(&mut c, name, &user, &pass).await {
        let _ = c.query_drop(format!("DROP DATABASE `{name}`")).await;
        return Err(e);
    }
    Ok((user, pass))
}
async fn create_user_on(c: &mut Conn, db: &str, user: &str, pass: &str) -> Result<(), E> {
    let (db, user) = (ident(db)?, ident(user)?);
    c.query_drop(format!("CREATE USER '{user}'@'%' IDENTIFIED BY {}", quote(pass))).await.map_err(sql_err)?;
    // "_" is a wildcard inside GRANT, so it is escaped to match this database only.
    c.query_drop(format!("GRANT ALL PRIVILEGES ON `{}`.* TO '{user}'@'%'", db.replace('_', "\\_"))).await.map_err(sql_err)
}
pub async fn create_user(app: &S, db: &str, user: &str, pass: &str) -> Result<(), E> {
    create_user_on(&mut root(app).await?, db, user, pass).await
}
/// With a password that is only known in its scrambled form.
pub async fn create_user_scrambled(app: &S, db: &str, user: &str, hash: &str) -> Result<(), E> {
    if hash.len() != 41 || !hash.starts_with('*') || !hash[1..].bytes().all(|b| b.is_ascii_hexdigit()) { return Err(bad("This password cannot be taken over")) }
    let first = secret::random(32);
    let mut c = root(app).await?;
    create_user_on(&mut c, db, user, &first).await?;
    c.query_drop(format!("ALTER USER '{}'@'%' IDENTIFIED BY PASSWORD '{hash}'", ident(user)?)).await.map_err(sql_err)
}
pub async fn set_password(app: &S, user: &str, pass: &str) -> Result<(), E> {
    root(app).await?.query_drop(format!("ALTER USER '{}'@'%' IDENTIFIED BY {}", ident(user)?, quote(pass))).await.map_err(sql_err)
}
pub async fn drop_user(app: &S, user: &str) -> Result<(), E> {
    root(app).await?.query_drop(format!("DROP USER IF EXISTS '{}'@'%'", ident(user)?)).await.map_err(sql_err)
}
pub async fn drop_db(app: &S, name: &str) -> Result<(), E> {
    root(app).await?.query_drop(format!("DROP DATABASE IF EXISTS `{}`", ident(name)?)).await.map_err(sql_err)
}
pub async fn sizes(app: &S) -> Result<std::collections::HashMap<String, (u64, u64)>, E> {
    let mut c = root(app).await?;
    let r: Vec<(String, u64, u64)> = c
        .query("SELECT table_schema, CAST(COALESCE(SUM(data_length+index_length),0) AS UNSIGNED), COUNT(*) FROM information_schema.tables GROUP BY table_schema")
        .await
        .map_err(sql_err)?;
    Ok(r.into_iter().map(|(n, s, t)| (n, (s, t))).collect())
}

fn show(v: V, most: usize) -> Value {
    match v {
        V::NULL => Value::Null,
        V::Bytes(b) => match String::from_utf8(b) {
            Ok(s) if s.len() > most && s.chars().nth(most).is_some() => format!("{}…", s.chars().take(most).collect::<String>()).into(),
            Ok(s) => s.into(),
            Err(e) => format!("[binary, {} bytes]", e.as_bytes().len()).into(),
        },
        v => v.as_sql(true).trim_matches('\'').into(),
    }
}

/// Run one statement with the database's own limited login.
pub async fn console(app: &S, db: &str, user: &str, pass: &str, sql: &str) -> Result<Value, E> {
    let mut c = connect(app, user, pass, Some(db)).await?;
    ask(&mut c, sql, None, 2000).await
}
/// The same with values for the question marks, so they never become part of the statement.
pub async fn console_with(app: &S, db: &str, user: &str, pass: &str, sql: &str, values: &[Value], whole: bool) -> Result<Value, E> {
    let mut c = connect(app, user, pass, Some(db)).await?;
    let v = values.iter().map(|v| match v { Value::Null => V::NULL, Value::String(s) => V::Bytes(s.clone().into_bytes()), Value::Bool(b) => V::Int(*b as i64), v => V::Bytes(v.to_string().into_bytes()) }).collect();
    ask(&mut c, sql, Some(v), if whole { 4 << 20 } else { 2000 }).await
}
/// One statement that can only look. The server itself refuses changes in such a session.
pub async fn look(app: &S, db: &str, user: &str, pass: &str, sql: &str) -> Result<Value, E> {
    let first = sql.trim_start_matches(|c: char| c.is_whitespace() || c == '(').split(|c: char| !c.is_ascii_alphabetic()).next().unwrap_or("").to_lowercase();
    if !["select", "with", "show", "describe", "desc", "explain"].contains(&first.as_str()) { return Err(bad("Only SELECT, SHOW, DESCRIBE and EXPLAIN can be used here")) }
    let mut c = connect(app, user, pass, Some(db)).await?;
    for s in ["SET SESSION TRANSACTION READ ONLY", "SET SESSION max_statement_time=30"] { c.query_drop(s).await.map_err(sql_err)? }
    // Sent as a prepared statement, which is always a single one.
    ask(&mut c, sql, Some(vec![]), 2000).await
}
/// Tables of one database with their columns, indexes and links to each other.
pub async fn schema(app: &S, db: &str, user: &str, pass: &str) -> Result<Value, E> {
    let mut c = connect(app, user, pass, Some(db)).await?;
    let mut read = async |sql: &str| -> Result<Vec<Value>, E> {
        let mut res = c.exec_iter(sql, (db,)).await.map_err(sql_err)?;
        let cols: Vec<String> = res.columns_ref().iter().map(|c| c.name_str().to_lowercase()).collect();
        let mut v = vec![];
        while let Some(r) = res.next().await.map_err(sql_err)? {
            let r: Row = r;
            v.push(Value::Object(cols.iter().cloned().zip(r.unwrap_raw().into_iter().map(|x| show(x.unwrap_or(V::NULL), 100_000))).collect()));
        }
        Ok(v)
    };
    // "rows" is an estimate for InnoDB, good enough for a list.
    let mut tables = read("SELECT table_name AS name,table_type='VIEW' AS view,engine,table_rows AS `rows`,data_length+index_length AS size,table_collation AS collation,table_comment AS comment FROM information_schema.tables WHERE table_schema=? ORDER BY table_name LIMIT 2000").await?;
    let cols = read("SELECT table_name AS t,column_name AS name,column_type AS type,is_nullable='YES' AS nullable,column_key AS `key`,column_default AS def,extra,collation_name AS collation,column_comment AS comment FROM information_schema.columns WHERE table_schema=? ORDER BY table_name,ordinal_position LIMIT 20000").await?;
    let idx = read("SELECT table_name AS t,index_name AS name,non_unique=0 AS `unique`,GROUP_CONCAT(column_name ORDER BY seq_in_index SEPARATOR ', ') AS columns FROM information_schema.statistics WHERE table_schema=? GROUP BY table_name,index_name,non_unique ORDER BY index_name<>'PRIMARY',index_name LIMIT 10000").await?;
    let links = read("SELECT table_name AS t,constraint_name AS name,column_name AS `column`,referenced_table_name AS to_table,referenced_column_name AS to_column FROM information_schema.key_column_usage WHERE table_schema=? AND referenced_table_name IS NOT NULL LIMIT 5000").await?;
    for t in &mut tables {
        let mine = |v: &Vec<Value>| v.iter().filter(|x| x["t"] == t["name"]).cloned().collect::<Vec<_>>();
        let (a, b, c) = (mine(&cols), mine(&idx), mine(&links));
        t["columns"] = json!(a);
        t["indexes"] = json!(b);
        t["links"] = json!(c);
    }
    Ok(json!(tables))
}
pub(super) async fn ask(c: &mut Conn, sql: &str, values: Option<Vec<V>>, most: usize) -> Result<Value, E> {
    macro_rules! take {
        ($res:expr, $t:expr) => {{
            let mut res = $res;
            let cols: Vec<String> = res.columns_ref().iter().map(|c| c.name_str().to_string()).collect();
            let (affected, id) = (res.affected_rows(), res.last_insert_id());
            let (mut rows, mut more) = (vec![], false);
            while let Some(r) = res.next().await.map_err(sql_err)? {
                if rows.len() == 500 {
                    more = true;
                    break;
                }
                let r: Row = r;
                rows.push(Value::Array(r.unwrap_raw().into_iter().map(|v| show(v.unwrap_or(V::NULL), most)).collect()));
            }
            Ok(json!({"columns": cols, "rows": rows, "affected": affected, "id": id, "more": more, "ms": $t.elapsed().as_millis() as u64}))
        }};
    }
    let run = async {
        let t = std::time::Instant::now();
        match values {
            Some(v) => take!(c.exec_iter(sql, if v.is_empty() { mysql_async::Params::Empty } else { mysql_async::Params::Positional(v) }).await.map_err(sql_err)?, t),
            None => take!(c.query_iter(sql).await.map_err(sql_err)?, t),
        }
    };
    tokio::time::timeout(Duration::from_secs(30), run).await.map_err(|_| bad("The query ran longer than 30 seconds and was stopped"))?
}

fn client(app: &S, exe: &str, user: &str, pass: &str) -> Result<tokio::process::Command, E> {
    let p = bin(app, exe).ok_or_else(|| bad("Import and export need the MariaDB component. An administrator can install it under Server."))?;
    let (host, port) = address(app);
    let mut c = super::command(&p);
    c.arg("--no-defaults").args(["-h", &host, "-P", &port.to_string(), "-u", user, "--protocol=tcp"]).env("MYSQL_PWD", pass).stderr(Stdio::piped());
    Ok(c)
}
pub async fn dump(app: &S, db: &str, user: &str, pass: &str, out: &Path) -> Result<(), E> {
    let mut c = client(app, "mariadb-dump", user, pass)?;
    c.args(["--single-transaction", "--routines", "--triggers", "--default-character-set=utf8mb4", "--no-tablespaces", "--add-drop-table", db]);
    c.stdin(Stdio::null()).stdout(std::fs::File::create(out)?);
    finish(c.spawn()?).await
}
pub async fn import(app: &S, db: &str, user: &str, pass: &str, file: &Path) -> Result<(), E> {
    let mut c = client(app, "mariadb", user, pass)?;
    // --sandbox turns off client commands that read files or start programs.
    c.args(["--sandbox", "--local-infile=0", "--default-character-set=utf8mb4", db]);
    c.stdin(std::fs::File::open(file)?).stdout(Stdio::null());
    finish(c.spawn()?).await
}
async fn finish(child: tokio::process::Child) -> Result<(), E> {
    let o = tokio::time::timeout(Duration::from_secs(1800), child.wait_with_output()).await.map_err(|_| bad("The operation took too long"))??;
    if o.status.success() {
        return Ok(());
    }
    let e = String::from_utf8_lossy(&o.stderr);
    Err(bad(e.lines().last().unwrap_or("The database tool failed").to_string()))
}

/// Holds the first password for root until the server has taken it.
#[cfg(unix)]
fn first(app: &S) -> PathBuf {
    app.cfg.data_dir.join("mysql-tmp").join("first.sql")
}
#[cfg(unix)]
fn mysql_user() -> anyhow::Result<u32> {
    crate::os::service_user("mysql").ok_or_else(|| anyhow::anyhow!("the user mysql is missing"))
}
#[cfg(unix)]
fn as_mysql(c: &mut tokio::process::Command) -> anyhow::Result<()> {
    if crate::os::root() {
        let id = mysql_user()?;
        c.uid(id).gid(id);
    }
    Ok(())
}
/// Memory for the database: a tenth of the server, as most of it belongs to the websites.
fn pool_mb() -> u64 {
    if cfg!(windows) { return 256 }
    let mut s = sysinfo::System::new();
    s.refresh_memory();
    (s.total_memory() / 10 >> 20).clamp(64, 4096)
}

/// First start: create the data folder and the root password.
pub async fn init(app: &S) -> anyhow::Result<()> {
    let data = app.cfg.data_dir.join("mysql");
    if data.join("mysql").exists() {
        return Ok(());
    }
    let exe = bin(app, "mariadb-install-db").ok_or_else(|| anyhow::anyhow!("MariaDB is not installed"))?;
    let pass = secret::random(32);
    #[cfg(windows)]
    let o = super::command(&exe).arg(format!("--datadir={}", data.display())).arg(format!("--password={pass}")).output().await?;
    #[cfg(unix)]
    let o = {
        let _ = std::fs::remove_dir_all(&data); // left over from an attempt that failed
        std::fs::create_dir_all(&data)?;
        crate::os::chown(&data, mysql_user()?)?;
        // The password is set while the server starts for the first time, before it answers anyone.
        std::fs::write(first(app), format!(
            "DROP USER IF EXISTS ''@'localhost';\nALTER USER 'root'@'localhost' IDENTIFIED BY '{pass}';\nCREATE OR REPLACE USER 'root'@'127.0.0.1' IDENTIFIED BY '{pass}';\nGRANT ALL PRIVILEGES ON *.* TO 'root'@'127.0.0.1' WITH GRANT OPTION;\nDELETE FROM mysql.global_priv WHERE User='' OR (User='root' AND Host NOT IN ('localhost','127.0.0.1'));\nFLUSH PRIVILEGES;\n"
        ))?;
        let mut c = super::command(&exe);
        as_mysql(&mut c)?;
        c.env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin").arg("--no-defaults").arg(format!("--datadir={}", data.display())).args(["--auth-root-authentication-method=normal", "--skip-test-db"]).output().await?
    };
    if !o.status.success() {
        #[cfg(unix)]
        let _ = std::fs::remove_dir_all(&data);
        anyhow::bail!("database setup failed: {}", String::from_utf8_lossy(if o.stderr.is_empty() { &o.stdout } else { &o.stderr }).lines().rev().take(3).collect::<Vec<_>>().join(" "));
    }
    app.db.set_setting("mysql_pass", &app.vault.seal(&pass))?;
    Ok(())
}

/// Once per data folder: remove the shared "test" database and logins without a name.
async fn secure(app: &S) -> Result<(), E> {
    if app.db.setting("mysql_secured") == "1" {
        return Ok(());
    }
    let mut c = root(app).await?;
    for q in ["DROP DATABASE IF EXISTS test", "DELETE FROM mysql.db WHERE User=''", "DELETE FROM mysql.global_priv WHERE User=''", "FLUSH PRIVILEGES"] {
        c.query_drop(q).await.map_err(sql_err)?;
    }
    app.db.set_setting("mysql_secured", "1")?;
    Ok(())
}

pub async fn start(app: &S) -> anyhow::Result<()> {
    if external(app) {
        return test(app).await.map(|_| ()).map_err(|e| anyhow::anyhow!(e.message()));
    }
    let exe = bin(app, "mariadbd").ok_or_else(|| anyhow::anyhow!("MariaDB is not installed"))?;
    let tmp = app.cfg.data_dir.join("mysql-tmp");
    std::fs::create_dir_all(&tmp)?;
    init(app).await?;
    if std::net::TcpListener::bind(("127.0.0.1", app.cfg.mysql_port)).is_err() {
        anyhow::bail!("port {} is already in use", app.cfg.mysql_port);
    }
    std::fs::create_dir_all(app.cfg.logs())?;
    let fwd = |p: PathBuf| p.to_string_lossy().replace('\\', "/");
    let ini = app.cfg.data_dir.join("mariadb.ini");
    std::fs::write(
        &ini,
        format!(
            "[mariadbd]\nbasedir=\"{}\"\ndatadir=\"{}\"\nport={}\nbind-address=127.0.0.1\nskip-name-resolve\nlocal-infile=0\ncharacter-set-server=utf8mb4\nmax_connections=200\nmax_user_connections=40\nmax_allowed_packet=64M\ninnodb_buffer_pool_size={}M\naria_pagecache_buffer_size=16M\nkey_buffer_size=8M\nperformance_schema=OFF\nslow_query_log=1\nlong_query_time=0.5\nlog_output=TABLE\nthread_cache_size=16\ntable_open_cache=1000\ntable_definition_cache=800\ntmp_table_size=32M\nmax_heap_table_size=32M\nwait_timeout=600\n{}log-error=\"{}\"\ntmpdir=\"{}\"\n",
            if cfg!(windows) { fwd(app.cfg.runtime().join("mariadb")) } else { "/usr".into() },
            fwd(app.cfg.data_dir.join("mysql")),
            app.cfg.mysql_port,
            pool_mb(),
            if cfg!(unix) { "innodb_flush_method=O_DIRECT\n" } else { "" },
            fwd(app.cfg.logs().join("mariadb.log")),
            fwd(tmp.clone())
        ),
    )?;
    let mut c = super::command(&exe);
    c.arg(format!("--defaults-file={}", ini.display())).env("TEMP", &tmp).env("TMP", &tmp);
    #[cfg(unix)]
    {
        let (id, log, sock) = (mysql_user()?, app.cfg.logs().join("mariadb.log"), socket(app));
        std::fs::OpenOptions::new().create(true).append(true).open(&log)?;
        for p in [&ini, &tmp, &log, &sock.parent().unwrap().to_path_buf()] { crate::os::chown(p, id)?; }
        c.arg(format!("--socket={}", sock.display())).arg(format!("--pid-file={}", sock.with_extension("pid").display()));
        if first(app).exists() {
            crate::os::chown(&first(app), id)?;
            c.arg(format!("--init-file={}", first(app).display()));
        }
        as_mysql(&mut c)?;
    }
    let child = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    *CHILD.lock().unwrap() = Some(child);
    for _ in 0..120 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        if !running(app) {
            anyhow::bail!("MariaDB stopped during start. See data/logs/mariadb.log");
        }
        if test(app).await.is_ok() {
            #[cfg(unix)]
            let _ = std::fs::remove_file(first(app));
            return secure(app).await.map_err(|e| anyhow::anyhow!(e.message()));
        }
    }
    anyhow::bail!("MariaDB did not accept connections in time")
}

pub async fn stop(app: &S) {
    if external(app) || !running(app) {
        return;
    }
    if let Ok(mut c) = root(app).await {
        let _ = c.query_drop("SHUTDOWN").await;
    }
    let child = CHILD.lock().unwrap().take();
    if let Some(mut c) = child {
        if tokio::time::timeout(Duration::from_secs(20), c.wait()).await.is_err() {
            let _ = c.kill().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_and_quotes() {
        assert!(valid_ident("bob_shop1") && !valid_ident("bob`x") && !valid_ident("Bob") && !valid_ident(""));
        assert_eq!(quote(r"a'b\c"), r"'a''b\\c'");
    }
}
