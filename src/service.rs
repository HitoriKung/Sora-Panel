//! SORA PANEL as a Windows service: it starts with the computer and needs nobody to be signed in.
//!
//!   sorapanel service install | uninstall | start | stop | status
//!
//! The service runs as "NT SERVICE\SoraPanel", an account that Windows makes for it. It has no
//! password and no rights of its own, so the installer opens only the panel's folders to it.
use anyhow::{bail, Context};
use std::{os::windows::ffi::OsStrExt, path::{Path, PathBuf}, sync::{atomic::{AtomicUsize, Ordering}, OnceLock}, time::Duration};
use windows_sys::{core::PWSTR, Win32::{Foundation::*, System::Services::*}};

const NAME: &str = "SoraPanel";
const ACCOUNT: &str = "NT SERVICE\\SoraPanel";

fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> { s.as_ref().encode_wide().chain([0]).collect() }
fn last() -> std::io::Error { std::io::Error::last_os_error() }

/// Closes a service handle when it goes out of use.
struct Handle(SC_HANDLE);
impl Drop for Handle {
    fn drop(&mut self) { unsafe { CloseServiceHandle(self.0); } }
}
fn manager(access: u32) -> anyhow::Result<Handle> {
    let h = unsafe { OpenSCManagerW(std::ptr::null(), std::ptr::null(), access) };
    if h.is_null() {
        if unsafe { GetLastError() } == ERROR_ACCESS_DENIED { bail!("this needs an administrator: right-click install-service.bat and choose \"Run as administrator\"") }
        bail!("the service manager: {}", last());
    }
    Ok(Handle(h))
}
fn open(access: u32) -> anyhow::Result<Handle> {
    let m = manager(SC_MANAGER_CONNECT)?;
    let h = unsafe { OpenServiceW(m.0, wide(NAME).as_ptr(), access) };
    if h.is_null() {
        match unsafe { GetLastError() } {
            ERROR_SERVICE_DOES_NOT_EXIST => bail!("the service is not installed"),
            ERROR_ACCESS_DENIED => bail!("this needs an administrator"),
            _ => bail!("{}", last()),
        }
    }
    Ok(Handle(h))
}
fn state(h: &Handle) -> u32 {
    unsafe {
        let mut s: SERVICE_STATUS = std::mem::zeroed();
        QueryServiceStatus(h.0, &mut s);
        s.dwCurrentState
    }
}
fn wait(h: &Handle, want: u32, secs: u64) -> bool {
    for _ in 0..secs * 4 {
        if state(h) == want { return true }
        std::thread::sleep(Duration::from_millis(250));
    }
    false
}

pub fn cli(args: &[String], config: &Path) -> anyhow::Result<()> {
    match args.first().map(|s| s.as_str()) {
        Some("run") => run(config),
        Some("install") => install(config),
        Some("uninstall") => uninstall(),
        Some("start") => start(&open(SERVICE_START | SERVICE_QUERY_STATUS)?),
        Some("stop") => stop(&open(SERVICE_STOP | SERVICE_QUERY_STATUS)?),
        Some("status") => {
            let text = match open(SERVICE_QUERY_STATUS) {
                Ok(h) => match state(&h) { SERVICE_RUNNING => "running", SERVICE_STOPPED => "stopped", _ => "starting or stopping" }.to_string(),
                Err(e) => e.to_string(),
            };
            println!("SORA PANEL service: {text}");
            Ok(())
        }
        _ => bail!("use: sorapanel service install | uninstall | start | stop | status"),
    }
}

fn icacls(path: &Path, args: &[&str]) -> anyhow::Result<()> {
    let root = std::env::var("SystemRoot").unwrap_or("C:\\Windows".into());
    let o = std::process::Command::new(format!("{root}\\System32\\icacls.exe")).arg(path).args(args).output().context("icacls")?;
    if !o.status.success() { bail!("permissions of {}: {}", path.display(), String::from_utf8_lossy(&o.stderr).trim()) }
    Ok(())
}

fn install(config: &Path) -> anyhow::Result<()> {
    let m = manager(SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE)?;
    let exe = std::env::current_exe()?;
    let cfg = crate::config::Config::load(config).context("config.toml")?;
    let config: PathBuf = crate::paths::plain(&config.canonicalize()?);
    let addr = if cfg.bind == "0.0.0.0" { "127.0.0.1" } else { &cfg.bind };
    if std::net::TcpStream::connect((addr, cfg.panel_port)).is_ok() {
        bail!("SORA PANEL is already running, or another program uses port {}. Close it first, then install the service", cfg.panel_port);
    }
    let command = format!("\"{}\" service run --config \"{}\"", exe.display(), config.display());
    let h = unsafe {
        CreateServiceW(m.0, wide(NAME).as_ptr(), wide("SORA PANEL").as_ptr(), SERVICE_ALL_ACCESS, SERVICE_WIN32_OWN_PROCESS, SERVICE_AUTO_START, SERVICE_ERROR_NORMAL,
            wide(&command).as_ptr(), std::ptr::null(), std::ptr::null_mut(), std::ptr::null(), wide(ACCOUNT).as_ptr(), std::ptr::null())
    };
    if h.is_null() {
        if unsafe { GetLastError() } == ERROR_SERVICE_EXISTS { bail!("the service is already installed") }
        bail!("the service could not be created: {}", last());
    }
    let h = Handle(h);
    let finish = || -> anyhow::Result<()> {
        unsafe {
            let mut text = wide("Web hosting control panel with web, FTP, DNS and mail servers.");
            let d = SERVICE_DESCRIPTIONW { lpDescription: text.as_mut_ptr() };
            ChangeServiceConfig2W(h.0, SERVICE_CONFIG_DESCRIPTION, &d as *const _ as *const _);
            // Start again by itself after a failure.
            let mut acts = [5_000, 30_000, 60_000].map(|d| SC_ACTION { Type: SC_ACTION_RESTART, Delay: d });
            let f = SERVICE_FAILURE_ACTIONSW { dwResetPeriod: 86_400, lpRebootMsg: std::ptr::null_mut(), lpCommand: std::ptr::null_mut(), cActions: 3, lpsaActions: acts.as_mut_ptr() };
            if ChangeServiceConfig2W(h.0, SERVICE_CONFIG_FAILURE_ACTIONS, &f as *const _ as *const _) == 0 { bail!("restart settings: {}", last()) }
            let flag = SERVICE_FAILURE_ACTIONS_FLAG { fFailureActionsOnNonCrashFailures: 1 };
            ChangeServiceConfig2W(h.0, SERVICE_CONFIG_FAILURE_ACTIONS_FLAG, &flag as *const _ as *const _);
        }
        println!("Setting folder permissions ...");
        icacls(&exe, &["/grant", &format!("{ACCOUNT}:(RX)"), "/Q"])?;
        icacls(&config, &["/grant", &format!("{ACCOUNT}:(R)"), "/Q"])?;
        // Data holds every customer's files and the key to all stored passwords: nobody else gets in.
        // S-1-5-18 is SYSTEM and S-1-5-32-544 the administrators, in any language of Windows.
        let me = format!("{}\\{}:(OI)(CI)M", std::env::var("USERDOMAIN").unwrap_or(".".into()), std::env::var("USERNAME").unwrap_or_default());
        let mine = format!("{ACCOUNT}:(OI)(CI)M");
        icacls(&cfg.data_dir, &["/inheritance:r", "/grant:r", "*S-1-5-18:(OI)(CI)F", "*S-1-5-32-544:(OI)(CI)F", &mine, &me, "/Q"])?;
        start(&h)
    };
    if let Err(e) = finish() {
        unsafe { DeleteService(h.0); }
        return Err(e.context("the service was not installed"));
    }
    println!("\nSORA PANEL now starts with Windows.\nOpen {}://localhost:{}\nLog: {}", if cfg.panel_tls { "https" } else { "http" }, cfg.panel_port, cfg.logs().join("panel.log").display());
    Ok(())
}
fn start(h: &Handle) -> anyhow::Result<()> {
    if unsafe { StartServiceW(h.0, 0, std::ptr::null()) } == 0 && unsafe { GetLastError() } != ERROR_SERVICE_ALREADY_RUNNING { bail!("the service did not start: {}", last()) }
    // Running is reported at once; a problem such as a busy port shows a moment later.
    if !wait(h, SERVICE_RUNNING, 20) { bail!("the service did not start. The reason is in data\\logs\\panel.log") }
    std::thread::sleep(Duration::from_secs(3));
    if state(h) != SERVICE_RUNNING { bail!("the service stopped again. The reason is in data\\logs\\panel.log") }
    println!("The service is running.");
    Ok(())
}
fn stop(h: &Handle) -> anyhow::Result<()> {
    if state(h) == SERVICE_STOPPED { return Ok(()) }
    unsafe {
        let mut s: SERVICE_STATUS = std::mem::zeroed();
        ControlService(h.0, SERVICE_CONTROL_STOP, &mut s);
    }
    if !wait(h, SERVICE_STOPPED, 60) { bail!("the service is still stopping") }
    println!("The service has stopped.");
    Ok(())
}
fn uninstall() -> anyhow::Result<()> {
    let h = open(SERVICE_STOP | SERVICE_QUERY_STATUS | 0x0001_0000)?; // 0x10000 = DELETE
    stop(&h)?;
    if unsafe { DeleteService(h.0) } == 0 { bail!("{}", last()) }
    println!("The service was removed. Your data was not touched.");
    Ok(())
}

// ---- Inside the service ----
static CONFIG: OnceLock<PathBuf> = OnceLock::new();
static STOP: tokio::sync::Notify = tokio::sync::Notify::const_new();
static STATUS: AtomicUsize = AtomicUsize::new(0);

fn report(state: u32, code: u32) {
    let s = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS, dwCurrentState: state,
        dwControlsAccepted: if state == SERVICE_RUNNING { SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN } else { 0 },
        dwWin32ExitCode: if code == 0 { NO_ERROR } else { ERROR_SERVICE_SPECIFIC_ERROR }, dwServiceSpecificExitCode: code,
        dwCheckPoint: 0, dwWaitHint: if state == SERVICE_RUNNING || state == SERVICE_STOPPED { 0 } else { 60_000 },
    };
    unsafe { SetServiceStatus(STATUS.load(Ordering::SeqCst) as _, &s); }
}
unsafe extern "system" fn control(code: u32, _: u32, _: *mut std::ffi::c_void, _: *mut std::ffi::c_void) -> u32 {
    match code {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            report(SERVICE_STOP_PENDING, 0);
            STOP.notify_one();
            NO_ERROR
        }
        SERVICE_CONTROL_INTERROGATE => NO_ERROR,
        _ => ERROR_CALL_NOT_IMPLEMENTED,
    }
}
unsafe extern "system" fn body(_: u32, _: *mut PWSTR) {
    let h = RegisterServiceCtrlHandlerExW(wide(NAME).as_ptr(), Some(control), std::ptr::null());
    if h.is_null() { return }
    STATUS.store(h as usize, Ordering::SeqCst);
    report(SERVICE_RUNNING, 0);
    let r = crate::serve(CONFIG.get().unwrap(), true, STOP.notified());
    if let Err(e) = &r { tracing::error!("{e:#}") }
    report(SERVICE_STOPPED, r.is_err() as u32);
}
fn run(config: &Path) -> anyhow::Result<()> {
    let _ = CONFIG.set(config.to_path_buf());
    let mut name = wide(NAME);
    let table = [SERVICE_TABLE_ENTRYW { lpServiceName: name.as_mut_ptr(), lpServiceProc: Some(body) }, SERVICE_TABLE_ENTRYW { lpServiceName: std::ptr::null_mut(), lpServiceProc: None }];
    if unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) } == 0 { bail!("Windows starts this command by itself. Use: sorapanel service start") }
    Ok(())
}
