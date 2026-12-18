//! Walls around the programs of customers.
//!
//! A program already runs as the Linux user of its account and inside the limits of the plan. On top of
//! that it gets a list of the folders it may touch (Landlock), and parts of the kernel it never needs
//! are closed (seccomp). Both belong to the program and everything it starts, and nothing can take them
//! off again. Neither needs rights the panel does not have, so the panel stays as small as it is.
use crate::state::S;
use std::path::{Path, PathBuf};

/// What a program may reach.
pub struct Room {
    /// Folders it may read, change and run programs from.
    pub own: Vec<PathBuf>,
    /// Folders it may only read and run programs from.
    pub look: Vec<PathBuf>,
}

#[cfg(not(target_os = "linux"))]
pub fn shut(_: &S, _: &mut tokio::process::Command, _: Room) -> anyhow::Result<()> { Ok(()) }
#[cfg(not(target_os = "linux"))]
pub fn level() -> i64 { 0 }
#[cfg(target_os = "linux")]
pub use linux::{level, shut};

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::{ffi::CString, os::{fd::{AsRawFd, FromRawFd, OwnedFd}, unix::ffi::OsStrExt}, sync::OnceLock};

    // Landlock, see linux/landlock.h. The numbers are the same on every processor.
    const CREATE: libc::c_long = 444;
    const ADD: libc::c_long = 445;
    const RESTRICT: libc::c_long = 446;
    const EXECUTE: u64 = 1;
    const WRITE: u64 = 1 << 1;
    const READ: u64 = 1 << 2;
    const LIST: u64 = 1 << 3;
    const DEVICES: u64 = (1 << 6) | (1 << 11);
    const TRUNCATE: u64 = 1 << 14;
    const IOCTL: u64 = 1 << 15;
    /// Rights that make sense for a single file.
    const FILE: u64 = EXECUTE | WRITE | READ | TRUNCATE | IOCTL;

    #[repr(C)]
    struct Rules { files: u64, net: u64, scoped: u64 }
    #[repr(C, packed)]
    struct Rule { allowed: u64, parent: i32 }

    /// Version of Landlock in this kernel, 0 without it.
    pub fn level() -> i64 {
        static L: OnceLock<i64> = OnceLock::new();
        *L.get_or_init(|| {
            let v = unsafe { libc::syscall(CREATE, std::ptr::null::<Rules>(), 0usize, 1u32) } as i64;
            if v < 1 { tracing::warn!("this kernel has no Landlock: programs are kept apart by their users only") }
            v.max(0)
        })
    }
    fn all(level: i64) -> u64 {
        let bits = match level { 0 => 0, 1 => 13, 2 => 14, 3 | 4 => 15, _ => 16 };
        (1u64 << bits) - 1
    }

    /// Settings of the system that programs and languages read. Everything else in /etc stays closed.
    const ETC: &[&str] = &["alternatives", "ld.so.cache", "ld.so.conf", "ld.so.conf.d", "ld.so.preload", "ssl", "ca-certificates", "ca-certificates.conf", "pki", "resolv.conf", "hosts", "host.conf", "hostname", "nsswitch.conf", "gai.conf", "networks", "services", "protocols", "passwd", "group", "localtime", "timezone", "locale.alias", "locale.conf", "default/locale", "terminfo", "inputrc", "environment", "profile", "bash.bashrc", "debian_version", "lsb-release", "os-release", "issue", "mime.types", "magic", "fonts", "ImageMagick-6", "ImageMagick-7", "gitconfig", "gitattributes", "npmrc", "wgetrc", "pip.conf", "perl", "python3", "java", "php", "mysql/conf.d", "ssh/ssh_config", "ssh/ssh_config.d", "ssh/ssh_known_hosts"];

    fn open(p: &Path) -> Option<OwnedFd> {
        let p = CString::new(p.as_os_str().as_bytes()).ok()?;
        let fd = unsafe { libc::open(p.as_ptr(), libc::O_PATH | libc::O_CLOEXEC) };
        (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd) })
    }
    fn rules(level: i64, room: &Room) -> anyhow::Result<OwnedFd> {
        let every = all(level);
        let attr = Rules { files: every, net: 0, scoped: if level >= 6 { 3 } else { 0 } };
        let size = match level { 1..=3 => 8usize, 4 | 5 => 16, _ => 24 };
        let fd = unsafe { libc::syscall(CREATE, &attr as *const Rules, size, 0u32) } as i32;
        anyhow::ensure!(fd >= 0, "{}", std::io::Error::last_os_error());
        let set = unsafe { OwnedFd::from_raw_fd(fd) };
        let allow = |p: &Path, rights: u64, must: bool| -> anyhow::Result<()> {
            let Some(at) = open(p) else { anyhow::ensure!(!must, "{} cannot be opened", p.display()); return Ok(()) };
            let mut st: libc::stat = unsafe { std::mem::zeroed() };
            anyhow::ensure!(unsafe { libc::fstat(at.as_raw_fd(), &mut st) } == 0, "{}", std::io::Error::last_os_error());
            let rights = if st.st_mode & libc::S_IFMT == libc::S_IFDIR { rights } else { rights & FILE };
            let r = Rule { allowed: rights & every, parent: at.as_raw_fd() };
            let ok = unsafe { libc::syscall(ADD, set.as_raw_fd(), 1u32, &r as *const Rule, 0u32) };
            anyhow::ensure!(ok == 0, "{}: {}", p.display(), std::io::Error::last_os_error());
            Ok(())
        };
        let look = EXECUTE | READ | LIST;
        for p in &room.own { allow(p, every & !DEVICES & !IOCTL, true)?; }
        for p in &room.look { allow(p, look, false)?; }
        for p in ["/usr", "/bin", "/sbin", "/lib", "/lib64", "/lib32"] { allow(Path::new(p), look, false)?; }
        for p in ETC { allow(&Path::new("/etc").join(p), READ | LIST, false)?; }
        // What the kernel tells about the processor, the memory and the program itself. The processes
        // of others are hidden by their users.
        for p in ["/proc", "/sys/devices/system", "/sys/fs/cgroup", "/sys/kernel/mm", "/run/systemd/resolve", "/var/cache/fontconfig"] { allow(Path::new(p), READ | LIST, false)?; }
        for p in ["null", "zero", "full", "random", "urandom", "tty", "ptmx", "pts"] { allow(&Path::new("/dev").join(p), READ | WRITE | LIST | IOCTL, false)?; }
        // Locks between the processes of one program, such as Python's multiprocessing.
        allow(Path::new("/dev/shm"), every & !DEVICES & !IOCTL & !EXECUTE, false)?;
        Ok(set)
    }

    /// Calls that only serve to change the system, to look into other programs or to leave the walls.
    fn closed() -> Vec<libc::c_long> {
        vec![
            libc::SYS_mount, libc::SYS_umount2, libc::SYS_pivot_root, libc::SYS_chroot, libc::SYS_setns, libc::SYS_ptrace, libc::SYS_process_vm_readv, libc::SYS_process_vm_writev,
            libc::SYS_keyctl, libc::SYS_add_key, libc::SYS_request_key, libc::SYS_bpf, libc::SYS_perf_event_open, libc::SYS_userfaultfd, libc::SYS_kexec_load, libc::SYS_init_module,
            libc::SYS_finit_module, libc::SYS_delete_module, libc::SYS_open_by_handle_at, libc::SYS_open_tree, libc::SYS_move_mount, libc::SYS_fsopen, libc::SYS_fsconfig, libc::SYS_fsmount, libc::SYS_fspick,
            libc::SYS_swapon, libc::SYS_swapoff, libc::SYS_reboot, libc::SYS_acct, libc::SYS_quotactl, libc::SYS_kcmp, libc::SYS_settimeofday, libc::SYS_clock_settime, libc::SYS_syslog,
        ]
    }
    /// A small program the kernel runs before every call.
    fn filter() -> Option<Vec<libc::sock_filter>> {
        let arch: u32 = if cfg!(target_arch = "x86_64") { 0xC000_003E } else if cfg!(target_arch = "aarch64") { 0xC000_00B7 } else { return None };
        const LOAD: u16 = 0x20;
        const EQ: u16 = 0x15;
        const GE: u16 = 0x35;
        const ANY: u16 = 0x45;
        const END: u16 = 0x06;
        const ALLOW: u32 = 0x7fff_0000;
        let no = |e: i32| 0x0005_0000 | e as u32;
        let op = |code, jt, jf, k| libc::sock_filter { code, jt, jf, k };
        // A new world of its own (user namespace and others) is the usual first step of an escape.
        let worlds = (libc::CLONE_NEWUSER | libc::CLONE_NEWNS | libc::CLONE_NEWPID | libc::CLONE_NEWNET | libc::CLONE_NEWIPC | libc::CLONE_NEWUTS | libc::CLONE_NEWCGROUP) as u32;
        let mut f = vec![op(LOAD, 0, 0, 4), op(EQ, 1, 0, arch), op(END, 0, 0, 0x8000_0000), op(LOAD, 0, 0, 0)];
        // The second set of numbers on 64 bit PCs would go around everything below.
        if cfg!(target_arch = "x86_64") { f.extend([op(GE, 0, 1, 0x4000_0000), op(END, 0, 0, no(libc::EPERM))]); }
        for c in closed() { f.extend([op(EQ, 0, 1, c as u32), op(END, 0, 0, no(libc::EPERM))]); }
        // Programs fall back to the older ways when these do not exist. What clone3 asks for cannot be seen from here.
        for c in [libc::SYS_clone3, libc::SYS_io_uring_setup] { f.extend([op(EQ, 0, 1, c as u32), op(END, 0, 0, no(libc::ENOSYS))]); }
        for c in [libc::SYS_clone, libc::SYS_unshare] {
            f.extend([op(EQ, 0, 4, c as u32), op(LOAD, 0, 0, 16), op(ANY, 0, 1, worlds), op(END, 0, 0, no(libc::EPERM)), op(END, 0, 0, ALLOW)]);
        }
        // Network and local sockets, nothing exotic.
        f.extend([op(EQ, 0, 7, libc::SYS_socket as u32), op(LOAD, 0, 0, 16)]);
        for (i, k) in [libc::AF_UNIX, libc::AF_INET, libc::AF_INET6, libc::AF_NETLINK].into_iter().enumerate() { f.push(op(EQ, 4 - i as u8, 0, k as u32)); }
        f.extend([op(END, 0, 0, no(libc::EAFNOSUPPORT)), op(END, 0, 0, ALLOW), op(END, 0, 0, ALLOW)]);
        Some(f)
    }

    /// Put the walls up in front of a program that has not started yet. Call it after `os::run_as`.
    pub fn shut(_: &S, c: &mut tokio::process::Command, room: Room) -> anyhow::Result<()> {
        let set = if level() > 0 { Some(rules(level(), &room).map_err(|e| anyhow::anyhow!("the walls around this program: {e:#}"))?) } else { None };
        let filter = filter();
        // Between fork and start only plain system calls are allowed, so everything is ready by now.
        unsafe {
            c.pre_exec(move || {
                let check = |r: i64| if r == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) };
                let none = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
                libc::setrlimit(libc::RLIMIT_CORE, &none);
                check(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) as i64)?;
                if let Some(s) = &set { check(libc::syscall(RESTRICT, s.as_raw_fd(), 0u32) as i64)?; }
                if let Some(f) = &filter {
                    let prog = libc::sock_fprog { len: f.len() as u16, filter: f.as_ptr() as *mut _ };
                    check(libc::prctl(libc::PR_SET_SECCOMP, libc::SECCOMP_MODE_FILTER, &prog as *const libc::sock_fprog, 0, 0) as i64)?;
                }
                Ok(())
            });
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn walls() {
            let d = std::env::temp_dir().join(format!("sora-jail-{}", rand::random::<u32>()));
            std::fs::create_dir_all(d.join("in")).unwrap();
            std::fs::create_dir_all(d.join("out")).unwrap();
            std::fs::write(d.join("out/secret"), "x").unwrap();
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            let sh = |line: &str| rt.block_on(async {
                let mut c = tokio::process::Command::new("/bin/sh");
                c.arg("-c").arg(line).current_dir(d.join("in"));
                let set = if level() > 0 { Some(rules(level(), &Room { own: vec![d.join("in")], look: vec![] }).unwrap()) } else { None };
                let f = filter().unwrap();
                unsafe { c.pre_exec(move || {
                    libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0);
                    if let Some(s) = &set { if libc::syscall(RESTRICT, s.as_raw_fd(), 0u32) != 0 { return Err(std::io::Error::last_os_error()) } }
                    let p = libc::sock_fprog { len: f.len() as u16, filter: f.as_ptr() as *mut _ };
                    if libc::prctl(libc::PR_SET_SECCOMP, libc::SECCOMP_MODE_FILTER, &p as *const libc::sock_fprog, 0, 0) != 0 { return Err(std::io::Error::last_os_error()) }
                    Ok(())
                }); }
                c.output().await.unwrap().status.success()
            });
            assert!(sh("echo hi > mine && cat mine && mkdir a && mv mine a/ && cat /etc/hosts /proc/cpuinfo > /dev/null"));
            assert!(!sh("unshare -U true") && !sh("unshare -m true"));
            if level() > 0 { assert!(!sh("cat ../out/secret") && !sh("ls /root") && !sh("echo x > ../out/new") && !sh("echo x > /tmp/sora-jail-test") && !sh("ln -s ../out/secret l; cat l")); }
            std::fs::remove_dir_all(d).unwrap();
        }
    }
}
