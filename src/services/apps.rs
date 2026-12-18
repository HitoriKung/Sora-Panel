//! Supervisor for Node.js, Python, .NET and other long running programs.
use crate::{db::J, error::{bad, E}, os, paths, state::S};
use serde_json::Value;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct Apps(Mutex<HashMap<i64, Running>>, Mutex<HashMap<i64, Sample>>);
/// When the processor time was read, how much it was, and the share in percent worked out from it.
type Sample = (Instant, u64, f64);
struct Running {
    owner: i64,
    task: tokio::task::JoinHandle<()>,
    state: Arc<Mutex<(String, u32)>>,
    input: Input,
}
/// Where typed lines go: the standard input of the running program.
type Input = Arc<tokio::sync::Mutex<Option<tokio::process::ChildStdin>>>;

/// "npm start" keeps npm running beside the application, about 60 MB of memory for nothing.
/// When the script in package.json is one plain command, that command runs by itself.
fn without_npm(dir: &Path, args: Vec<String>) -> Vec<String> {
    let a: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let name = match a[..] { ["npm", "start"] => "start", ["npm", "run" | "run-script", n] => n, _ => return args };
    let Some(p) = std::fs::read_to_string(dir.join("package.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) else { return args };
    let sc = &p["scripts"];
    if !sc[format!("pre{name}")].is_null() || !sc[format!("post{name}")].is_null() { return args }
    let Some(line) = sc[name].as_str() else { return args };
    let plain = !line.contains(['&', '|', ';', '>', '<', '`', '$', '\n', '"', '\'', '\\', '*', '=', '(', '~']) && !line.trim_start().starts_with("npm");
    let v = split(line);
    if plain && !v.is_empty() { v } else { args }
}
/// Split a command line, honouring double quotes.
pub fn split(cmd: &str) -> Vec<String> {
    let (mut v, mut cur, mut quoted, mut any) = (vec![], String::new(), false, false);
    for c in cmd.chars() {
        if c == '"' {
            quoted = !quoted;
            any = true;
        } else if c.is_whitespace() && !quoted {
            if any {
                v.push(std::mem::take(&mut cur));
                any = false;
            }
        } else {
            cur.push(c);
            any = true;
        }
    }
    if any {
        v.push(cur)
    }
    v
}

pub fn log_file(app: &S, id: i64) -> PathBuf {
    app.cfg.logs().join("apps").join(format!("{id}.log"))
}

/// The folder an application may not leave, empty when it may use all files of its account.
pub fn room(a: &Value) -> String {
    let cwd = a.s("cwd");
    if a.b("open") || cwd.is_empty() { return String::new() }
    let parts: Vec<&str> = cwd.split('/').collect();
    if parts[0] == "apps" && parts.len() > 2 { parts[..2].join("/") } else { cwd }
}
/// Where a program in its own folder keeps what normally belongs into the home of a user.
pub const ASIDE: &str = ".sora";

#[allow(clippy::too_many_arguments)]
pub fn build(app: &S, uid: i64, username: &str, cwd: &str, cmd: &str, env: &str, runtime: &str, room: &str) -> anyhow::Result<tokio::process::Command> {
    let _as = os::act(uid);
    let home = app.cfg.home(username);
    let dir = paths::existing(&home, cwd).map_err(|e| anyhow::anyhow!(e.message()))?;
    let args = without_npm(&dir, split(cmd));
    let Some(prog) = args.first() else { anyhow::bail!("the command is empty") };
    let (local, bin) = (dir.join(prog), dir.join("node_modules").join(".bin"));
    let tool = bin.join(prog);
    let mut c = super::command(if local.is_file() { &local } else if tool.is_file() { &tool } else { Path::new(prog) });
    let path = if cfg!(windows) { std::env::var("PATH").unwrap_or_default() } else { super::runtimes::path(app, runtime) };
    c.env("PATH", if bin.is_dir() && cfg!(unix) { format!("{}:{path}", bin.display()) } else { path });
    for (k, v) in [("npm_config_update_notifier", "false"), ("npm_config_fund", "false"), ("npm_config_audit", "false"), ("NEXT_TELEMETRY_DISABLED", "1"), ("PIP_DISABLE_PIP_VERSION_CHECK", "1"), ("PYTHONUNBUFFERED", "1")] { c.env(k, v); }
    let own = if room.is_empty() { home.clone() } else { paths::existing(&home, room).map_err(|e| anyhow::anyhow!(e.message()))? };
    anyhow::ensure!(dir.starts_with(&own.canonicalize()?), "the folder is outside of this application");
    let (live, tmp) = if room.is_empty() { (home.clone(), home.join("tmp")) } else { (own.join(ASIDE).join("home"), own.join(ASIDE).join("tmp")) };
    std::fs::create_dir_all(&live)?;
    std::fs::create_dir_all(&tmp)?;
    c.env("TEMP", &tmp).env("TMP", &tmp);
    if cfg!(windows) { c.env("USERPROFILE", &home); } else { c.env("TMPDIR", &tmp).env("HOME", &live).env("USER", username).env("LOGNAME", username); }
    os::run_as(&mut c, uid);
    crate::jail::shut(app, &mut c, crate::jail::Room { own: vec![own], look: vec![app.cfg.runtime()] })?;
    for (k, v) in env.lines().filter_map(|l| l.split_once('=')) {
        if !k.trim().is_empty() {
            c.env(k.trim(), v.trim());
        }
    }
    c.args(&args[1..]).current_dir(dir).stdin(Stdio::null());
    Ok(c)
}

pub fn start(app: &S, id: i64) {
    stop(app, id);
    let state = Arc::new(Mutex::new(("starting".to_string(), 0u32)));
    let input = Input::default();
    let owner = app.db.int("SELECT COALESCE((SELECT user_id FROM apps WHERE id=?),0)", [id]).unwrap_or(0);
    let task = tokio::spawn(supervise(app.clone(), id, state.clone(), input.clone()));
    app.apps.0.lock().unwrap().insert(id, Running { owner, task, state, input });
}

type Shown = Mutex<(String, u32)>;
async fn supervise(app: S, id: i64, st: Arc<Shown>, input: Input) {
    let mut wait = 1;
    let show = |text: String| *st.lock().unwrap() = (text, 0);
    loop {
        let q = "SELECT a.*,u.username FROM apps a JOIN users u ON u.id=a.user_id WHERE a.id=?";
        let Ok(Some(r)) = app.db.row(q, [id]) else { return };
        if !app.account_active(r.i("user_id")) || !crate::auth::apps_allowed(&app, r.i("user_id")) { return show("blocked by plan or suspension".into()) }
        let log = log_file(&app, id);
        if r.b("pending") {
            if let Err(e) = setup(&app, &r, &log, &st).await {
                let msg = format!("installation failed: {e:#}");
                super::web::append(&log, format!("--- {msg} ---").as_bytes());
                return show(msg);
            }
            let _ = app.db.exec("UPDATE apps SET pending=0 WHERE id=?", [id]);
            continue;
        }
        if r.s("command").is_empty() { return show("no start command".into()) }
        let began = Instant::now();
        let full = || super::limits::usage(&app, r.i("user_id"), id).map(|u| u.full).unwrap_or(0);
        let before = full();
        let mut msg = match run(&app, &r, &log, &st, &input).await {
            Ok(s) => format!("stopped ({s})"),
            Err(e) => format!("failed: {e:#}"),
        };
        if full() > before { msg = "stopped (its memory was full)".into() }
        super::web::append(&log, format!("--- {msg} ---").as_bytes());
        show(format!("{msg}, retrying"));
        if began.elapsed().as_secs() > 60 { wait = 1 }
        tokio::time::sleep(Duration::from_secs(wait)).await;
        // Services such as Discord lock out a bot that signs in too often.
        wait = (wait * 2).min(if r.b("web") { 60 } else { 300 });
    }
}

/// A command of the application: its folder, its language, its port and its limits.
fn program(app: &S, r: &Value, cmd: &str, log: &Path) -> anyhow::Result<tokio::process::Command> {
    let port = r.s("port");
    let f = std::fs::OpenOptions::new().create(true).append(true).open(log)?;
    let mut c = build(app, r.i("user_id"), &r.s("username"), &r.s("cwd"), &cmd.replace("$PORT", &port), &r.s("env"), &r.s("runtime"), &room(r))?;
    c.env("PORT", port).env("HOST", "127.0.0.1");
    c.stdout(f.try_clone()?).stderr(f);
    super::limits::prepare_app(app, r, &mut c)?;
    Ok(c)
}
/// Bring the language and the libraries of an application onto the server.
async fn setup(app: &S, r: &Value, log: &Path, st: &Shown) -> anyhow::Result<()> {
    let lang = r.s("runtime");
    *st.lock().unwrap() = ("installing".into(), 0);
    if !lang.is_empty() {
        while app.job_running(&lang) { tokio::time::sleep(Duration::from_millis(500)).await; }
        anyhow::ensure!(super::runtimes::version(app, &lang).is_some(), "{lang} is not installed on this server");
    }
    for line in r.s("setup").lines().map(str::trim).filter(|l| !l.is_empty()) {
        super::web::append(log, format!("--- {line} ---").as_bytes());
        let mut c = program(app, r, line, log)?;
        let mut child = c.spawn().map_err(|e| anyhow::anyhow!("{line}: {e}"))?;
        let _all = os::Group::of(&child);
        super::limits::hold(app, r.i("user_id"), &child)?;
        *st.lock().unwrap() = ("installing".into(), child.id().unwrap_or(0));
        let Ok(s) = tokio::time::timeout(Duration::from_secs(1800), child.wait()).await else { anyhow::bail!("{line} took more than 30 minutes") };
        let s = s?;
        super::limits::end_app(app, r.i("user_id"), r.i("id"));
        anyhow::ensure!(s.success(), "{line} ({s})");
    }
    // Downloads that only speed up the next installation would count towards the disk space.
    let (room, home) = (room(r), app.cfg.home(&r.s("username")));
    if !room.is_empty() {
        let _ = os::work(r.i("user_id"), move || if let Ok(p) = paths::existing(&home.join(&room), &format!("{ASIDE}/home")) { for d in [".npm", ".cache", ".bun/install/cache"] { let _ = std::fs::remove_dir_all(p.join(d)); } }).await;
    }
    Ok(())
}
async fn run(app: &S, r: &Value, log: &Path, st: &Shown, input: &Input) -> anyhow::Result<std::process::ExitStatus> {
    super::web::append(log, format!("--- start {} ---", chrono::Local::now().format("%F %T")).as_bytes());
    let mut c = program(app, r, &r.s("command"), log)?;
    if !r.s("env").lines().any(|l| l.trim_start().starts_with("NODE_ENV=")) { c.env("NODE_ENV", "production"); }
    c.stdin(Stdio::piped());
    let mut child = c.spawn()?;
    let _all = os::Group::of(&child);
    super::limits::hold(app, r.i("user_id"), &child)?;
    // Taken out of the child, because waiting for it would close this end.
    *input.lock().await = child.stdin.take();
    *st.lock().unwrap() = ("running".into(), child.id().unwrap_or(0));
    let s = child.wait().await;
    *input.lock().await = None;
    // Nothing stays behind, also not what moved itself to the background.
    super::limits::end_app(app, r.i("user_id"), r.i("id"));
    Ok(s?)
}

/// Hand one line to a running program, as if it was typed. It is never run as a command, so this
/// allows nothing that the program itself does not offer.
pub async fn type_in(app: &S, id: i64, line: &str) -> Result<(), E> {
    use tokio::io::AsyncWriteExt;
    let input = app.apps.0.lock().unwrap().get(&id).map(|r| r.input.clone()).ok_or_else(|| bad("The application is not running"))?;
    let mut pipe = input.try_lock().map_err(|_| bad("The application does not read its input"))?;
    let Some(p) = pipe.as_mut() else { return Err(bad("The application is not running")) };
    super::web::append(&log_file(app, id), format!("> {line}").as_bytes());
    let text = format!("{line}\n");
    // A program that never reads would otherwise block everything behind it.
    let sent = tokio::time::timeout(Duration::from_secs(2), async { p.write_all(text.as_bytes()).await?; p.flush().await }).await;
    match sent { Ok(Ok(_)) => Ok(()), Ok(Err(_)) => Err(bad("The application has closed its input")), Err(_) => Err(bad("The application does not read its input")) }
}

/// What an application wrote after a place in its log. The second figure is where to go on.
pub fn console(app: &S, id: i64, from: Option<u64>) -> (String, u64) {
    use std::io::{Read, Seek, SeekFrom};
    const MOST: u64 = 96 << 10;
    let Ok(mut f) = std::fs::File::open(log_file(app, id)) else { return (String::new(), 0) };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    // A shorter log is a new one. Far behind means: only the end matters.
    let start = from.filter(|p| *p <= len && len - p <= MOST).unwrap_or(len.saturating_sub(MOST));
    let mut b = vec![];
    if f.seek(SeekFrom::Start(start)).is_err() || f.take(MOST).read_to_end(&mut b).is_err() { return (String::new(), len) }
    // A letter of which only the first bytes have arrived waits for the next time.
    if let Err(e) = std::str::from_utf8(&b) { if e.error_len().is_none() { b.truncate(e.valid_up_to()) } }
    let skip = if start > 0 && from != Some(start) { b.iter().position(|c| *c == b'\n').map(|i| i + 1).unwrap_or(0) } else { 0 };
    (String::from_utf8_lossy(&b[skip..]).into_owned(), start + b.len() as u64)
}
/// Programs write into their logs themselves, so the size is checked from outside.
pub fn trim_logs(app: &S) {
    for e in std::fs::read_dir(app.cfg.logs().join("apps")).into_iter().flatten().flatten() {
        let p = e.path();
        if e.metadata().is_ok_and(|m| m.len() > 20 << 20) && !p.to_string_lossy().ends_with(".old.log") {
            if std::fs::copy(&p, p.with_extension("old.log")).is_ok() { let _ = std::fs::OpenOptions::new().write(true).open(&p).and_then(|f| f.set_len(0)); }
        }
    }
}

/// Aborting the task drops the child, which kills it.
pub fn stop(app: &S, id: i64) {
    if let Some(r) = app.apps.0.lock().unwrap().remove(&id) {
        r.task.abort();
        super::limits::end_app(app, r.owner, id);
    }
}
pub fn status(app: &S, id: i64) -> (String, u32) {
    let m = app.apps.0.lock().unwrap();
    m.get(&id).map(|r| r.state.lock().unwrap().clone()).unwrap_or(("stopped".into(), 0))
}
fn busy(app: &S, id: i64) -> bool { app.apps.0.lock().unwrap().get(&id).is_some_and(|r| !r.task.is_finished()) }
/// Memory in bytes and the share of the server's processors in percent.
pub fn usage(app: &S, uid: i64, id: i64) -> Option<(u64, f64)> {
    share(app, id, super::limits::usage(app, uid, id)?)
}
/// The same for a whole account.
pub fn account(app: &S, uid: i64) -> Option<(u64, f64)> {
    share(app, -uid, super::limits::account(app, uid)?)
}
fn share(app: &S, id: i64, u: super::limits::Usage) -> Option<(u64, f64)> {
    let mut m = app.apps.1.lock().unwrap();
    let now = Instant::now();
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f64;
    let share = match m.get(&id) {
        Some((t, _, share)) if now.duration_since(*t).as_millis() < 900 => return Some((u.ram, *share)),
        Some((t, cpu, _)) if u.cpu >= *cpu => (u.cpu - cpu) as f64 / now.duration_since(*t).as_micros() as f64 / cores * 100.0,
        _ => 0.0,
    };
    m.insert(id, (now, u.cpu, share));
    Some((u.ram, share))
}
pub fn start_all(app: &S) {
    for a in app.db.rows("SELECT id FROM apps WHERE enabled=1", []).unwrap_or_default() {
        start(app, a.i("id"))
    }
}
/// Apply a change of account status or plan, for the account and its customers.
pub fn refresh_user(app: &S, uid: i64) {
    let q = "SELECT id,user_id,enabled FROM apps WHERE user_id=?1 OR user_id IN (SELECT id FROM users WHERE parent_id=?1)";
    for a in app.db.rows(q, [uid]).unwrap_or_default() {
        let id = a.i("id");
        let may = a.b("enabled") && app.account_active(a.i("user_id")) && crate::auth::apps_allowed(app, a.i("user_id"));
        let on = busy(app, id);
        if may && !on {
            start(app, id)
        } else if !may {
            stop(app, id)
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn npm_scripts_run_by_themselves() {
        let d = std::env::temp_dir().join(format!("sora-npm-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        std::fs::write(d.join("package.json"), r#"{"scripts":{"start":"next start -p 3000","dev":"A=1 node x.js","build":"tsc && node y","prebuild2":"x","build2":"node z"}}"#).unwrap();
        assert_eq!(super::without_npm(&d, s(&["npm", "start"])), s(&["next", "start", "-p", "3000"]));
        assert_eq!(super::without_npm(&d, s(&["npm", "run", "start"])), s(&["next", "start", "-p", "3000"]));
        for keep in [&["npm", "run", "dev"][..], &["npm", "run", "build"], &["npm", "run", "build2"], &["npm", "run", "missing"], &["npm", "install"], &["node", "app.js"]] {
            assert_eq!(super::without_npm(&d, s(keep)), s(keep));
        }
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn splits() {
        assert_eq!(super::split(r#"node "my app.js"  --x=1 """#), ["node", "my app.js", "--x=1", ""]);
    }
}
