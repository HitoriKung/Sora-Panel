//! Minimal streaming FastCGI client for php-cgi.
use super::php::Lease;
use anyhow::{bail, Context};
use axum::body::Body;
use bytes::{Bytes, BytesMut};
use futures_util::StreamExt;
use std::time::Duration;
use tokio::{io::{AsyncRead, AsyncReadExt, AsyncWriteExt}, sync::{mpsc, oneshot}};

const IDLE: Duration = Duration::from_secs(300);

pub struct Head { pub status: u16, pub headers: Vec<(String, String)> }

fn record(kind: u8, data: &[u8], out: &mut BytesMut) {
    out.extend_from_slice(&[1, kind, 0, 1, (data.len() >> 8) as u8, data.len() as u8, 0, 0]);
    out.extend_from_slice(data);
}
fn stream(kind: u8, data: &[u8], out: &mut BytesMut) { for c in data.chunks(65528) { record(kind, c, out) } }

pub fn encode_params(p: &[(String, String)]) -> Vec<u8> {
    let mut v = vec![];
    let len = |n: usize, v: &mut Vec<u8>| if n < 128 { v.push(n as u8) } else { v.extend_from_slice(&(n as u32 | 0x8000_0000).to_be_bytes()) };
    for (k, x) in p {
        len(k.len(), &mut v);
        len(x.len(), &mut v);
        v.extend_from_slice(k.as_bytes());
        v.extend_from_slice(x.as_bytes());
    }
    v
}

pub fn parse_head(raw: &[u8]) -> Head {
    let mut h = Head { status: 0, headers: vec![] };
    for l in String::from_utf8_lossy(raw).lines() {
        let Some((k, v)) = l.split_once(':') else { continue };
        let (k, v) = (k.trim(), v.trim());
        if k.eq_ignore_ascii_case("status") { h.status = v.split(' ').next().and_then(|s| s.parse().ok()).unwrap_or(200) } else { h.headers.push((k.into(), v.into())) }
    }
    if h.status == 0 { h.status = if h.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("location")) { 302 } else { 200 } }
    h
}
/// End of the CGI header block: (length of the headers, where the body starts).
fn find_head(b: &[u8]) -> Option<(usize, usize)> {
    for i in 0..b.len() {
        if b[i..].starts_with(b"\r\n\r\n") { return Some((i, i + 4)) }
        if b[i..].starts_with(b"\n\n") { return Some((i, i + 2)) }
    }
    None
}

async fn read_record(r: &mut (impl AsyncRead + Unpin)) -> anyhow::Result<(u8, Vec<u8>)> {
    let mut h = [0u8; 8];
    r.read_exact(&mut h).await?;
    let len = u16::from_be_bytes([h[4], h[5]]) as usize;
    let mut d = vec![0u8; len + h[6] as usize];
    r.read_exact(&mut d).await?;
    d.truncate(len);
    Ok((h[1], d))
}

type Out = mpsc::Receiver<Result<Bytes, std::io::Error>>;

pub async fn request(lease: Lease, params: Vec<(String, String)>, body: Body, errlog: std::path::PathBuf) -> anyhow::Result<(Head, Out)> {
    let sock = lease.connect().await.context("PHP worker is not reachable")?;
    let (mut r, mut w) = sock.into_split();
    let mut first = BytesMut::new();
    record(1, &[0, 1, 0, 0, 0, 0, 0, 0], &mut first);
    stream(4, &encode_params(&params), &mut first);
    record(4, &[], &mut first);
    w.write_all(&first).await?;
    let writer = tokio::spawn(async move {
        let mut s = body.into_data_stream();
        while let Some(c) = s.next().await {
            // a client that went away mid-upload: close the socket so PHP gives up too
            let Ok(c) = c else { return None };
            let mut b = BytesMut::with_capacity(c.len() + 16);
            stream(5, &c, &mut b);
            w.write_all(&b).await.ok()?;
        }
        let mut b = BytesMut::new();
        record(5, &[], &mut b);
        w.write_all(&b).await.ok()?;
        Some(w) // keep the write half open until the response is complete
    });
    let (htx, hrx) = oneshot::channel();
    let (tx, rx) = mpsc::channel(16);
    tokio::spawn(async move {
        let mut htx = Some(htx);
        let mut buf = BytesMut::new();
        let r: anyhow::Result<()> = async {
            loop {
                let (kind, data) = tokio::time::timeout(IDLE, read_record(&mut r)).await.context("PHP took too long")??;
                match kind {
                    6 if htx.is_some() => {
                        buf.extend_from_slice(&data);
                        if let Some((h, b)) = find_head(&buf) {
                            let _ = htx.take().unwrap().send(parse_head(&buf[..h]));
                            let rest = buf.split_off(b).freeze();
                            if !rest.is_empty() && tx.send(Ok(rest)).await.is_err() { bail!("client left") }
                        } else if buf.len() > 256 * 1024 { bail!("PHP sent oversized headers") }
                    }
                    6 => if !data.is_empty() && tx.send(Ok(data.into())).await.is_err() { bail!("client left") },
                    7 if cfg!(unix) && !data.is_empty() => super::web::append(&errlog, &[format!("[{}] ", chrono::Local::now().format("%F %T")).as_bytes(), &data].concat()),
                    7 => super::web::append(&errlog, &data),
                    3 => return Ok(()),
                    _ => {}
                }
            }
        }.await;
        match r {
            Ok(()) => { writer.abort(); lease.done() }
            Err(e) => {
                writer.abort();
                if htx.is_none() { let _ = tx.send(Err(std::io::Error::other(e.to_string()))).await; }
            }
        }
    });
    Ok((hrx.await.context("PHP closed the connection without an answer")?, rx))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn params_encoding() {
        let v = encode_params(&[("A".into(), "x".repeat(200))]);
        assert_eq!(&v[..6], &[1, 0x80, 0, 0, 200, b'A']);
        assert_eq!(v.len(), 206);
    }
    #[test]
    fn heads() {
        let h = parse_head(b"Status: 404 Not Found\r\nContent-type: text/html");
        assert_eq!((h.status, h.headers.len()), (404, 1));
        assert_eq!(parse_head(b"Location: /x").status, 302);
        assert_eq!(find_head(b"a: b\r\n\r\nbody"), Some((4, 8)));
    }
}
