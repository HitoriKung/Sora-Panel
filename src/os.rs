//! What differs between Windows and Linux around accounts and files.
//!
//! On Linux every account has a user of its own. Its programs run as that user, and the panel, which
//! is root, takes on the same identity whenever it touches the account's files. New files so belong
//! to the customer, and a link planted in a home leads nowhere the customer could not go anyway.
use crate::state::S;
use std::path::Path;

/// File access in the name of an account, until dropped. It belongs to one thread, so the compiler
/// refuses to keep it across an `await`.
pub struct As {
    #[cfg(unix)]
    back: Option<(u32, u32)>,
    _here: std::marker::PhantomData<*const ()>,
}
pub fn act(account: i64) -> As { sys::act(account) }
/// Run `f` with the file rights of an account. Account 0 is phpMyAdmin.
pub fn by<T>(account: i64, f: impl FnOnce() -> T) -> T {
    let _as = act(account);
    f()
}
/// The same for longer work, away from the threads that serve requests.
pub async fn work<T: Send + 'static>(account: i64, f: impl FnOnce() -> T + Send + 'static) -> Result<T, tokio::task::JoinError> {
    tokio::task::spawn_blocking(move || by(account, f)).await
}

/// Create the home of an account, or hand an existing one over to its user.
pub fn home(app: &S, account: i64, name: &str) -> std::io::Result<()> {
    let home = app.cfg.home(name);
    std::fs::create_dir_all(&home)?;
    sys::own(&home, account)?;
    by(account, || std::fs::create_dir_all(home.join("tmp")))?;
    sys::enroll(account, name, &home);
    Ok(())
}
pub use sys::{forget, own, run_as, Group};

#[cfg(windows)]
mod sys {
    use super::*;
    pub fn act(_: i64) -> As { As { _here: Default::default() } }
    pub fn own(_: &Path, _: i64) -> std::io::Result<()> { Ok(()) }
    pub fn enroll(_: i64, _: &str, _: &Path) {}
    pub fn forget(_: i64, _: &str) {}
    pub fn run_as(_: &mut tokio::process::Command, _: i64) {}
    pub struct Group;
    impl Group { pub fn of(_: &tokio::process::Child) -> Self { Group } }
}

#[cfg(unix)]
pub use sys::{apt, child, chown, folders, has, outside, publish, root, service_user, start_up, trim};
#[cfg(unix)]
mod sys {
    use super::*;
    use std::{os::unix::fs::{lchown, MetadataExt, PermissionsExt}, path::PathBuf, process::Stdio, sync::OnceLock};

    /// 65536 to 99999 is kept free by Debian and Ubuntu, above it start the ranges for containers.
    fn uid(account: i64) -> u32 {
        if (0..30_000).contains(&account) { 70_000 + account as u32 } else { (1_900_000_000 + account.clamp(0, 100_000_000)) as u32 }
    }
    /// Without root there is one user for everything. Good enough for a look on your own computer.
    pub fn root() -> bool {
        static R: OnceLock<bool> = OnceLock::new();
        *R.get_or_init(|| unsafe { libc::geteuid() } == 0)
    }

    fn identity(uid: u32, gid: u32) -> (u32, u32) {
        // These change the calling thread only, and the kernel drops root's right to ignore file
        // permissions together with the user id.
        unsafe {
            let g = libc::setfsgid(gid) as u32;
            (libc::setfsuid(uid) as u32, g)
        }
    }
    pub fn act(account: i64) -> As {
        let back = root().then(|| {
            let id = uid(account);
            let old = identity(id, id);
            // Going on as root would be worse than stopping here.
            assert!(unsafe { libc::setfsuid(u32::MAX) } as u32 == id, "could not take on the rights of account {account}");
            old
        });
        As { back, _here: Default::default() }
    }
    impl Drop for As {
        fn drop(&mut self) {
            if let Some((u, g)) = self.back { identity(u, g); }
        }
    }

    /// Before any thread or file exists: new files are private, and no rights come from groups.
    pub fn start_up() {
        unsafe {
            libc::umask(0o077);
            // Few memory pools: the panel is small, and every pool keeps memory for itself.
            #[cfg(target_env = "gnu")]
            libc::mallopt(libc::M_ARENA_MAX, 2);
            if root() { libc::setgroups(0, std::ptr::null()); }
        }
    }
    /// Give memory back that only a busy moment needed.
    pub fn trim() {
        #[cfg(target_env = "gnu")]
        unsafe { libc::malloc_trim(0); }
    }
    fn mode(p: &Path, m: u32) -> std::io::Result<()> { std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)) }
    /// Customers may pass through these folders to their own files, but not look around.
    pub fn folders(data: &Path) -> std::io::Result<()> {
        for d in ["", "homes", "runtime", "php-conf", "logs", "mysql-run", "run"] {
            let p = data.join(d);
            std::fs::create_dir_all(&p)?;
            mode(&p, if d == "run" { 0o700 } else { 0o711 })?;
        }
        Ok(())
    }
    pub fn chown(p: &Path, id: u32) -> std::io::Result<()> { if root() { lchown(p, Some(id), Some(id)) } else { Ok(()) } }
    pub fn own(p: &Path, account: i64) -> std::io::Result<()> {
        if !root() { return Ok(()) }
        let id = uid(account);
        mode(p, 0o700)?;
        if std::fs::symlink_metadata(p)?.uid() == id { return Ok(()) }
        // Only a new home or one copied from another server gets here, so no customer program runs in it.
        for e in walkdir::WalkDir::new(p).contents_first(true).into_iter().flatten() { chown(e.path(), id)?; }
        Ok(())
    }
    /// Let every program read a folder of the panel, such as phpMyAdmin.
    pub fn publish(p: &Path) -> std::io::Result<()> {
        for e in walkdir::WalkDir::new(p).into_iter().flatten() {
            if !e.file_type().is_symlink() { mode(e.path(), if e.file_type().is_dir() { 0o755 } else { 0o644 })?; }
        }
        Ok(())
    }

    /// User and group id of a user that a package has created.
    pub fn service_user(name: &str) -> Option<u32> {
        let f = std::fs::read_to_string("/etc/passwd").ok()?;
        f.lines().map(|l| l.split(':').collect::<Vec<_>>()).find(|v| v.len() > 3 && v[0] == name).and_then(|v| v[2].parse().ok())
    }
    /// Prepare a program: never outlive the panel, normal permissions for new files.
    pub fn child(c: &mut tokio::process::Command) {
        unsafe {
            c.pre_exec(|| {
                libc::umask(0o022);
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
    }
    pub fn run_as(c: &mut tokio::process::Command, account: i64) {
        if root() { c.gid(uid(account)).uid(uid(account)); }
        c.process_group(0);
    }
    /// A started program with everything it started: all of it ends when this is dropped.
    pub struct Group(i32);
    impl Group {
        pub fn of(c: &tokio::process::Child) -> Self { Group(c.id().unwrap_or(0) as i32) }
    }
    impl Drop for Group {
        fn drop(&mut self) { if self.0 > 1 { unsafe { libc::killpg(self.0, libc::SIGKILL); } } }
    }

    /// Set when systemd has started this program.
    fn systemd() -> bool { std::env::var_os("INVOCATION_ID").is_some() }
    /// A command that changes the system itself. The service cannot write there, so systemd runs it
    /// beside the panel, where it also survives a restart of the panel in the middle.
    pub fn outside(program: &str, args: &[&str]) -> tokio::process::Command {
        let envs = ["DEBIAN_FRONTEND=noninteractive", "NEEDRESTART_SUSPEND=1", "LC_ALL=C.UTF-8", "PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"];
        let mut c;
        if systemd() {
            c = tokio::process::Command::new("systemd-run");
            c.args(["--quiet", "--collect", "--wait", "--pipe", "--property=UMask=0022"]).args(envs.map(|e| format!("--setenv={e}"))).arg("--").arg(program);
        } else {
            c = tokio::process::Command::new(program);
            c.envs(envs.map(|e| e.split_once('=').unwrap()));
            unsafe { c.pre_exec(|| { libc::umask(0o022); Ok(()) }); }
        }
        c.args(args).stdin(Stdio::null());
        c
    }
    /// Run a command of the package system. `note` hears the progress in percent and what happens.
    pub async fn apt(program: &str, args: &[&str], mut note: impl FnMut(u8, &str)) -> anyhow::Result<()> {
        use tokio::io::AsyncBufReadExt;
        let mut child = outside(program, args).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
        let err = child.stderr.take().unwrap();
        let err = tokio::spawn(async move {
            let (mut l, mut last) = (tokio::io::BufReader::new(err).lines(), String::new());
            while let Ok(Some(s)) = l.next_line().await {
                // the first real error names the cause, later ones only follow from it
                if s.starts_with("E:") && !last.starts_with("E:") || (!s.trim().is_empty() && !s.starts_with("W:") && !last.starts_with("E:")) { last = s }
            }
            last
        });
        let mut out = tokio::io::BufReader::new(child.stdout.take().unwrap()).lines();
        while let Ok(Some(s)) = out.next_line().await {
            let mut p = s.splitn(4, ':');
            let (kind, _, pct) = (p.next(), p.next(), p.next());
            let pct = pct.and_then(|p| p.trim().parse::<f32>().ok()).unwrap_or(0.0);
            match kind {
                Some("dlstatus") => note((pct * 0.4) as u8, "Downloading"),
                Some("pmstatus") => note((40.0 + pct * 0.5) as u8, "Installing"),
                _ => {}
            }
        }
        let st = child.wait().await?;
        let err = err.await.unwrap_or_default();
        anyhow::ensure!(st.success(), "{}", if err.is_empty() { format!("{program} failed ({st})") } else { err });
        Ok(())
    }
    pub fn has(program: &str) -> Option<PathBuf> {
        ["/usr/local/sbin", "/usr/local/bin", "/usr/sbin", "/usr/bin", "/sbin", "/bin"].iter().map(|d| Path::new(d).join(program)).find(|p| p.is_file())
    }

    fn login(name: &str) -> String { format!("sora_{name}") }
    /// Give the number a name, for `ls`, `top` and programs that ask who they are. Access never depends on it.
    pub fn enroll(account: i64, name: &str, home: &Path) {
        let (n, id, home) = (login(name), uid(account).to_string(), home.to_string_lossy().to_string());
        if !root() || service_user(&n).is_some() { return }
        one_at_a_time(async move {
            let r = async {
                outside("groupadd", &["--gid", &id, &n]).status().await?;
                outside("useradd", &["--system", "--no-log-init", "--no-create-home", "--home-dir", &home, "--shell", "/usr/sbin/nologin", "--uid", &id, "--gid", &id, &n]).output().await
            }.await;
            if !matches!(&r, Ok(o) if o.status.success()) { tracing::warn!("could not name the Linux user {n}") }
        });
    }
    pub fn forget(account: i64, name: &str) {
        let n = login(name);
        if !root() || service_user(&n) != Some(uid(account)) { return }
        one_at_a_time(async move { let _ = outside("userdel", &[&n]).output().await; });
    }
    fn one_at_a_time(f: impl std::future::Future<Output = ()> + Send + 'static) {
        static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        tokio::spawn(async move { let _turn = TURN.lock().await; f.await });
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn identities() {
            if !root() { return }
            let d = std::env::temp_dir().join(format!("sora-os-{}", rand::random::<u32>()));
            std::fs::create_dir_all(d.join("a")).unwrap();
            mode(&d, 0o711).unwrap();
            own(&d.join("a"), 1).unwrap();
            std::fs::write(d.join("secret"), "x").unwrap();
            mode(&d.join("secret"), 0o600).unwrap();
            by(1, || std::fs::write(d.join("a/f"), "mine")).unwrap();
            assert_eq!(std::fs::metadata(d.join("a/f")).unwrap().uid(), 70_001);
            assert!(by(2, || std::fs::read(d.join("a/f"))).is_err(), "another account must not read it");
            std::os::unix::fs::symlink(d.join("secret"), d.join("a/link")).unwrap();
            assert!(by(1, || std::fs::read(d.join("a/link"))).is_err(), "a link must not lend the rights of root");
            assert!(std::fs::read(d.join("a/link")).is_ok(), "root is itself again");
            by(1, || { by(2, || ()); assert!(std::fs::read(d.join("secret")).is_err()) });
            std::fs::remove_dir_all(d).unwrap();
        }
    }
}
