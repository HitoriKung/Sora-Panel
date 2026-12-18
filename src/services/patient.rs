//! Time limits for visitors who are slow on purpose. Without them a handful of connections that send
//! one byte now and then would hold every place a website has.
use axum::body::Body;
use futures_util::StreamExt;
use std::{future::Future, pin::Pin, sync::{atomic::{AtomicBool, Ordering}, Arc}, task::{Context, Poll}, time::Duration};
use tokio::{io::{AsyncRead, AsyncWrite, ReadBuf}, time::{Instant, Sleep}};

/// Until the first request has arrived.
const FIRST: Duration = Duration::from_secs(20);
/// Nothing moving in either direction, also for programs that keep a line open.
const QUIET: Duration = Duration::from_secs(900);
/// The visitor takes nothing of an answer that is ready.
const STUCK: Duration = Duration::from_secs(90);
/// The next piece of an upload.
const PIECE: Duration = Duration::from_secs(30);
/// An upload that keeps the server waiting this long in total has to bring `PACE` bytes a second.
const GRACE: Duration = Duration::from_secs(40);
const PACE: u64 = 1024;

pub struct Patient<T> { io: T, asked: Arc<AtomicBool>, born: Instant, moved: Instant, read: Pin<Box<Sleep>>, write: Option<Pin<Box<Sleep>>> }
impl<T> Patient<T> {
    /// `asked` becomes true with the first whole request.
    pub fn new(io: T, asked: Arc<AtomicBool>) -> Self {
        let now = Instant::now();
        Patient { io, asked, born: now, moved: now, read: Box::pin(tokio::time::sleep_until(now + FIRST)), write: None }
    }
    fn late(&mut self, cx: &mut Context<'_>) -> bool {
        while self.read.as_mut().poll(cx).is_ready() {
            let end = if self.asked.load(Ordering::Relaxed) { self.moved + QUIET } else { self.born + FIRST };
            if end <= Instant::now() { return true }
            self.read.as_mut().reset(end);
        }
        false
    }
    fn stuck(&mut self, cx: &mut Context<'_>) -> bool {
        self.write.get_or_insert_with(|| Box::pin(tokio::time::sleep(STUCK))).as_mut().poll(cx).is_ready()
    }
    fn went(&mut self) { self.moved = Instant::now(); self.write = None; }
}
fn slow<T>() -> Poll<std::io::Result<T>> { Poll::Ready(Err(std::io::ErrorKind::TimedOut.into())) }

impl<T: AsyncRead + Unpin> AsyncRead for Patient<T> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        let me = &mut *self;
        match Pin::new(&mut me.io).poll_read(cx, buf) {
            Poll::Pending => if me.late(cx) { slow() } else { Poll::Pending },
            r => { me.moved = Instant::now(); r }
        }
    }
}
impl<T: AsyncWrite + Unpin> AsyncWrite for Patient<T> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, b: &[u8]) -> Poll<std::io::Result<usize>> {
        let me = &mut *self;
        match Pin::new(&mut me.io).poll_write(cx, b) { Poll::Pending => if me.stuck(cx) { slow() } else { Poll::Pending }, r => { me.went(); r } }
    }
    fn poll_write_vectored(mut self: Pin<&mut Self>, cx: &mut Context<'_>, b: &[std::io::IoSlice<'_>]) -> Poll<std::io::Result<usize>> {
        let me = &mut *self;
        match Pin::new(&mut me.io).poll_write_vectored(cx, b) { Poll::Pending => if me.stuck(cx) { slow() } else { Poll::Pending }, r => { me.went(); r } }
    }
    fn is_write_vectored(&self) -> bool { self.io.is_write_vectored() }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        let me = &mut *self;
        match Pin::new(&mut me.io).poll_flush(cx) { Poll::Pending => if me.stuck(cx) { slow() } else { Poll::Pending }, r => r }
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        let me = &mut *self;
        match Pin::new(&mut me.io).poll_shutdown(cx) { Poll::Pending => if me.stuck(cx) { slow() } else { Poll::Pending }, r => r }
    }
}

/// An upload that ends with an error when it trickles in. Only time spent waiting for the visitor counts.
pub fn body(b: Body) -> Body { paced(b, PIECE, GRACE) }
fn paced(b: Body, piece: Duration, grace: Duration) -> Body {
    if hyper::body::Body::is_end_stream(&b) { return b }
    Body::from_stream(futures_util::stream::unfold(Some((b.into_data_stream(), Duration::ZERO, 0u64)), move |st| async move {
        let (mut s, mut waited, mut got) = st?;
        let t = Instant::now();
        let late = || std::io::Error::from(std::io::ErrorKind::TimedOut);
        match tokio::time::timeout(piece, s.next()).await {
            Err(_) => Some((Err(late()), None)),
            Ok(None) => None,
            Ok(Some(Err(e))) => Some((Err(std::io::Error::other(e)), None)),
            Ok(Some(Ok(c))) => {
                waited += t.elapsed();
                got += c.len() as u64;
                if waited > grace && got < waited.as_secs() * PACE { return Some((Err(late()), None)) }
                Some((Ok(c), Some((s, waited, got))))
            }
        }
    }))
}
#[cfg(test)]
mod tests {
    use super::*;
    use bytes::Bytes;
    #[tokio::test]
    async fn uploads() {
        let pieces = |gap: u64, n: usize| Body::from_stream(futures_util::stream::unfold(0, move |i| async move {
            if i == n { return None }
            tokio::time::sleep(Duration::from_millis(gap)).await;
            Some((Ok::<_, std::io::Error>(Bytes::from_static(b"abc")), i + 1))
        }));
        let all = |b| axum::body::to_bytes(b, 1 << 20);
        let ms = Duration::from_millis;
        assert_eq!(all(paced(pieces(5, 4), ms(500), ms(5000))).await.unwrap().len(), 12);
        assert!(all(paced(pieces(400, 2), ms(50), ms(5000))).await.is_err(), "a long gap");
        assert!(all(paced(pieces(300, 8), ms(1000), ms(1000))).await.is_err(), "a trickle");
    }
    #[tokio::test]
    async fn silence() {
        use tokio::io::AsyncReadExt;
        let (a, _b) = tokio::io::duplex(64);
        let mut p = Patient::new(a, Default::default());
        p.born = Instant::now() - FIRST;
        p.read.as_mut().reset(Instant::now());
        assert!(p.read(&mut [0u8; 4]).await.is_err(), "says nothing");
    }
}
