//! Connections, with the bounds a public address needs.

use crate::guard::Who;
use axum::{Router, extract::ConnectInfo};
use hyper_util::{
    rt::{TokioIo, TokioTimer},
    server::graceful::GracefulShutdown,
    service::TowerToHyperService,
};
use std::{
    collections::HashMap,
    future::Future,
    io,
    net::{IpAddr, SocketAddr},
    pin::Pin,
    sync::{Arc, Mutex, PoisonError},
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::{TcpListener, TcpStream},
    sync::Semaphore,
    time::Sleep,
};

const CONNECTIONS: usize = 1024;
/// For one visitor: a browser opens six, a school behind one address a
/// hundred.
const EACH: usize = 256;
/// A client that sends its request by drops is let go.
const HEADERS_IN: Duration = Duration::from_secs(15);
/// How long what is being answered may take once asked to stop.
const LAST_ANSWERS: Duration = Duration::from_secs(10);

/// A client that takes nothing of its answer for so long is let go.
const STALLED: Duration = Duration::from_secs(30);

/// A connection that ends when what is written to it is not taken.
struct Moving<S> {
    stream: S,
    until: Option<Pin<Box<Sleep>>>,
}

impl<S> Moving<S> {
    fn watch<T>(
        &mut self,
        cx: &mut Context<'_>,
        tried: Poll<io::Result<T>>,
    ) -> Poll<io::Result<T>> {
        if tried.is_ready() {
            self.until = None;
            return tried;
        }
        let until = self
            .until
            .get_or_insert_with(|| Box::pin(tokio::time::sleep(STALLED)));
        match until.as_mut().poll(cx) {
            Poll::Ready(()) => Poll::Ready(Err(io::ErrorKind::TimedOut.into())),
            Poll::Pending => Poll::Pending,
        }
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Moving<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        into: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(cx, into)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Moving<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let tried = Pin::new(&mut self.stream).poll_write(cx, bytes);
        self.watch(cx, tried)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        parts: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        let tried = Pin::new(&mut self.stream).poll_write_vectored(cx, parts);
        self.watch(cx, tried)
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let tried = Pin::new(&mut self.stream).poll_flush(cx);
        self.watch(cx, tried)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let tried = Pin::new(&mut self.stream).poll_shutdown(cx);
        self.watch(cx, tried)
    }
}

/// How many connections each visitor holds.
#[derive(Clone, Default)]
struct Crowd(Arc<Mutex<HashMap<Who, usize>>>);

/// One of them, until it is dropped.
struct Held(Crowd, Option<Who>);

impl Crowd {
    /// `None` when this visitor has enough. This computer may be a proxy that
    /// speaks for everybody: it has no other limit than the total.
    fn enter(&self, address: IpAddr) -> Option<Held> {
        if address.is_loopback() {
            return Some(Held(self.clone(), None));
        }
        let who = Who::of(address);
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let held = all.entry(who).or_default();
        if *held >= EACH {
            return None;
        }
        *held += 1;
        Some(Held(self.clone(), Some(who)))
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let Some(who) = self.1 else { return };
        let mut all = self.0.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(held) = all.get_mut(&who) {
            *held -= 1;
            if *held == 0 {
                all.remove(&who);
            }
        }
    }
}

/// Serves `router` until `stop` completes, then lets the answers under way end.
pub async fn serve(
    listener: TcpListener,
    router: Router,
    stop: impl Future<Output = ()>,
) -> io::Result<()> {
    serve_over(listener, router, stop, |stream| async { Ok(stream) }).await
}

/// The same over what `open` makes of each connection, such as TLS.
pub async fn serve_over<S, F>(
    listener: TcpListener,
    router: Router,
    stop: impl Future<Output = ()>,
    open: impl Fn(TcpStream) -> F,
) -> io::Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    F: Future<Output = io::Result<S>> + Send + 'static,
{
    // A socket opened by the standard library lets 128 visitors wait to be
    // accepted; the system cuts the others off. Windows keeps what it has.
    if let Err(error) = socket2::SockRef::from(&listener).listen(CONNECTIONS as i32) {
        tracing::warn!(%error, "few visitors can arrive at once");
    }
    let places = Arc::new(Semaphore::new(CONNECTIONS));
    let crowd = Crowd::default();
    let running = GracefulShutdown::new();
    let mut stop = std::pin::pin!(stop);
    loop {
        let place = tokio::select! {
            place = places.clone().acquire_owned() => place,
            () = &mut stop => break,
        };
        let accepted = tokio::select! {
            accepted = listener.accept() => accepted,
            () = &mut stop => break,
        };
        let (stream, peer) = match accepted {
            Ok(accepted) => accepted,
            Err(error) => {
                // Out of file handles, or a client already gone.
                tracing::warn!(%error, "a connection was not accepted");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        // An IPv4 visitor of a socket that serves both is written in IPv6.
        let peer = SocketAddr::new(peer.ip().to_canonical(), peer.port());
        let Some(held) = crowd.enter(peer.ip()) else {
            continue;
        };
        let service = router
            .clone()
            .layer(axum::Extension(ConnectInfo(peer)))
            .into_service::<hyper::body::Incoming>();
        let (opening, watcher) = (open(stream), running.watcher());
        tokio::spawn(async move {
            // An error here is the client's: it left, or spoke badly.
            if let Ok(Ok(stream)) = tokio::time::timeout(HEADERS_IN, opening).await {
                let stream = Moving {
                    stream,
                    until: None,
                };
                let connection = hyper::server::conn::http1::Builder::new()
                    .timer(TokioTimer::new())
                    .header_read_timeout(HEADERS_IN)
                    .max_buf_size(64 * 1024)
                    .serve_connection(TokioIo::new(stream), TowerToHyperService::new(service));
                let _ = watcher.watch(connection).await;
            }
            drop((place, held));
        });
    }
    // The port is free at once, for whoever wants it next.
    drop(listener);
    let _ = tokio::time::timeout(LAST_ANSWERS, running.shutdown()).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_port_is_free_while_the_last_answers_end() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let slow = || async {
            tokio::time::sleep(Duration::from_millis(500)).await;
            "done"
        };
        let router = Router::new().route("/", axum::routing::get(slow));
        let stop = tokio_util::sync::CancellationToken::new();
        let served = tokio::spawn(serve(listener, router, stop.clone().cancelled_owned()));
        let mut visitor = TcpStream::connect(address).await.unwrap();
        let ask = b"GET / HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n";
        visitor.write_all(ask).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        stop.cancel();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!served.is_finished());
        assert!(TcpStream::connect(address).await.is_err(), "still taken");
        let mut answer = String::new();
        visitor.read_to_string(&mut answer).await.unwrap();
        assert!(answer.ends_with("done"), "{answer}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_client_that_takes_nothing_is_let_go() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (ours, mut theirs) = tokio::io::duplex(1024);
        let mut ours = Moving {
            stream: ours,
            until: None,
        };
        // Slow, it still takes something: the time starts again.
        let writing = tokio::spawn(async move { ours.write_all(&[1; 3000]).await });
        for _ in 0..2 {
            tokio::time::sleep(STALLED - Duration::from_secs(1)).await;
            theirs.read_exact(&mut [0; 512]).await.expect("open");
            assert!(!writing.is_finished());
        }
        tokio::time::sleep(STALLED + Duration::from_secs(1)).await;
        let ended = writing.await.expect("no panic");
        assert_eq!(ended.expect_err("cut").kind(), io::ErrorKind::TimedOut);
    }

    #[test]
    fn one_visitor_does_not_take_every_place() {
        let crowd = Crowd::default();
        let ip = |text: &str| text.parse::<IpAddr>().expect("valid");
        let mut held: Vec<Held> = (0..EACH)
            .map(|n| crowd.enter(ip(&format!("2001:db8::{n:x}"))).expect("room"))
            .collect();
        assert!(crowd.enter(ip("2001:db8::ffff")).is_none(), "the same /64");
        assert!(crowd.enter(ip("192.0.2.1")).is_some());
        held.pop();
        assert!(crowd.enter(ip("2001:db8::ffff")).is_some());
        let proxy: Vec<_> = (0..=EACH).map(|_| crowd.enter(ip("127.0.0.1"))).collect();
        assert!(proxy.iter().all(Option::is_some));
        drop(held);
        assert!(crowd.0.lock().expect("lock").is_empty());
    }
}
