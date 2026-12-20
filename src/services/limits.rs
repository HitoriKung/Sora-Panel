//! CPU and memory limits per account, enforced by Windows job objects and Linux control groups.
//!
//! Every account has one job or group. A customer's job sits inside the job of their reseller, so a reseller
//! and all of their customers together can never use more than the reseller's plan allows.
use crate::state::S;
#[cfg(windows)]
use std::{collections::HashMap, sync::Mutex};

/// Job handles by account. They stay open for the life of the panel, so limits can change at any time.
#[derive(Default)]
pub struct Limits(#[cfg(windows)] Mutex<HashMap<i64, usize>>);

/// Sizes a plan chooses instead of exact numbers, as a share in thousandths of what the owner of the plan
/// has: the whole server for the administrator's plans, the reseller's own share for a reseller's plans.
/// So nobody has to know the server to pick a sensible size.
pub const LEVELS: &[(&str, i64)] = &[("small", 125), ("medium", 250), ("large", 500), ("full", 1000)];

/// Memory of the server in MB.
pub fn memory_mb() -> i64 {
    static ALL: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    *ALL.get_or_init(|| { let mut s = sysinfo::System::new(); s.refresh_memory(); (s.total_memory() >> 20) as i64 })
}
pub fn cores() -> i64 { std::thread::available_parallelism().map(|n| n.get() as i64).unwrap_or(1) }

/// What the owner of plans has to share out: processor in percent of the server and memory in MB.
pub fn room(app: &S, owner: i64) -> (i64, i64) {
    let (c, r) = if is_admin(app, owner) { (-1, -1) } else { of(app, owner) };
    (if (1..100).contains(&c) { c } else { 100 }, if r > 0 { r.min(memory_mb()) } else { memory_mb() })
}
/// The processor and memory of a level, out of the room of its owner.
pub fn sized(level: &str, room: (i64, i64)) -> Option<(i64, i64)> {
    let share = LEVELS.iter().find(|l| l.0 == level)?.1;
    Some(((room.0 * share / 1000).max(1), (room.1 * share / 1000 / 64 * 64).max(128).min(room.1.max(128))))
}
fn is_admin(app: &S, uid: i64) -> bool { app.db.int("SELECT COUNT(*) FROM users WHERE id=? AND role='admin'", [uid]).unwrap_or(0) > 0 }

/// Limits from the plan: processor share in percent of the whole server, memory in MB, -1 = none.
pub fn of(app: &S, uid: i64) -> (i64, i64) {
    use crate::db::J;
    match app.db.row("SELECT u.role,p.cpu_pct,p.ram_mb,p.level,p.owner_id FROM users u LEFT JOIN plans p ON p.id=u.plan_id WHERE u.id=?", [uid]) {
        Ok(Some(r)) if r["role"] != "admin" && r["cpu_pct"].is_i64() => {
            // A plan's owner is always above the account (or the administrator), so this ends.
            if !r.s("level").is_empty() && r.i("owner_id") != uid {
                if let Some(v) = sized(&r.s("level"), room(app, r.i("owner_id"))) { return v }
            }
            (r.i("cpu_pct"), r.i("ram_mb"))
        }
        _ => (-1, -1),
    }
}

/// Windows reads the rate of an inner job as a share of the job around it, while plans mean the whole
/// server. Returns the rate in hundredths of a percent, 0 = no limit, with the memory limit in MB.
#[cfg(windows)]
fn values(app: &S, uid: i64) -> (u32, i64) {
    let (cpu, ram) = of(app, uid);
    let boss = boss(app, uid);
    let outer = if boss == 0 { 100 } else { match of(app, boss).0 { n @ 1..=100 => n, _ => 100 } };
    (rate(cpu, outer), ram)
}
#[cfg(windows)]
fn rate(cpu: i64, outer: i64) -> u32 {
    if cpu < 1 || cpu >= outer { 0 } else { (cpu * 10_000 / outer) as u32 }
}
/// The reseller above an account, 0 when there is none.
fn boss(app: &S, uid: i64) -> i64 {
    app.db.int("SELECT p.id FROM users u JOIN users p ON p.id=u.parent_id AND p.role='reseller' WHERE u.id=?", [uid]).unwrap_or(0)
}

#[cfg(windows)]
mod sys {
    use windows_sys::Win32::{Foundation::HANDLE, System::JobObjects::*};

    pub fn create() -> Option<usize> {
        let h = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        (!h.is_null()).then_some(h as usize)
    }
    pub fn apply(job: usize, rate: u32, ram_mb: i64) {
        unsafe {
            let mut c: JOBOBJECT_CPU_RATE_CONTROL_INFORMATION = std::mem::zeroed();
            if rate > 0 {
                c.ControlFlags = JOB_OBJECT_CPU_RATE_CONTROL_ENABLE | JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP;
                c.Anonymous.CpuRate = rate;
            }
            let a = SetInformationJobObject(job as HANDLE, JobObjectCpuRateControlInformation, &c as *const _ as *const _, std::mem::size_of_val(&c) as u32);
            let mut m: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            if ram_mb > 0 {
                m.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_JOB_MEMORY;
                m.JobMemoryLimit = (ram_mb as usize) << 20;
            }
            let b = SetInformationJobObject(job as HANDLE, JobObjectExtendedLimitInformation, &m as *const _ as *const _, std::mem::size_of_val(&m) as u32);
            // Turning a CPU limit off that was never on reports an error, which is fine.
            if b == 0 || (a == 0 && rate > 0) {
                tracing::warn!("could not set a CPU or memory limit: {}", std::io::Error::last_os_error());
            }
        }
    }
    pub fn assign(job: usize, process: usize) -> bool {
        unsafe { AssignProcessToJobObject(job as HANDLE, process as HANDLE) != 0 }
    }
}

#[cfg(windows)]
impl Limits {
    /// The account's job and the one around it, outermost first.
    fn chain(&self, app: &S, uid: i64) -> Vec<usize> {
        let boss = boss(app, uid);
        let mut m = self.0.lock().unwrap();
        let mut v = vec![];
        for id in [boss, uid] {
            if id == 0 { continue }
            if let std::collections::hash_map::Entry::Vacant(e) = m.entry(id) {
                let Some(j) = sys::create() else { continue };
                let (rate, ram) = values(app, id);
                sys::apply(j, rate, ram);
                e.insert(j);
            }
            v.extend(m.get(&id).copied());
        }
        v
    }
}

fn free(app: &S, uid: i64) -> rusqlite::Result<bool> {
    Ok(uid == 0 || app.db.int("SELECT COUNT(*) FROM users WHERE id=? AND role='admin'", [uid])? > 0)
}
/// Put a freshly started program under the limits of its account. Programs it starts inherit them.
#[cfg(windows)]
pub fn hold(app: &S, uid: i64, child: &tokio::process::Child) -> anyhow::Result<()> {
    if free(app, uid)? { return Ok(()) }
    let Some(p) = child.raw_handle() else { return Ok(()) };
    for j in app.limits.chain(app, uid) {
        if !sys::assign(j, p as usize) {
            let e = std::io::Error::last_os_error();
            // A program that has already ended needs no limit.
            let (cpu, ram) = of(app, uid);
            if cpu > 0 || ram > 0 { tracing::warn!("limits for account {uid}: {e}"); }
        }
    }
    Ok(())
}
/// On Linux a program joins its group before its first instruction, see `prepare`.
#[cfg(unix)]
pub fn hold(_: &S, _: i64, _: &tokio::process::Child) -> anyhow::Result<()> { Ok(()) }
#[cfg(windows)]
pub fn prepare(_: &S, _: i64, _: &mut tokio::process::Command) -> anyhow::Result<()> { Ok(()) }

/// Apply changed plans to everything that is already running.
#[cfg(windows)]
pub fn refresh(app: &S) {
    let all: Vec<(i64, usize)> = app.limits.0.lock().unwrap().iter().map(|(k, v)| (*k, *v)).collect();
    for (id, job) in all {
        let (rate, ram) = values(app, id);
        sys::apply(job, rate, ram);
    }
}
#[cfg(windows)]
pub fn forget(_: &S, _: i64) {}

#[cfg(windows)]
pub fn prepare_app(_: &S, _: &serde_json::Value, _: &mut tokio::process::Command) -> anyhow::Result<()> { Ok(()) }
#[cfg(windows)]
pub fn usage(_: &S, _: i64, _: i64) -> Option<Usage> { None }
#[cfg(windows)]
pub fn account(_: &S, _: i64) -> Option<Usage> { None }
#[cfg(windows)]
pub fn forget_app(_: &S, _: i64, _: i64) {}
#[cfg(windows)]
pub fn end_app(_: &S, _: i64, _: i64) {}
#[cfg(windows)]
pub struct Cell;
#[cfg(windows)]
pub fn cell(app: &S, uid: i64, c: &mut tokio::process::Command) -> anyhow::Result<Cell> { prepare(app, uid, c).map(|_| Cell) }

/// What an application uses right now: memory in bytes, processor time so far in microseconds, and
/// how often it was ended because its memory was full.
pub struct Usage { pub ram: u64, pub cpu: u64, pub full: u64 }

#[cfg(unix)]
pub use groups::{account, cell, end_app, forget, forget_app, prepare, prepare_app, refresh, usage};
/// Control groups (version 2). An account is the folder u<id>, a customer lies inside the folder of
/// the reseller. Programs sit in the folder "run" below it, because a group with groups inside
/// cannot hold programs itself.
#[cfg(unix)]
mod groups {
    use super::*;
    use std::{io::Write, path::{Path, PathBuf}, sync::OnceLock};

    const ROOT: &str = "/sys/fs/cgroup";
    /// The part of the tree that belongs to this panel, None when limits are not possible.
    fn base(app: &S) -> Option<&'static PathBuf> {
        static B: OnceLock<Option<PathBuf>> = OnceLock::new();
        B.get_or_init(|| match find(app) {
            Ok(p) => Some(p),
            Err(e) => {
                tracing::warn!("CPU and memory limits are not available: {e:#}");
                None
            }
        }).as_ref()
    }
    fn find(app: &S) -> anyhow::Result<PathBuf> {
        anyhow::ensure!(crate::os::root(), "the panel does not run as root");
        anyhow::ensure!(Path::new(ROOT).join("cgroup.controllers").exists(), "this system has no cgroups version 2");
        let own = std::fs::read_to_string("/proc/self/cgroup")?;
        let own = own.trim().rsplit("::").next().unwrap_or("/").to_string();
        if own.ends_with(".service") {
            // systemd has handed this part of the tree over (Delegate=yes). The panel itself moves aside.
            let b = Path::new(ROOT).join(own.trim_start_matches('/'));
            let me = b.join("panel");
            std::fs::create_dir_all(&me)?;
            for p in std::fs::read_to_string(b.join("cgroup.procs"))?.lines() { std::fs::write(me.join("cgroup.procs"), p)?; }
            share(&b)?;
            return Ok(b);
        }
        // Started by hand: a part of its own, per panel.
        let b = Path::new(ROOT).join(format!("sorapanel-{}", app.cfg.panel_port));
        std::fs::create_dir_all(&b)?;
        share(Path::new(ROOT))?;
        share(&b)?;
        // Programs of a panel that was killed.
        let _ = std::fs::write(b.join("cgroup.kill"), "1");
        Ok(b)
    }
    fn share(p: &Path) -> std::io::Result<()> { std::fs::write(p.join("cgroup.subtree_control"), "+cpu +memory +pids") }

    fn folder(app: &S, uid: i64) -> Option<PathBuf> {
        let (b, boss) = (base(app)?, boss(app, uid));
        Some(if boss == 0 { b.join(format!("u{uid}")) } else { b.join(format!("u{boss}")).join(format!("u{uid}")) })
    }
    fn apply(app: &S, uid: i64, p: &Path) -> std::io::Result<()> {
        let (cpu, ram) = of(app, uid);
        write(p, cpu, ram)
    }
    fn write(p: &Path, cpu: i64, ram: i64) -> std::io::Result<()> {
        let cores = std::thread::available_parallelism().map(|n| n.get() as i64).unwrap_or(1);
        let set = |f: &str, v: String| std::fs::write(p.join(f), v);
        // Time per tenth of a second, over all processors.
        set("cpu.max", if (1..100).contains(&cpu) { format!("{} 100000", (cpu * cores * 1000).max(1000)) } else { "max 100000".into() })?;
        set("memory.max", if ram > 0 { (ram << 20).to_string() } else { "max".into() })?;
        // Without swap on the server this file does not exist.
        let _ = set("memory.swap.max", if ram > 0 { "0".into() } else { "max".into() });
        // Stops a program that only starts copies of itself.
        set("pids.max", "2000".into())
    }
    /// The folder for the programs of an account, with everything around it.
    fn enter(app: &S, uid: i64) -> Option<std::io::Result<PathBuf>> {
        let p = folder(app, uid)?;
        let boss = boss(app, uid);
        Some((|| {
            for (id, d) in [(boss, p.parent()), (uid, Some(p.as_path()))] {
                let Some(d) = d.filter(|d| id != 0 && !d.exists()) else { continue };
                std::fs::create_dir_all(d)?;
                apply(app, id, d)?;
                share(d)?;
            }
            let run = p.join("run");
            std::fs::create_dir_all(&run)?;
            Ok(run)
        })())
    }

    /// Make a program start inside the limits of its account.
    pub fn prepare(app: &S, uid: i64, c: &mut tokio::process::Command) -> anyhow::Result<()> {
        if free(app, uid)? { return Ok(()) }
        let procs = match enter(app, uid) {
            None => return Ok(()),
            Some(r) => r.and_then(|d| std::fs::OpenOptions::new().write(true).open(d.join("cgroup.procs"))),
        };
        // A customer must not run without the limits they have.
        let procs = procs.map_err(|e| anyhow::anyhow!("limits for account {uid}: {e}"))?;
        // Opened by the panel, so it still works after the program has changed to the customer's user.
        unsafe { c.pre_exec(move || (&procs).write_all(b"0")); }
        Ok(())
    }
    /// Every application has a folder of its own beside "run", for its own limits and figures.
    fn app_folder(app: &S, uid: i64, id: i64) -> Option<PathBuf> {
        let p = if free(app, uid).ok()? { base(app)?.clone() } else { folder(app, uid)? };
        Some(p.join(format!("a{id}")))
    }
    pub fn prepare_app(app: &S, a: &serde_json::Value, c: &mut tokio::process::Command) -> anyhow::Result<()> {
        use crate::db::J;
        let (uid, id) = (a.i("user_id"), a.i("id"));
        // The groups around it first. An administrator has none.
        if !free(app, uid)? { if let Some(r) = enter(app, uid) { r.map_err(|e| anyhow::anyhow!("limits for account {uid}: {e}"))?; } }
        let Some(p) = app_folder(app, uid, id) else { return Ok(()) };
        let open = || -> std::io::Result<std::fs::File> {
            std::fs::create_dir_all(&p)?;
            write(&p, a.i("cpu_pct"), a.i("ram_mb"))?;
            std::fs::OpenOptions::new().write(true).open(p.join("cgroup.procs"))
        };
        let procs = open().map_err(|e| anyhow::anyhow!("limits for application {id}: {e}"))?;
        unsafe { c.pre_exec(move || (&procs).write_all(b"0")); }
        Ok(())
    }
    pub fn usage(app: &S, uid: i64, id: i64) -> Option<Usage> {
        figures(&app_folder(app, uid, id)?)
    }
    /// Everything an account runs, websites and applications, together with its customers.
    pub fn account(app: &S, uid: i64) -> Option<Usage> {
        if free(app, uid).ok()? { return None }
        let p = folder(app, uid)?;
        if p.exists() { figures(&p) } else { Some(Usage { ram: 0, cpu: 0, full: 0 }) }
    }
    fn figures(p: &Path) -> Option<Usage> {
        let read = |f: &str| std::fs::read_to_string(p.join(f)).unwrap_or_default();
        let find = |t: &str, k: &str| t.lines().find_map(|l| l.strip_prefix(k)?.trim().parse::<u64>().ok()).unwrap_or(0);
        let now = read("memory.current").trim().parse::<u64>().ok()?;
        // Files that the system keeps in memory only because nobody else needs the room do not count.
        Some(Usage { ram: now.saturating_sub(find(&read("memory.stat"), "inactive_file ")), cpu: find(&read("cpu.stat"), "usage_usec "), full: find(&read("memory.events"), "oom_kill ") })
    }
    /// End everything an application has started, also what moved itself to the background.
    pub fn end_app(app: &S, uid: i64, id: i64) {
        if let Some(p) = app_folder(app, uid, id).filter(|p| p.exists()) { let _ = std::fs::write(p.join("cgroup.kill"), "1"); }
    }
    /// A place of its own for one command. Whatever is left of it ends when this is dropped.
    pub struct Cell(Option<PathBuf>);
    pub fn cell(app: &S, uid: i64, c: &mut tokio::process::Command) -> anyhow::Result<Cell> {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let p = if free(app, uid)? { base(app).cloned() } else {
            match enter(app, uid) { None => None, Some(r) => { r.map_err(|e| anyhow::anyhow!("limits for account {uid}: {e}"))?; folder(app, uid) } }
        };
        let Some(p) = p.map(|p| p.join(format!("t{}", N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)))) else { return Ok(Cell(None)) };
        let open = || -> std::io::Result<std::fs::File> {
            std::fs::create_dir_all(&p)?;
            write(&p, -1, -1)?;
            std::fs::OpenOptions::new().write(true).open(p.join("cgroup.procs"))
        };
        let procs = open().map_err(|e| anyhow::anyhow!("limits for account {uid}: {e}"))?;
        unsafe { c.pre_exec(move || (&procs).write_all(b"0")); }
        Ok(Cell(Some(p)))
    }
    impl Drop for Cell {
        fn drop(&mut self) {
            let Some(p) = self.0.take() else { return };
            let _ = std::fs::write(p.join("cgroup.kill"), "1");
            clear(p);
        }
    }
    pub fn forget_app(app: &S, uid: i64, id: i64) {
        let Some(p) = app_folder(app, uid, id).filter(|p| p.exists()) else { return };
        let _ = std::fs::write(p.join("cgroup.kill"), "1");
        clear(p);
    }
    /// The folder can go as soon as its last program has ended.
    fn clear(p: PathBuf) {
        tokio::spawn(async move {
            for _ in 0..40 {
                if std::fs::remove_dir(&p).is_ok() { return }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        });
    }
    pub fn refresh(app: &S) {
        for u in app.db.rows("SELECT id FROM users WHERE role<>'admin' AND helper=0", []).unwrap_or_default() {
            use crate::db::J;
            let Some(p) = folder(app, u.i("id")).filter(|p| p.exists()) else { continue };
            if let Err(e) = apply(app, u.i("id"), &p) { tracing::warn!("limits for account {}: {e}", u.i("id")) }
        }
    }
    /// End everything an account still runs. Works after its row is gone too.
    pub fn forget(app: &S, uid: i64) {
        let Some(b) = base(app) else { return };
        let name = format!("u{uid}");
        let mut all = vec![b.join(&name)];
        all.extend(std::fs::read_dir(b).into_iter().flatten().flatten().map(|e| e.path().join(&name)));
        for p in all.into_iter().filter(|p| p.exists()) {
            let _ = std::fs::write(p.join("cgroup.kill"), "1");
            for _ in 0..20 {
                for e in std::fs::read_dir(&p).into_iter().flatten().flatten().filter(|e| e.path().is_dir()) { let _ = std::fs::remove_dir(e.path()); }
                if std::fs::remove_dir(&p).is_ok() { break }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::sys;
    use std::{os::windows::io::AsRawHandle, process::{Command, Stdio}, time::Duration};
    /// CPU share of the whole machine that a busy program gets inside these nested jobs.
    fn share(outer: i64, inner: i64) -> f64 {
        use windows_sys::Win32::System::Threading::GetProcessTimes;
        let cores = std::thread::available_parallelism().unwrap().get();
        let script = "1..64 | % { $r=[runspacefactory]::CreateRunspace(); $r.Open(); $p=[powershell]::Create(); $p.Runspace=$r; [void]$p.AddScript('while(1){}').BeginInvoke() }; Start-Sleep 60";
        let (a, b) = (sys::create().unwrap(), sys::create().unwrap());
        sys::apply(a, super::rate(outer, 100), -1);
        sys::apply(b, super::rate(inner, if outer > 0 { outer } else { 100 }), -1);
        let mut c = Command::new("powershell").args(["-NoProfile", "-Command", script]).stdout(Stdio::null()).spawn().unwrap();
        assert!(sys::assign(a, c.as_raw_handle() as usize) && sys::assign(b, c.as_raw_handle() as usize));
        std::thread::sleep(Duration::from_secs(5));
        let used = || unsafe {
            let mut t: [windows_sys::Win32::Foundation::FILETIME; 4] = std::mem::zeroed();
            let p = t.as_mut_ptr();
            GetProcessTimes(c.as_raw_handle() as _, p, p.add(1), p.add(2), p.add(3));
            t[2..].iter().map(|f| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 1e7).sum::<f64>()
        };
        let u = used();
        std::thread::sleep(Duration::from_secs(4));
        let r = (used() - u) / 4.0 / cores as f64 * 100.0;
        let _ = c.kill();
        r
    }
    #[test]
    #[ignore = "keeps the processor busy for half a minute"]
    fn cpu_shares() {
        for (o, i) in [(40, 10), (20, 50)] {
            let got = share(o, i);
            println!("reseller {o}, customer {i}: {got:.1}% of the server");
            assert!((got - o.min(i) as f64).abs() < 4.0);
        }
    }
}
