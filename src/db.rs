use rusqlite::{types::ValueRef, Connection, Params};
use serde_json::{Map, Value};
use std::{path::Path, sync::Mutex};

pub struct Db(Mutex<Connection>);
type Res<T> = rusqlite::Result<T>;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS plans(
  id INTEGER PRIMARY KEY, owner_id INTEGER NOT NULL, name TEXT NOT NULL,
  disk_mb INTEGER NOT NULL DEFAULT 1024, bandwidth_mb INTEGER NOT NULL DEFAULT 10240,
  max_domains INTEGER NOT NULL DEFAULT 1, max_subdomains INTEGER NOT NULL DEFAULT 5,
  max_databases INTEGER NOT NULL DEFAULT 1, max_mailboxes INTEGER NOT NULL DEFAULT 5,
  max_ftp INTEGER NOT NULL DEFAULT 2, max_cron INTEGER NOT NULL DEFAULT 2,
  max_users INTEGER NOT NULL DEFAULT 0, allow_apps INTEGER NOT NULL DEFAULT 0,
  UNIQUE(owner_id,name));
CREATE TABLE IF NOT EXISTS users(
  id INTEGER PRIMARY KEY, username TEXT NOT NULL UNIQUE COLLATE NOCASE, name TEXT NOT NULL DEFAULT '',
  email TEXT NOT NULL DEFAULT '', password TEXT NOT NULL,
  role TEXT NOT NULL CHECK(role IN('admin','reseller','user')),
  parent_id INTEGER REFERENCES users(id), plan_id INTEGER REFERENCES plans(id),
  status TEXT NOT NULL DEFAULT 'active', totp_secret TEXT NOT NULL DEFAULT '', totp_enabled INTEGER NOT NULL DEFAULT 0,
  totp_last INTEGER NOT NULL DEFAULT 0, must_change INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);
CREATE TABLE IF NOT EXISTS sessions(
  token TEXT PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  real_user_id INTEGER REFERENCES users(id) ON DELETE CASCADE, ip TEXT NOT NULL, agent TEXT NOT NULL DEFAULT '',
  created_at INTEGER NOT NULL, seen_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS api_tokens(
  id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, name TEXT NOT NULL,
  token TEXT NOT NULL UNIQUE, created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP, used_at TEXT);
CREATE TABLE IF NOT EXISTS apps(
  id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, name TEXT NOT NULL,
  cwd TEXT NOT NULL, command TEXT NOT NULL, env TEXT NOT NULL DEFAULT '', port INTEGER NOT NULL UNIQUE,
  enabled INTEGER NOT NULL DEFAULT 1, created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);
CREATE TABLE IF NOT EXISTS domains(
  id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  name TEXT NOT NULL UNIQUE COLLATE NOCASE, kind TEXT NOT NULL CHECK(kind IN('domain','subdomain','alias')),
  parent_id INTEGER REFERENCES domains(id) ON DELETE CASCADE, docroot TEXT NOT NULL DEFAULT '',
  mode TEXT NOT NULL DEFAULT 'php' CHECK(mode IN('php','static','proxy','redirect')),
  php_version TEXT NOT NULL DEFAULT '', php_settings TEXT NOT NULL DEFAULT '{}',
  app_id INTEGER REFERENCES apps(id) ON DELETE SET NULL, redirect_url TEXT NOT NULL DEFAULT '',
  force_https INTEGER NOT NULL DEFAULT 0, rewrite INTEGER NOT NULL DEFAULT 1, listing INTEGER NOT NULL DEFAULT 0,
  status TEXT NOT NULL DEFAULT 'active', ssl_type TEXT NOT NULL DEFAULT '', ssl_expires TEXT NOT NULL DEFAULT '',
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);
CREATE TABLE IF NOT EXISTS redirects(
  id INTEGER PRIMARY KEY, domain_id INTEGER NOT NULL REFERENCES domains(id) ON DELETE CASCADE,
  path TEXT NOT NULL, target TEXT NOT NULL, code INTEGER NOT NULL DEFAULT 301, UNIQUE(domain_id,path));
CREATE TABLE IF NOT EXISTS protected_dirs(
  id INTEGER PRIMARY KEY, domain_id INTEGER NOT NULL REFERENCES domains(id) ON DELETE CASCADE,
  path TEXT NOT NULL, username TEXT NOT NULL, password TEXT NOT NULL, UNIQUE(domain_id,path,username));
CREATE TABLE IF NOT EXISTS databases(
  id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, name TEXT NOT NULL UNIQUE,
  console_user TEXT NOT NULL, console_pass TEXT NOT NULL, created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);
CREATE TABLE IF NOT EXISTS db_users(
  id INTEGER PRIMARY KEY, database_id INTEGER NOT NULL REFERENCES databases(id) ON DELETE CASCADE, username TEXT NOT NULL UNIQUE,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);
CREATE TABLE IF NOT EXISTS dns_records(
  id INTEGER PRIMARY KEY, domain_id INTEGER NOT NULL REFERENCES domains(id) ON DELETE CASCADE,
  name TEXT NOT NULL, type TEXT NOT NULL, value TEXT NOT NULL, ttl INTEGER NOT NULL DEFAULT 3600, prio INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS mailboxes(
  id INTEGER PRIMARY KEY, domain_id INTEGER NOT NULL REFERENCES domains(id) ON DELETE CASCADE, local TEXT NOT NULL,
  password TEXT NOT NULL, quota_mb INTEGER NOT NULL DEFAULT 250, created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP, UNIQUE(domain_id,local));
CREATE TABLE IF NOT EXISTS mail_aliases(
  id INTEGER PRIMARY KEY, domain_id INTEGER NOT NULL REFERENCES domains(id) ON DELETE CASCADE, local TEXT NOT NULL, dest TEXT NOT NULL, UNIQUE(domain_id,local,dest));
CREATE TABLE IF NOT EXISTS mail_messages(
  id INTEGER PRIMARY KEY AUTOINCREMENT, mailbox_id INTEGER NOT NULL REFERENCES mailboxes(id) ON DELETE CASCADE, folder TEXT NOT NULL DEFAULT 'inbox',
  sender TEXT NOT NULL, rcpt TEXT NOT NULL DEFAULT '', subject TEXT NOT NULL, size INTEGER NOT NULL, seen INTEGER NOT NULL DEFAULT 0, file TEXT NOT NULL,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);
CREATE TABLE IF NOT EXISTS ftp_accounts(
  id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, username TEXT NOT NULL UNIQUE COLLATE NOCASE,
  password TEXT NOT NULL, path TEXT NOT NULL DEFAULT '', created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);
CREATE TABLE IF NOT EXISTS cron_jobs(
  id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, name TEXT NOT NULL, schedule TEXT NOT NULL,
  kind TEXT NOT NULL CHECK(kind IN('php','url','backup','command')), command TEXT NOT NULL DEFAULT '', php_version TEXT NOT NULL DEFAULT '',
  enabled INTEGER NOT NULL DEFAULT 1, last_run TEXT, last_status TEXT NOT NULL DEFAULT '', last_output TEXT NOT NULL DEFAULT '');
CREATE TABLE IF NOT EXISTS backup_schedules(
  user_id INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE, every TEXT NOT NULL, at TEXT NOT NULL, day INTEGER NOT NULL DEFAULT 1, zone INTEGER NOT NULL DEFAULT 0, keep INTEGER NOT NULL DEFAULT 5,
  enabled INTEGER NOT NULL DEFAULT 1, last INTEGER NOT NULL DEFAULT 0, status TEXT NOT NULL DEFAULT '', note TEXT NOT NULL DEFAULT '');
CREATE TABLE IF NOT EXISTS backups(
  id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, file TEXT NOT NULL, size INTEGER NOT NULL DEFAULT 0,
  status TEXT NOT NULL DEFAULT 'running', note TEXT NOT NULL DEFAULT '', created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);
CREATE TABLE IF NOT EXISTS audit(
  id INTEGER PRIMARY KEY, at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP, actor TEXT NOT NULL, action TEXT NOT NULL, detail TEXT NOT NULL DEFAULT '', ip TEXT NOT NULL DEFAULT '');
CREATE TABLE IF NOT EXISTS traffic(
  domain_id INTEGER NOT NULL REFERENCES domains(id) ON DELETE CASCADE, day TEXT NOT NULL, hits INTEGER NOT NULL DEFAULT 0, bytes INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY(domain_id,day));
CREATE TABLE IF NOT EXISTS ip_rules(id INTEGER PRIMARY KEY, cidr TEXT NOT NULL UNIQUE, note TEXT NOT NULL DEFAULT '', created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);
CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS tickets(
  id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, subject TEXT NOT NULL,
  priority TEXT NOT NULL DEFAULT 'normal' CHECK(priority IN('low','normal','high')), status TEXT NOT NULL DEFAULT 'open' CHECK(status IN('open','answered','closed')),
  owner_unread INTEGER NOT NULL DEFAULT 0, staff_unread INTEGER NOT NULL DEFAULT 1,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP, updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);
CREATE TABLE IF NOT EXISTS ticket_messages(
  id INTEGER PRIMARY KEY, ticket_id INTEGER NOT NULL REFERENCES tickets(id) ON DELETE CASCADE, author TEXT NOT NULL, staff INTEGER NOT NULL DEFAULT 0,
  body TEXT NOT NULL, created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);
CREATE TABLE IF NOT EXISTS brands(
  user_id INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE, name TEXT NOT NULL DEFAULT '', color TEXT NOT NULL DEFAULT '',
  domain TEXT NOT NULL DEFAULT '', logo TEXT NOT NULL DEFAULT '', support TEXT NOT NULL DEFAULT '', ssl_type TEXT NOT NULL DEFAULT '', ssl_expires TEXT NOT NULL DEFAULT '');
CREATE TABLE IF NOT EXISTS mail_folders(
  mailbox_id INTEGER NOT NULL REFERENCES mailboxes(id) ON DELETE CASCADE, name TEXT NOT NULL, PRIMARY KEY(mailbox_id,name));
CREATE TABLE IF NOT EXISTS cloud_backups(
  id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, file TEXT NOT NULL, remote_id TEXT NOT NULL DEFAULT '',
  size INTEGER NOT NULL DEFAULT 0, status TEXT NOT NULL DEFAULT 'uploading', note TEXT NOT NULL DEFAULT '', created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);
CREATE TABLE IF NOT EXISTS load_history(at INTEGER PRIMARY KEY, cpu REAL NOT NULL, mem REAL NOT NULL, disk REAL NOT NULL, rx REAL NOT NULL, tx REAL NOT NULL);
CREATE TABLE IF NOT EXISTS disk_history(user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, day TEXT NOT NULL, bytes INTEGER NOT NULL, PRIMARY KEY(user_id,day));
CREATE TABLE IF NOT EXISTS use_history(who INTEGER NOT NULL, at INTEGER NOT NULL, cpu REAL NOT NULL, top REAL NOT NULL, ram INTEGER NOT NULL, PRIMARY KEY(who,at)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS deploys(
  id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  app_id INTEGER UNIQUE REFERENCES apps(id) ON DELETE CASCADE, domain_id INTEGER UNIQUE REFERENCES domains(id) ON DELETE CASCADE,
  repo TEXT NOT NULL, branch TEXT NOT NULL, folder TEXT NOT NULL DEFAULT '', token TEXT NOT NULL DEFAULT '', secret TEXT NOT NULL, auto INTEGER NOT NULL DEFAULT 1,
  sha TEXT NOT NULL DEFAULT '', heard TEXT, created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);
CREATE TABLE IF NOT EXISTS deploy_runs(
  id INTEGER PRIMARY KEY, deploy_id INTEGER NOT NULL REFERENCES deploys(id) ON DELETE CASCADE, sha TEXT NOT NULL DEFAULT '', message TEXT NOT NULL DEFAULT '', author TEXT NOT NULL DEFAULT '',
  status TEXT NOT NULL DEFAULT 'running', note TEXT NOT NULL DEFAULT '', starter TEXT NOT NULL DEFAULT '', at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);
CREATE TABLE IF NOT EXISTS scans(
  user_id INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE, at INTEGER NOT NULL, files INTEGER NOT NULL DEFAULT 0, status TEXT NOT NULL DEFAULT '', changed TEXT NOT NULL DEFAULT '[]');
CREATE TABLE IF NOT EXISTS scan_hits(
  id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, path TEXT NOT NULL, hash TEXT NOT NULL, level TEXT NOT NULL, reason TEXT NOT NULL,
  size INTEGER NOT NULL DEFAULT 0, changed INTEGER NOT NULL DEFAULT 0, safe INTEGER NOT NULL DEFAULT 0, found_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP, UNIQUE(user_id,path));
CREATE TABLE IF NOT EXISTS quarantine(
  id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, path TEXT NOT NULL, size INTEGER NOT NULL DEFAULT 0,
  reason TEXT NOT NULL DEFAULT '', at INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS quota_alerts(
  user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, kind TEXT NOT NULL, level INTEGER NOT NULL, period TEXT NOT NULL, PRIMARY KEY(user_id,kind));
CREATE TABLE IF NOT EXISTS announcements(
  id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, kind TEXT NOT NULL, title TEXT NOT NULL, body TEXT NOT NULL DEFAULT '', audience TEXT NOT NULL DEFAULT 'all',
  starts INTEGER NOT NULL, ends INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);
CREATE TABLE IF NOT EXISTS announcement_seen(
  user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, announcement_id INTEGER NOT NULL REFERENCES announcements(id) ON DELETE CASCADE, PRIMARY KEY(user_id,announcement_id));
CREATE TABLE IF NOT EXISTS ai_links(
  id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, name TEXT NOT NULL, host TEXT NOT NULL DEFAULT '', client TEXT NOT NULL DEFAULT '', level TEXT NOT NULL DEFAULT 'read',
  token TEXT NOT NULL UNIQUE, expires INTEGER NOT NULL DEFAULT 0, refresh TEXT NOT NULL DEFAULT '', before TEXT NOT NULL DEFAULT '', turned INTEGER NOT NULL DEFAULT 0, until INTEGER NOT NULL DEFAULT 0,
  calls INTEGER NOT NULL DEFAULT 0, used_at TEXT, created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);
CREATE INDEX IF NOT EXISTS i_runs ON deploy_runs(deploy_id);
CREATE INDEX IF NOT EXISTS i_tickets ON tickets(user_id);
CREATE INDEX IF NOT EXISTS i_ticket_messages ON ticket_messages(ticket_id);
CREATE INDEX IF NOT EXISTS i_domains_user ON domains(user_id);
CREATE INDEX IF NOT EXISTS i_users_parent ON users(parent_id);
CREATE INDEX IF NOT EXISTS i_msg ON mail_messages(mailbox_id,folder);
CREATE TABLE IF NOT EXISTS mail_queue(
  id INTEGER PRIMARY KEY AUTOINCREMENT, sender TEXT NOT NULL, rcpt TEXT NOT NULL, file TEXT NOT NULL, size INTEGER NOT NULL DEFAULT 0,
  attempts INTEGER NOT NULL DEFAULT 0, next_at INTEGER NOT NULL, last_error TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS dkim_keys(
  domain_id INTEGER PRIMARY KEY REFERENCES domains(id) ON DELETE CASCADE, selector TEXT NOT NULL, private TEXT NOT NULL, public TEXT NOT NULL,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);
CREATE TABLE IF NOT EXISTS logins(
  id INTEGER PRIMARY KEY AUTOINCREMENT, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, ip TEXT NOT NULL, agent TEXT NOT NULL DEFAULT '',
  ok INTEGER NOT NULL, why TEXT NOT NULL DEFAULT '', at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS i_logins ON logins(user_id,at);
CREATE INDEX IF NOT EXISTS i_dns ON dns_records(domain_id);
CREATE TABLE IF NOT EXISTS notes(id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, kind TEXT NOT NULL DEFAULT 'info',
  title TEXT NOT NULL, body TEXT NOT NULL DEFAULT '', link TEXT NOT NULL DEFAULT '', sender TEXT NOT NULL DEFAULT '', seen INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS i_notes ON notes(user_id,id);
CREATE TABLE IF NOT EXISTS moves(id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, name TEXT NOT NULL, size INTEGER NOT NULL DEFAULT 0,
  status TEXT NOT NULL DEFAULT 'reading', note TEXT NOT NULL DEFAULT '', look TEXT NOT NULL DEFAULT '', result TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS incidents(id INTEGER PRIMARY KEY AUTOINCREMENT, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, domain_id INTEGER NOT NULL DEFAULT 0, ip TEXT NOT NULL DEFAULT '',
  kind TEXT NOT NULL, what TEXT NOT NULL, path TEXT NOT NULL DEFAULT '', done TEXT NOT NULL DEFAULT '', n INTEGER NOT NULL DEFAULT 1, first INTEGER NOT NULL, at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS i_incidents ON incidents(user_id,at);
CREATE TABLE IF NOT EXISTS push_subs(id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, endpoint TEXT NOT NULL UNIQUE,
  p256dh TEXT NOT NULL, auth TEXT NOT NULL, base TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS resets(token TEXT PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, expires INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS passkeys(id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, cred TEXT NOT NULL UNIQUE, key TEXT NOT NULL, rp TEXT NOT NULL,
  count INTEGER NOT NULL DEFAULT 0, name TEXT NOT NULL, created_at INTEGER NOT NULL, used_at INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS helpers(id INTEGER PRIMARY KEY AUTOINCREMENT, owner_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, user_id INTEGER REFERENCES users(id) ON DELETE CASCADE,
  email TEXT NOT NULL, rights TEXT NOT NULL DEFAULT '', token TEXT NOT NULL DEFAULT '', expires INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL, seen_at INTEGER NOT NULL DEFAULT 0);
CREATE INDEX IF NOT EXISTS i_helpers ON helpers(owner_id);
CREATE TABLE IF NOT EXISTS helper_sites(helper_id INTEGER NOT NULL REFERENCES helpers(id) ON DELETE CASCADE, domain_id INTEGER NOT NULL REFERENCES domains(id) ON DELETE CASCADE, PRIMARY KEY(helper_id,domain_id)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS helper_dbs(helper_id INTEGER NOT NULL REFERENCES helpers(id) ON DELETE CASCADE, database_id INTEGER NOT NULL REFERENCES databases(id) ON DELETE CASCADE, PRIMARY KEY(helper_id,database_id)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS slow_queries(id INTEGER PRIMARY KEY, database_id INTEGER NOT NULL REFERENCES databases(id) ON DELETE CASCADE, shape TEXT NOT NULL, sql TEXT NOT NULL, sample TEXT NOT NULL,
  n INTEGER NOT NULL DEFAULT 0, total_ms INTEGER NOT NULL DEFAULT 0, max_ms INTEGER NOT NULL DEFAULT 0, looked INTEGER NOT NULL DEFAULT 0, sent INTEGER NOT NULL DEFAULT 0, first INTEGER NOT NULL, at INTEGER NOT NULL, UNIQUE(database_id,shape));
CREATE TABLE IF NOT EXISTS reports(user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, month TEXT NOT NULL, data TEXT NOT NULL, made INTEGER NOT NULL, PRIMARY KEY(user_id,month)) WITHOUT ROWID;
"#;

/// Columns that came after the first release: table, column, definition, and what to run once.
const ADDED: &[(&str, &str, &str, &str)] = &[
    ("plans", "cpu_pct", "INTEGER NOT NULL DEFAULT -1", ""),
    ("plans", "ram_mb", "INTEGER NOT NULL DEFAULT -1", ""),
    ("users", "api_access", "INTEGER NOT NULL DEFAULT 0", "UPDATE users SET api_access=1 WHERE role='admin' OR id IN (SELECT user_id FROM api_tokens)"),
    ("users", "apps_access", "INTEGER NOT NULL DEFAULT 0", ""),
    ("plans", "max_apps", "INTEGER NOT NULL DEFAULT 20", ""),
    ("plans", "level", "TEXT NOT NULL DEFAULT ''", ""),
    ("apps", "kind", "TEXT NOT NULL DEFAULT ''", ""),
    ("apps", "runtime", "TEXT NOT NULL DEFAULT ''", ""),
    ("apps", "setup", "TEXT NOT NULL DEFAULT ''", ""),
    ("apps", "pending", "INTEGER NOT NULL DEFAULT 0", ""),
    ("apps", "cpu_pct", "INTEGER NOT NULL DEFAULT -1", ""),
    ("apps", "ram_mb", "INTEGER NOT NULL DEFAULT -1", ""),
    ("users", "prefs", "TEXT NOT NULL DEFAULT '{}'", ""),
    ("api_tokens", "readonly", "INTEGER NOT NULL DEFAULT 0", ""),
    ("api_tokens", "expires_at", "INTEGER", ""),
    ("backups", "kind", "TEXT NOT NULL DEFAULT 'all'", ""),
    ("backup_schedules", "kind", "TEXT NOT NULL DEFAULT 'all'", ""),
    ("mail_messages", "flags", "TEXT NOT NULL DEFAULT ''", ""),
    ("domains", "closed", "INTEGER NOT NULL DEFAULT 0", ""),
    ("domains", "closed_title", "TEXT NOT NULL DEFAULT ''", ""),
    ("domains", "closed_text", "TEXT NOT NULL DEFAULT ''", ""),
    ("domains", "closed_key", "TEXT NOT NULL DEFAULT ''", ""),
    ("brands", "look_user", "TEXT NOT NULL DEFAULT '{}'", ""),
    ("domains", "error_pages", "TEXT NOT NULL DEFAULT '{}'", ""),
    ("domains", "hotlink", "TEXT NOT NULL DEFAULT '{}'", ""),
    ("ip_rules", "kind", "TEXT NOT NULL DEFAULT 'block'", ""),
    ("brands", "look_reseller", "TEXT NOT NULL DEFAULT '{}'", ""),
    ("domains", "shield", "TEXT NOT NULL DEFAULT '{}'", ""),
    ("quarantine", "cleaned", "INTEGER NOT NULL DEFAULT 0", ""),
    // A program without visitors, such as a bot, has web=0. One from before this version may go on
    // using all files of its account, a new one stays in its own folder.
    ("apps", "web", "INTEGER NOT NULL DEFAULT 1", ""),
    ("apps", "open", "INTEGER NOT NULL DEFAULT 1", ""),
    // A session in which somebody helps with one website of another account.
    ("sessions", "help_id", "INTEGER", ""),
    ("sessions", "help_site", "INTEGER", ""),
    // 1: made from an invitation, without hosting of its own.
    ("users", "helper", "INTEGER NOT NULL DEFAULT 0", ""),
    ("users", "reports", "INTEGER NOT NULL DEFAULT 1", ""),
    ("users", "safety", "TEXT NOT NULL DEFAULT '{}'", ""),
    ("users", "codes", "TEXT NOT NULL DEFAULT '[]'", ""),
    ("users", "pass_at", "INTEGER NOT NULL DEFAULT 0", ""),
    ("sessions", "sure_at", "INTEGER NOT NULL DEFAULT 0", ""),
    ("traffic", "visitors", "INTEGER NOT NULL DEFAULT 0", ""),
];

impl Db {
    pub fn open(path: &Path) -> Res<Self> {
        let c = Connection::open(path)?;
        c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON; PRAGMA synchronous=NORMAL; PRAGMA busy_timeout=5000;")?;
        c.execute_batch(SCHEMA)?;
        for (table, col, def, once) in ADDED {
            let have: i64 = c.query_row("SELECT COUNT(*) FROM pragma_table_info(?) WHERE name=?", [table, col], |r| r.get(0))?;
            if have == 0 {
                c.execute_batch(&format!("BEGIN; ALTER TABLE {table} ADD COLUMN {col} {def}; {once}; COMMIT;"))?;
            }
        }
        Ok(Db(Mutex::new(c)))
    }
    fn lock(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn rows(&self, sql: &str, p: impl Params) -> Res<Vec<Value>> {
        let c = self.lock();
        let mut st = c.prepare_cached(sql)?;
        let names: Vec<String> = st.column_names().map(|s| s.to_string()).collect();
        let mut rows = st.query(p)?;
        let mut out = vec![];
        while let Some(r) = rows.next()? {
            let mut m = Map::new();
            for (i, n) in names.iter().enumerate() {
                m.insert(n.clone(), match r.get_ref(i)? {
                    ValueRef::Null => Value::Null,
                    ValueRef::Integer(i) => i.into(),
                    ValueRef::Real(f) => f.into(),
                    ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned().into(),
                    ValueRef::Blob(_) => Value::Null,
                });
            }
            out.push(Value::Object(m));
        }
        Ok(out)
    }
    pub fn row(&self, sql: &str, p: impl Params) -> Res<Option<Value>> {
        Ok(self.rows(sql, p)?.into_iter().next())
    }
    pub fn exec(&self, sql: &str, p: impl Params) -> Res<usize> {
        self.lock().prepare_cached(sql)?.execute(p)
    }
    pub fn insert(&self, sql: &str, p: impl Params) -> Res<i64> {
        let c = self.lock();
        c.prepare_cached(sql)?.execute(p)?;
        Ok(c.last_insert_rowid())
    }
    pub fn int(&self, sql: &str, p: impl Params) -> Res<i64> {
        self.lock().prepare_cached(sql)?.query_row(p, |r| r.get::<_, Option<i64>>(0)).map(|v| v.unwrap_or(0))
    }
    pub fn setting(&self, k: &str) -> String {
        self.lock().query_row("SELECT value FROM settings WHERE key=?", [k], |r| r.get(0)).unwrap_or_default()
    }
    pub fn set_setting(&self, k: &str, v: &str) -> Res<()> {
        self.exec("INSERT INTO settings VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [k, v]).map(|_| ())
    }
}

/// Short accessors for loosely typed JSON rows and request bodies.
pub trait J {
    fn s(&self, k: &str) -> String;
    fn i(&self, k: &str) -> i64;
    fn b(&self, k: &str) -> bool;
    fn has(&self, k: &str) -> bool;
}
impl J for Value {
    fn s(&self, k: &str) -> String {
        match &self[k] { Value::String(s) => s.trim().to_string(), Value::Number(n) => n.to_string(), _ => String::new() }
    }
    fn i(&self, k: &str) -> i64 {
        match &self[k] { Value::Number(n) => n.as_i64().unwrap_or(0), Value::String(s) => s.trim().parse().unwrap_or(0), Value::Bool(b) => *b as i64, _ => 0 }
    }
    fn b(&self, k: &str) -> bool {
        match &self[k] { Value::Bool(b) => *b, Value::Number(n) => n.as_i64() != Some(0), Value::String(s) => s == "1" || s == "true" || s == "on", _ => false }
    }
    fn has(&self, k: &str) -> bool { !self[k].is_null() }
}
