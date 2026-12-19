//! Programming languages for the applications of customers, and the starting points the panel offers.
//!
//! Node.js and Bun come from their makers and are checked against the published SHA-256. Python and
//! Go are those of the system, because Debian and Ubuntu maintain them.
use super::components::{download, unzip};
use crate::{db::J, os, state::S};
use anyhow::{bail, Context};
use serde_json::{json, Value};
use std::{path::{Path, PathBuf}, sync::Mutex, time::{Duration, Instant}};

pub struct Template {
    pub id: &'static str,
    /// Language: node, python, bun or go.
    pub lang: &'static str,
    pub files: &'static [(&'static str, &'static str)],
    /// One command per line, run before the first start.
    pub setup: &'static str,
    pub command: &'static str,
    /// Has visitors. A bot has none, and needs no address.
    pub web: bool,
}
macro_rules! file { ($to:literal, $from:literal) => { ($to, include_str!(concat!("../templates/", $from))) }; }
const VENV: &str = "python3 -m venv .venv\n.venv/bin/pip install -r requirements.txt";
pub const TEMPLATES: &[Template] = &[
    Template { id: "node", lang: "node", files: &[file!("server.js", "node/server.js"), file!("package.json", "node/package.json")], setup: "npm install", command: "node server.js", web: true },
    Template { id: "express", lang: "node", files: &[file!("server.js", "express/server.js"), file!("package.json", "express/package.json"), file!("public/index.html", "express/index.html")], setup: "npm install", command: "node server.js", web: true },
    Template { id: "next", lang: "node", files: &[file!("package.json", "next/package.json"), file!("app/layout.js", "next/app/layout.js"), file!("app/page.js", "next/app/page.js")], setup: "npm install\nnpm run build", command: "npm start", web: true },
    Template { id: "nuxt", lang: "node", files: &[file!("package.json", "nuxt/package.json"), file!("nuxt.config.ts", "nuxt/nuxt.config.ts"), file!("app/app.vue", "nuxt/app/app.vue")], setup: "npm install\nnpm run build", command: "node .output/server/index.mjs", web: true },
    Template { id: "flask", lang: "python", files: &[file!("app.py", "flask/app.py"), file!("gunicorn.conf.py", "flask/gunicorn.conf.py"), file!("requirements.txt", "flask/requirements.txt")], setup: VENV, command: ".venv/bin/gunicorn app:app", web: true },
    Template { id: "fastapi", lang: "python", files: &[file!("main.py", "fastapi/main.py"), file!("requirements.txt", "fastapi/requirements.txt")], setup: VENV, command: ".venv/bin/python main.py", web: true },
    Template { id: "bun", lang: "bun", files: &[file!("server.ts", "bun/server.ts"), file!("package.json", "bun/package.json")], setup: "bun install", command: "bun server.ts", web: true },
    Template { id: "go", lang: "go", files: &[file!("main.go", "go/main.go"), file!("go.mod", "go/go.mod.txt")], setup: "go build -o app .", command: "./app", web: true },
    Template { id: "discord-js", lang: "node", files: &[file!("index.js", "discord-js/index.js"), file!("package.json", "discord-js/package.json"), file!("bot.json", "bot.json")], setup: "npm install", command: "node index.js", web: false },
    Template { id: "discord-py", lang: "python", files: &[file!("bot.py", "discord-py/bot.py"), file!("requirements.txt", "discord-py/requirements.txt"), file!("bot.json", "bot.json")], setup: VENV, command: ".venv/bin/python bot.py", web: false },
    Template { id: "worker-js", lang: "node", files: &[file!("index.js", "worker-js/index.js"), file!("package.json", "worker-js/package.json")], setup: "npm install", command: "node index.js", web: false },
    Template { id: "worker-py", lang: "python", files: &[file!("main.py", "worker-py/main.py"), file!("requirements.txt", "worker-py/requirements.txt")], setup: VENV, command: ".venv/bin/python main.py", web: false },
];
pub fn template(id: &str) -> Option<&'static Template> { TEMPLATES.iter().find(|t| t.id == id) }

/// What an uploaded project needs: language, setup and start command. Empty means: ask the customer.
pub fn detect(dir: &Path) -> (&'static str, String, String) {
    let has = |f: &str| dir.join(f).is_file();
    let venv = |cmd: &str| ("python", if has("requirements.txt") { VENV.to_string() } else { "python3 -m venv .venv".into() }, format!(".venv/bin/{cmd}"));
    if has("package.json") {
        let p: Value = std::fs::read(dir.join("package.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
        let bun = has("bun.lock") || has("bun.lockb");
        let (lang, npm) = if bun { ("bun", "bun") } else { ("node", "npm") };
        let mut setup = format!("{npm} install");
        if p["scripts"]["build"].is_string() { setup += &format!("\n{npm} run build"); }
        let main = p.s("main");
        let file = [main.as_str(), "server.js", "index.js", "app.js", "bot.js", "src/index.js"].into_iter().find(|f| !f.is_empty() && !f.contains(['"', ' ']) && has(f));
        let start = if p["scripts"]["start"].is_string() { format!("{npm} run start") } else if ["dependencies", "devDependencies"].iter().any(|d| p[*d]["nuxt"].is_string()) { format!("{lang} .output/server/index.mjs") } else { file.map(|f| format!("{lang} {f}")).unwrap_or_default() };
        return (lang, setup, start);
    }
    if has("go.mod") { return ("go", "go build -o app .".into(), "./app".into()) }
    if let Some(f) = ["main.py", "app.py", "server.py", "bot.py", "index.py"].into_iter().find(|f| has(f)) { return venv(&format!("python {f}")) }
    if has("requirements.txt") { return ("python", VENV.into(), String::new()) }
    if let Some(f) = ["server.js", "index.js", "app.js", "bot.js"].into_iter().find(|f| has(f)) { return ("node", String::new(), format!("node {f}")) }
    ("", String::new(), String::new())
}

fn major(v: &str) -> u32 { v.trim_start_matches('v').split('.').next().and_then(|n| n.parse().ok()).unwrap_or(0) }
fn node_major(name: &str) -> Option<u32> { name.strip_prefix("node-").filter(|v| (1..=3).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_digit())).map(major) }
pub fn known(name: &str) -> bool { matches!(name, "python" | "bun" | "go") || node_major(name).is_some() }
fn root(app: &S, name: &str) -> PathBuf {
    match node_major(name) { Some(m) => app.cfg.runtime().join("node").join(m.to_string()), None => app.cfg.runtime().join(name) }
}
fn python() -> Option<String> {
    os::has("python3")?;
    // Without this part Python cannot make the separate environment every application gets.
    std::fs::read_dir("/usr/lib").ok()?.flatten().filter_map(|e| e.file_name().to_str()?.strip_prefix("python").map(str::to_string)).find(|v| v.starts_with("3.") && Path::new(&format!("/usr/lib/python{v}/ensurepip/__init__.py")).is_file())
}
fn go() -> Option<String> {
    os::has("go")?;
    let t = std::fs::read_to_string("/usr/lib/go/VERSION").ok()?;
    Some(t.lines().next()?.trim_start_matches("go").to_string())
}
/// Languages that belong to the system and stay when nobody uses them.
pub fn system(name: &str) -> bool { matches!(name, "python" | "go") }
/// The installed version, None when it is not there.
pub fn version(app: &S, name: &str) -> Option<String> {
    match name { "python" => return python(), "go" => return go(), _ => {} }
    std::fs::read_to_string(root(app, name).join(".version")).ok()
}
/// Installed languages, newest Node.js first.
pub fn installed(app: &S) -> Vec<(String, String)> {
    let mut node: Vec<u32> = std::fs::read_dir(app.cfg.runtime().join("node")).into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str()?.parse().ok()).collect();
    node.sort_by(|a, b| b.cmp(a));
    node.into_iter().map(|m| format!("node-{m}")).chain(["python", "bun", "go"].map(String::from)).filter_map(|n| version(app, &n).map(|v| (n, v))).collect()
}
/// The folders where an application finds its programs: its own language first, then the others.
pub fn path(app: &S, own: &str) -> String {
    let mut v: Vec<String> = vec![];
    let mut add = |n: &str| if !system(n) { let d = root(app, n).join("bin").to_string_lossy().to_string(); if !v.contains(&d) { v.push(d) } };
    if known(own) { add(own) }
    for (n, _) in installed(app) { add(&n) }
    v.extend(["/usr/local/bin", "/usr/bin", "/bin"].map(String::from));
    v.join(":")
}
/// The component for a language: the newest installed one, else the one to install.
pub async fn choose(app: &S, lang: &str) -> Option<String> {
    if lang != "node" { return known(lang).then(|| lang.to_string()) }
    if let Some((n, _)) = installed(app).into_iter().find(|(n, _)| n.starts_with("node-")) { return Some(n) }
    let l = node_releases(app).await.ok()?;
    // The newest long-term version may be a few weeks old. The one before is a safe first choice.
    l.get(1).or(l.first()).map(|r| format!("node-{}", major(&r.s("version"))))
}

/// The three newest long-term versions of Node.js, asked for at most once an hour.
async fn node_releases(app: &S) -> anyhow::Result<Vec<Value>> {
    static SEEN: Mutex<Option<(Instant, Vec<Value>)>> = Mutex::new(None);
    if let Some((_, v)) = SEEN.lock().unwrap().as_ref().filter(|(t, _)| t.elapsed() < Duration::from_secs(3600)) { return Ok(v.clone()) }
    let all: Vec<Value> = app.http.get("https://nodejs.org/dist/index.json").timeout(Duration::from_secs(20)).send().await?.error_for_status()?.json().await?;
    let mut v: Vec<Value> = vec![];
    for r in all.into_iter().filter(|r| r["lts"].is_string()) {
        match v.iter_mut().find(|o| major(&o.s("version")) == major(&r.s("version"))) {
            None => v.push(r),
            Some(o) => if number(&r) > number(o) { *o = r },
        }
    }
    v.sort_by_key(|r| std::cmp::Reverse(major(&r.s("version"))));
    v.truncate(3);
    anyhow::ensure!(!v.is_empty(), "unexpected release list");
    *SEEN.lock().unwrap() = Some((Instant::now(), v.clone()));
    Ok(v)
}
fn number(r: &Value) -> Vec<u32> { r.s("version").trim_start_matches('v').split('.').map(|n| n.parse().unwrap_or(0)).collect() }

/// Everything that can be chosen, for the pages of the panel.
pub async fn list(app: &S) -> Vec<Value> {
    let have = installed(app);
    let mut v = vec![];
    let mut nodes: Vec<(u32, String)> = node_releases(app).await.unwrap_or_default().iter().map(|r| (major(&r.s("version")), r.s("version").trim_start_matches('v').to_string())).collect();
    for (n, ver) in &have { if let Some(m) = node_major(n) { if !nodes.iter().any(|x| x.0 == m) { nodes.push((m, ver.clone())) } } }
    nodes.sort_by(|a, b| b.0.cmp(&a.0));
    for (m, newest) in nodes {
        let name = format!("node-{m}");
        v.push(json!({"name": name, "lang": "node", "title": format!("Node.js {m}"), "newest": newest}));
    }
    for (n, t) in [("python", "Python"), ("bun", "Bun"), ("go", "Go")] { v.push(json!({"name": n, "lang": n, "title": t, "newest": ""})) }
    for r in &mut v {
        r["version"] = json!(have.iter().find(|h| h.0 == r.s("name")).map(|h| h.1.clone()).unwrap_or_default());
        r["job"] = app.job_json(&r.s("name"));
    }
    v
}

pub async fn install(app: &S, name: &str) -> anyhow::Result<()> {
    static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    if system(name) {
        #[cfg(unix)]
        super::packages::language(app, name).await?;
        anyhow::ensure!(version(app, name).is_some(), "{name} was installed but cannot be found");
        return Ok(());
    }
    let _turn = TURN.lock().await;
    let sum = |text: &str, file: &str| text.lines().find_map(|l| l.split_once(char::is_whitespace).filter(|(_, n)| n.trim().trim_start_matches('*') == file).map(|(s, _)| s.to_string()));
    let text = |url: String| async move { anyhow::Ok(app.http.get(url).send().await?.error_for_status()?.text().await?) };
    let (url, sha, ver) = if let Some(m) = node_major(name) {
        let r = node_releases(app).await?.into_iter().find(|r| major(&r.s("version")) == m).context("this version of Node.js is not available any more")?;
        let v = r.s("version");
        anyhow::ensure!(v.bytes().all(|b| b.is_ascii_digit() || b == b'.' || b == b'v'), "unexpected release list");
        let (base, f) = (format!("https://nodejs.org/dist/{v}/"), format!("node-{v}-linux-x64.tar.gz"));
        (format!("{base}{f}"), sum(&text(format!("{base}SHASUMS256.txt")).await?, &f), v.trim_start_matches('v').to_string())
    } else {
        // "baseline" also runs on processors without AVX2, which small servers often have.
        let (base, f) = ("https://github.com/oven-sh/bun/releases/latest/download/", "bun-linux-x64-baseline.zip");
        (format!("{base}{f}"), sum(&text(format!("{base}SHASUMS256.txt")).await?, f), String::new())
    };
    let sha = sha.filter(|s| s.len() == 64).context("the release list has no usable checksum")?;
    let pack = app.cfg.data_dir.join("cache").join(format!("{name}.pack"));
    download(app, name, &url, Some(&sha), &pack).await?;
    app.job(name, "running", 85, "Unpacking");
    let dest = root(app, name);
    let new = dest.with_extension("new");
    let _ = std::fs::remove_dir_all(&new);
    std::fs::create_dir_all(new.join("bin"))?;
    let ver = if name == "bun" {
        let (z, n) = (std::fs::File::open(&pack)?, new.join("bin"));
        tokio::task::spawn_blocking(move || unzip(z, &n, true, 1 << 30)).await??;
        let o = super::command(&new.join("bin/bun")).arg("--version").output().await?;
        anyhow::ensure!(o.status.success(), "Bun does not run on this processor");
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    } else {
        let o = super::command(Path::new("tar")).arg("-xzf").arg(&pack).arg("-C").arg(&new).args(["--strip-components=1", "--no-same-owner"]).output().await?;
        if !o.status.success() { bail!("the archive could not be unpacked: {}", String::from_utf8_lossy(&o.stderr).trim()) }
        ver
    };
    std::fs::write(new.join(".version"), ver)?;
    open(&new)?;
    open(&new.join("bin"))?;
    open(new.parent().context("no folder")?)?;
    // Running programs keep the files they have open, so the old version can go at any time.
    let old = dest.with_extension("old");
    let _ = std::fs::remove_dir_all(&old);
    if dest.exists() { std::fs::rename(&dest, &old)?; }
    std::fs::rename(&new, &dest)?;
    let _ = std::fs::remove_dir_all(&old);
    let _ = std::fs::remove_file(pack);
    Ok(())
}
/// Programs of a language that lost the right to run get it back: version 0.2 took it away when Composer was installed.
pub fn mend(app: &S) {
    #[cfg(unix)]
    for l in ["node", "bun"] { let n = runnable(&app.cfg.runtime().join(l)); if n > 0 { tracing::info!("{n} programs of {l} can run again") } }
    let _ = app;
}
#[cfg(unix)]
fn runnable(dir: &Path) -> usize {
    use std::os::unix::fs::PermissionsExt;
    let mut n = 0;
    for e in walkdir::WalkDir::new(dir).into_iter().flatten().filter(|e| e.file_type().is_file()) {
        let place = e.path().parent().and_then(|p| p.file_name()).and_then(|p| p.to_str()).unwrap_or("");
        if place != "bin" && !place.ends_with("-bin") { continue }
        if e.metadata().is_ok_and(|m| m.permissions().mode() & 0o111 == 0) && open(e.path()).is_ok() { n += 1 }
    }
    n
}
/// Customers may look into this folder.
fn open(p: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755))?; }
    let _ = p;
    Ok(())
}
pub fn remove(app: &S, name: &str) -> std::io::Result<()> { std::fs::remove_dir_all(root(app, name)) }

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    #[test]
    fn programs_can_run_again() {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("sora-m-{}", rand::random::<u32>()));
        std::fs::create_dir_all(d.join("24/bin")).unwrap();
        for f in ["24/bin/node", "24/README.md"] { std::fs::write(d.join(f), "x").unwrap(); std::fs::set_permissions(d.join(f), std::fs::Permissions::from_mode(0o644)).unwrap(); }
        assert_eq!((runnable(&d), runnable(&d)), (1, 0));
        assert_eq!(std::fs::metadata(d.join("24/README.md")).unwrap().permissions().mode() & 0o777, 0o644);
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn finds_commands() {
        let d = std::env::temp_dir().join(format!("sora-d-{}", rand::random::<u32>()));
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(detect(&d).0, "");
        std::fs::write(d.join("app.py"), "").unwrap();
        assert_eq!(detect(&d).2, ".venv/bin/python app.py");
        std::fs::write(d.join("package.json"), r#"{"scripts":{"build":"x","start":"y"}}"#).unwrap();
        assert_eq!(detect(&d), ("node", "npm install\nnpm run build".into(), "npm run start".into()));
        std::fs::write(d.join("package.json"), r#"{"scripts":{"build":"nuxt build"},"dependencies":{"nuxt":"^4"}}"#).unwrap();
        assert_eq!(detect(&d).2, "node .output/server/index.mjs");
        std::fs::write(d.join("package.json"), r#"{"main":"index.js"}"#).unwrap();
        std::fs::write(d.join("index.js"), "").unwrap();
        assert_eq!(detect(&d).2, "node index.js");
        std::fs::remove_dir_all(d).unwrap();
        assert!(known("node-24") && !known("node-") && !known("node-../x") && !known("ruby"));
    }
}
