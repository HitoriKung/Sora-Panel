//! FTP server with per-account jails. Passive mode only, with TLS on request (explicit FTPS).
use crate::{db::J, os, paths, secret, state::S};
use super::{guard, wire::{self, Duplex, Wire}};
use std::{net::IpAddr, path::PathBuf, time::Duration};
use tokio::{io::{AsyncReadExt, AsyncWriteExt}, net::TcpListener, task::JoinHandle};

const IDLE: Duration = Duration::from_secs(300);

pub async fn start(app: &S) -> anyhow::Result<Vec<JoinHandle<()>>> {
    wire::listen(app, &[(app.cfg.ftp_port, false)], |app, w, _| session(app, w)).await
}

struct Login {
    uid: i64,
    root: PathBuf,
}

/// Join a client path to the current folder, resolving ".." without ever leaving "/".
pub fn resolve(cwd: &str, arg: &str) -> String {
    let full = if arg.starts_with('/') { arg.to_string() } else { format!("{cwd}/{arg}") };
    let mut v: Vec<&str> = vec![];
    for p in full.split(['/', '\\']) {
        match p {
            "" | "." => {}
            ".." => {
                v.pop();
            }
            p => v.push(p),
        }
    }
    format!("/{}", v.join("/"))
}

async fn login(app: &S, user: &str, pass: &str, ip: IpAddr) -> Option<Login> {
    let key = format!("ftp:{}:{}", guard::net(ip), user.to_lowercase());
    if app.throttled(&key) {
        return None;
    }
    let r = app.db.row("SELECT f.*,u.username AS owner FROM ftp_accounts f JOIN users u ON u.id=f.user_id WHERE f.username=?", [user]).ok().flatten();
    let hash = r.as_ref().map(|r| r.s("password")).unwrap_or_else(secret::dummy_hash);
    let good = secret::verify_async(pass.into(), hash).await;
    match r.filter(|_| good) {
        Some(r) if app.account_active(r.i("user_id")) => {
            app.cleared(&key);
            let root = os::by(r.i("user_id"), || paths::existing(&app.cfg.home(&r.s("owner")), &r.s("path"))).ok()?;
            Some(Login { uid: r.i("user_id"), root })
        }
        _ => {
            app.failed(&key);
            guard::wrong(app, &ip.to_string());
            None
        }
    }
}

async fn session(app: S, mut w: Wire) -> anyhow::Result<()> {
    let (local, peer) = (w.local, w.peer);
    let mut private = false;
    w.idle = Duration::from_secs(60);
    let (mut user, mut auth): (String, Option<Login>) = (String::new(), None);
    let (mut cwd, mut pasv, mut rest, mut from): (String, Option<TcpListener>, u64, Option<PathBuf>) = ("/".into(), None, 0, None);
    macro_rules! say { ($($a:tt)*) => { w.say(format!($($a)*)).await? } }
    say!("220 FTP server ready");
    loop {
        let line = w.text(4096).await?;
        let (cmd, arg) = line.split_once(' ').unwrap_or((&line, ""));
        let cmd = cmd.to_uppercase();
        match cmd.as_str() {
            "AUTH" if !w.tls && matches!(arg.trim().to_uppercase().as_str(), "TLS" | "TLS-C" | "SSL") => {
                say!("234 Starting TLS");
                w.start_tls().await?;
                auth = None;
                continue;
            }
            "AUTH" => {
                say!("504 Only AUTH TLS is supported");
                continue;
            }
            "PBSZ" if w.tls => {
                say!("200 PBSZ=0");
                continue;
            }
            "PROT" if w.tls => {
                match arg.trim().to_uppercase().as_str() {
                    "P" => { private = true; say!("200 Data connections are encrypted") }
                    "C" => { private = false; say!("200 Data connections are not encrypted") }
                    _ => say!("504 Use PROT P"),
                }
                continue;
            }
            "USER" | "PASS" if !w.may_sign_in(&app) => {
                say!("530 Encryption is required. Choose FTP over TLS (explicit) in your FTP program");
                continue;
            }
            "USER" => {
                user = arg.trim().into();
                auth = None;
                say!("331 Password required");
                continue;
            }
            "PASS" => {
                auth = login(&app, &user, arg, peer).await;
                cwd = "/".into();
                if auth.is_some() {
                    w.idle = IDLE;
                    say!("230 Signed in")
                } else {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    say!("530 Sign in failed")
                }
                continue;
            }
            "QUIT" => {
                say!("221 Goodbye");
                return Ok(());
            }
            "SYST" => {
                say!("215 UNIX Type: L8");
                continue;
            }
            "FEAT" => {
                say!("211-Features:\r\n UTF8\r\n AUTH TLS\r\n PBSZ\r\n PROT\r\n EPSV\r\n PASV\r\n SIZE\r\n MDTM\r\n MLSD\r\n REST STREAM\r\n211 End");
                continue;
            }
            "NOOP" | "OPTS" | "TYPE" | "MODE" | "STRU" | "ALLO" | "CLNT" => {
                say!("200 OK");
                continue;
            }
            _ => {}
        }
        let Some(a) = &auth else {
            say!("530 Please sign in");
            continue;
        };
        if !app.account_active(a.uid) {
            say!("421 This account is suspended");
            return Ok(());
        }
        // Some clients send "LIST -la"
        let target = if matches!(cmd.as_str(), "LIST" | "NLST") && arg.starts_with('-') { "" } else { arg };
        let path = resolve(&cwd, target);
        // Everything that touches files happens inside os::by, with the rights of the account.
        let get = || paths::existing(&a.root, &path);
        let put = || paths::target(&a.root, &path);
        macro_rules! by { ($e:expr) => { os::by(a.uid, || $e) } }
        match cmd.as_str() {
            "PWD" | "XPWD" => say!("257 \"{}\"", cwd.replace('"', "\"\"")),
            "CWD" | "XCWD" | "CDUP" => {
                let p = if cmd == "CDUP" { resolve(&cwd, "..") } else { path.clone() };
                if by!(paths::existing(&a.root, &p).map(|x| x.is_dir()).unwrap_or(false)) {
                    cwd = p;
                    say!("250 OK")
                } else {
                    say!("550 No such folder")
                }
            }
            "PASV" | "EPSV" => {
                pasv = None;
                for p in app.cfg.ftp_passive_from..=app.cfg.ftp_passive_to {
                    if let Ok(l) = TcpListener::bind((app.cfg.bind.as_str(), p)).await {
                        pasv = Some(l);
                        break;
                    }
                }
                match &pasv {
                    None => say!("425 No free data port"),
                    Some(l) => {
                        let p = l.local_addr()?.port();
                        if cmd == "EPSV" {
                            say!("229 Entering Extended Passive Mode (|||{p}|)")
                        } else {
                            // Behind NAT the public address from the settings is advertised.
                            let public = app.db.setting("server_ip").parse::<IpAddr>().ok().filter(|_| !peer.is_loopback());
                            match public.unwrap_or(local) {
                                IpAddr::V4(v) => {
                                    let o = v.octets();
                                    say!("227 Entering Passive Mode ({},{},{},{},{},{})", o[0], o[1], o[2], o[3], p >> 8, p & 255)
                                }
                                _ => say!("425 Use EPSV"),
                            }
                        }
                    }
                }
            }
            "PORT" | "EPRT" => say!("502 Use passive mode"),
            "REST" => {
                rest = arg.trim().parse().unwrap_or(0);
                say!("350 Restarting at {rest}")
            }
            "SIZE" => match by!(get().ok().and_then(|p| std::fs::metadata(p).ok()).filter(|m| m.is_file())) {
                Some(m) => say!("213 {}", m.len()),
                None => say!("550 Not a file"),
            },
            "MDTM" => match by!(get().ok().and_then(|p| std::fs::metadata(p).ok()).and_then(|m| m.modified().ok())) {
                Some(t) => say!("213 {}", chrono::DateTime::<chrono::Utc>::from(t).format("%Y%m%d%H%M%S")),
                None => say!("550 Not found"),
            },
            "MKD" | "XMKD" => match by!(put().map(std::fs::create_dir)) {
                Ok(Ok(_)) => say!("257 \"{path}\" created"),
                _ => say!("550 Could not create the folder"),
            },
            "RMD" | "XRMD" => match by!(get().ok().filter(|_| path != "/").map(std::fs::remove_dir)) {
                Some(Ok(_)) => say!("250 Removed"),
                _ => say!("550 Could not remove the folder; it must be empty"),
            },
            "DELE" => match by!(get().map(std::fs::remove_file)) {
                Ok(Ok(_)) => say!("250 Deleted"),
                _ => say!("550 Could not delete the file"),
            },
            "RNFR" => match by!(get().ok().filter(|_| path != "/")) {
                Some(p) => {
                    from = Some(p);
                    say!("350 Ready for the new name")
                }
                None => say!("550 Not found"),
            },
            "RNTO" => {
                let from = from.take();
                match by!(matches!((from, put()), (Some(f), Ok(t)) if !t.exists() && std::fs::rename(&f, &t).is_ok())) {
                    true => say!("250 Renamed"),
                    false => say!("550 Could not rename"),
                }
            }
            "LIST" | "NLST" | "MLSD" | "RETR" | "STOR" | "APPE" => {
                let offset = std::mem::take(&mut rest);
                let Some(l) = pasv.take() else {
                    say!("425 Use PASV first");
                    continue;
                };
                enum Job {
                    Send(Vec<u8>),
                    Read(tokio::fs::File),
                    Write(tokio::fs::File),
                }
                let open = || -> Result<Job, String> {
                    use std::io::{Seek, SeekFrom};
                    Ok(match cmd.as_str() {
                        "RETR" => {
                            let p = get().ok().filter(|p| p.is_file()).ok_or("No such file")?;
                            let mut f = std::fs::File::open(p).map_err(|e| e.to_string())?;
                            f.seek(SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
                            Job::Read(f.into())
                        }
                        "STOR" | "APPE" => {
                            let p = put().ok().filter(|p| !p.is_dir() && p.parent().map(|d| d.is_dir()).unwrap_or(false)).ok_or("The folder does not exist")?;
                            let mut f = std::fs::OpenOptions::new().create(true).write(true).truncate(cmd == "STOR" && offset == 0).open(p).map_err(|e| e.to_string())?;
                            f.seek(if cmd == "APPE" { SeekFrom::End(0) } else { SeekFrom::Start(offset) }).map_err(|e| e.to_string())?;
                            Job::Write(f.into())
                        }
                        _ => Job::Send(list(&get().map_err(|_| "No such folder")?, &cmd).into_bytes()),
                    })
                };
                let job = by!(open());
                let job = match job {
                    Ok(j) => j,
                    Err(e) => {
                        say!("550 {e}");
                        continue;
                    }
                };
                say!("150 Opening data connection");
                // Only the client of this session may use the data port.
                let conn = tokio::time::timeout(Duration::from_secs(20), async {
                    loop {
                        let (s, p) = l.accept().await?;
                        if p.ip().to_canonical() == peer {
                            return Ok::<_, std::io::Error>(s);
                        }
                    }
                })
                .await;
                let Ok(Ok(data)) = conn else {
                    say!("425 No data connection");
                    continue;
                };
                let Ok(mut data) = w.data(data, private).await else {
                    say!("522 The data connection could not be encrypted");
                    continue;
                };
                let res: Result<(), String> = match job {
                    Job::Send(b) => data.write_all(&b).await.map_err(|e| e.to_string()),
                    Job::Read(mut f) => tokio::io::copy(&mut f, &mut data).await.map(|_| ()).map_err(|e| e.to_string()),
                    Job::Write(mut f) => { let r = receive(&app, a.uid, &mut data, &mut f).await; super::scan::mark(a.uid); r }
                };
                let _ = data.shutdown().await;
                match res {
                    Ok(_) => say!("226 Transfer complete"),
                    Err(e) => say!("552 {e}"),
                }
            }
            _ => say!("502 Not supported"),
        }
    }
}

async fn receive(app: &S, uid: i64, data: &mut Box<dyn Duplex>, f: &mut tokio::fs::File) -> Result<(), String> {
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = tokio::time::timeout(IDLE, data.read(&mut buf)).await.map_err(|_| "Timed out")?.map_err(|e| e.to_string())?;
        if n == 0 {
            return f.flush().await.map_err(|e| e.to_string());
        }
        if app.room(uid) < n as u64 {
            return Err("Disk quota exceeded".into());
        }
        f.write_all(&buf[..n]).await.map_err(|e| e.to_string())?;
        app.add_usage(uid, n as u64);
    }
}

fn list(p: &std::path::Path, cmd: &str) -> String {
    let mut out = String::new();
    let entries: Vec<_> = if p.is_file() { vec![p.to_path_buf()] } else { std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).collect() };
    for e in entries {
        let (Ok(m), Some(n)) = (std::fs::metadata(&e), e.file_name()) else { continue };
        let n = n.to_string_lossy();
        let t: chrono::DateTime<chrono::Utc> = m.modified().unwrap_or(std::time::UNIX_EPOCH).into();
        out += &match cmd {
            "NLST" => format!("{n}\r\n"),
            "MLSD" => format!("type={};size={};modify={}; {n}\r\n", if m.is_dir() { "dir" } else { "file" }, m.len(), t.format("%Y%m%d%H%M%S")),
            _ => {
                let recent = (chrono::Utc::now() - t).num_days() < 180;
                let when = if recent { t.format("%b %e %H:%M") } else { t.format("%b %e  %Y") };
                format!("{} 1 ftp ftp {:>12} {when} {n}\r\n", if m.is_dir() { "drwxr-xr-x" } else { "-rw-r--r--" }, m.len())
            }
        };
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn jail() {
        use super::resolve;
        assert_eq!(resolve("/a/b", "../c"), "/a/c");
        assert_eq!(resolve("/a", "../../../x"), "/x");
        assert_eq!(resolve("/", "..\\..\\x"), "/x");
        assert_eq!(resolve("/a", "/b/./c"), "/b/c");
    }
}
