//! One client connection of the mail and FTP servers: lines in and out, with TLS from the start or later.
use crate::state::S;
use anyhow::{bail, Context};
use std::{collections::HashMap, net::{IpAddr, SocketAddr}, sync::{Arc, Mutex}, time::Duration};
use tokio::{io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader}, net::{TcpListener, TcpStream}, task::JoinHandle};
use tokio_rustls::TlsAcceptor;

pub trait Duplex: AsyncRead + AsyncWrite + Send + Sync + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Sync + Unpin> Duplex for T {}

const IDLE: Duration = Duration::from_secs(300);
/// Connections one address may hold open at each server.
const PER_IP: usize = 30;

pub struct Wire {
    io: Option<BufReader<Box<dyn Duplex>>>,
    acceptor: TlsAcceptor,
    pub tls: bool,
    pub peer: IpAddr,
    pub local: IpAddr,
    /// Wait this long for the next line.
    pub idle: Duration,
}

impl Wire {
    /// Passwords travel only inside TLS, unless the client is this computer or the administrator allows it.
    pub fn may_sign_in(&self, app: &S) -> bool {
        self.tls || self.peer.is_loopback() || app.db.setting("plain_login") == "1"
    }
    fn io(&mut self) -> anyhow::Result<&mut BufReader<Box<dyn Duplex>>> { self.io.as_mut().context("closed") }
    pub async fn line(&mut self, max: usize) -> anyhow::Result<Vec<u8>> {
        let idle = self.idle;
        line(self.io()?, max, idle).await
    }
    pub async fn text(&mut self, max: usize) -> anyhow::Result<String> {
        Ok(String::from_utf8_lossy(&self.line(max).await?).trim_end_matches(['\r', '\n']).to_string())
    }
    pub async fn exact(&mut self, n: usize) -> anyhow::Result<Vec<u8>> {
        let mut v = vec![];
        let idle = self.idle;
        let io = self.io()?;
        while v.len() < n {
            let want = (n - v.len()).min(64 * 1024) as u64;
            if tokio::time::timeout(idle, (&mut *io).take(want).read_to_end(&mut v)).await?? == 0 { bail!("closed") }
        }
        Ok(v)
    }
    /// True when the client has sent something that was not read yet.
    pub async fn waiting(&mut self, wait: Duration) -> anyhow::Result<bool> {
        match tokio::time::timeout(wait, self.io()?.fill_buf()).await {
            Err(_) => Ok(false),
            Ok(Ok(b)) if !b.is_empty() => Ok(true),
            _ => bail!("closed"),
        }
    }
    pub async fn send(&mut self, b: &[u8]) -> anyhow::Result<()> {
        let io = self.io()?;
        tokio::time::timeout(IDLE, async { io.write_all(b).await?; io.flush().await }).await??;
        Ok(())
    }
    pub async fn say(&mut self, s: impl std::fmt::Display) -> anyhow::Result<()> { self.send(format!("{s}\r\n").as_bytes()).await }
    /// Switch to TLS. Commands sent ahead of the handshake are an attack, so they end the connection.
    pub async fn start_tls(&mut self) -> anyhow::Result<()> {
        let old = self.io.take().context("closed")?;
        if !old.buffer().is_empty() { bail!("data before TLS") }
        let s = tokio::time::timeout(Duration::from_secs(15), self.acceptor.accept(old.into_inner())).await??;
        self.io = Some(BufReader::new(Box::new(s)));
        self.tls = true;
        Ok(())
    }
    /// The data connection of an FTP transfer.
    pub async fn data(&self, sock: TcpStream, private: bool) -> anyhow::Result<Box<dyn Duplex>> {
        if !private { return Ok(Box::new(sock)) }
        Ok(Box::new(tokio::time::timeout(Duration::from_secs(15), self.acceptor.accept(sock)).await??))
    }
}

async fn line<R: AsyncBufRead + Unpin>(r: &mut R, max: usize, idle: Duration) -> anyhow::Result<Vec<u8>> {
    let mut v = vec![];
    let n = tokio::time::timeout(idle, r.take(max as u64).read_until(b'\n', &mut v)).await??;
    if n == 0 || !v.ends_with(b"\n") { bail!("closed or line too long") }
    Ok(v)
}

/// Counts open connections per address.
struct Seat(Arc<Mutex<HashMap<IpAddr, usize>>>, IpAddr);
impl Drop for Seat {
    fn drop(&mut self) {
        let mut m = self.0.lock().unwrap();
        if let Some(n) = m.get_mut(&self.1) { *n -= 1; if *n == 0 { m.remove(&self.1); } }
    }
}

/// Listen on (port, TLS from the first byte) pairs. Port 0 is skipped.
pub async fn listen<F, Fut>(app: &S, ports: &[(u16, bool)], f: F) -> anyhow::Result<Vec<JoinHandle<()>>>
where
    F: Fn(S, Wire, u16) -> Fut + Clone + Send + 'static,
    Fut: std::future::Future<Output = anyhow::Result<()>> + Send + 'static,
{
    let mut sockets = vec![];
    for (port, tls) in ports.iter().filter(|p| p.0 != 0) {
        let l = TcpListener::bind((app.cfg.bind.as_str(), *port)).await.map_err(|e| anyhow::anyhow!("port {port}: {e}"))?;
        sockets.push((l, *port, *tls));
    }
    let acceptor = super::tls::plain_acceptor(app)?;
    let limit = Arc::new(tokio::sync::Semaphore::new(1000));
    let seats: Arc<Mutex<HashMap<IpAddr, usize>>> = Default::default();
    Ok(sockets.into_iter().map(|(l, port, tls)| {
        let (app, acceptor, limit, seats, f) = (app.clone(), acceptor.clone(), limit.clone(), seats.clone(), f.clone());
        tokio::spawn(async move {
            loop {
                let (s, peer): (TcpStream, SocketAddr) = match l.accept().await {
                    Ok(x) => x,
                    Err(_) => { tokio::time::sleep(Duration::from_millis(50)).await; continue }
                };
                if app.is_denied(peer.ip()) || !super::guard::knock(&app, peer.ip()) { continue }
                let ip = peer.ip().to_canonical();
                let who = super::guard::net(ip);
                let Ok(permit) = limit.clone().try_acquire_owned() else { continue };
                {
                    let mut m = seats.lock().unwrap();
                    let n = m.entry(who).or_insert(0);
                    if *n >= PER_IP { continue }
                    *n += 1;
                }
                let seat = Seat(seats.clone(), who);
                let _ = s.set_nodelay(true);
                let local = s.local_addr().map(|a| a.ip().to_canonical()).unwrap_or(ip);
                let mut w = Wire { io: Some(BufReader::new(Box::new(s))), acceptor: acceptor.clone(), tls: false, peer: ip, local, idle: IDLE };
                let (app, f) = (app.clone(), f.clone());
                tokio::spawn(async move {
                    let _keep = (permit, seat);
                    if tls && w.start_tls().await.is_err() { return }
                    let _ = f(app, w, port).await;
                });
            }
        })
    }).collect())
}
