//! Connections, with the bounds a public address needs.

use axum::{Router, extract::ConnectInfo};
use hyper_util::{
    rt::{TokioIo, TokioTimer},
    server::graceful::GracefulShutdown,
    service::TowerToHyperService,
};
use std::{future::Future, io, net::SocketAddr, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::{TcpListener, TcpStream},
    sync::Semaphore,
};

const CONNECTIONS: usize = 1024;
/// A client that sends its request by drops is let go.
const HEADERS_IN: Duration = Duration::from_secs(15);
/// How long what is being answered may take once asked to stop.
const LAST_ANSWERS: Duration = Duration::from_secs(10);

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
    let places = Arc::new(Semaphore::new(CONNECTIONS));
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
        let service = router
            .clone()
            .layer(axum::Extension(ConnectInfo(peer)))
            .into_service::<hyper::body::Incoming>();
        let (opening, watcher) = (open(stream), running.watcher());
        tokio::spawn(async move {
            // An error here is the client's: it left, or spoke badly.
            if let Ok(Ok(stream)) = tokio::time::timeout(HEADERS_IN, opening).await {
                let connection = hyper::server::conn::http1::Builder::new()
                    .timer(TokioTimer::new())
                    .header_read_timeout(HEADERS_IN)
                    .max_buf_size(64 * 1024)
                    .serve_connection(TokioIo::new(stream), TowerToHyperService::new(service));
                let _ = watcher.watch(connection).await;
            }
            drop(place);
        });
    }
    let _ = tokio::time::timeout(LAST_ANSWERS, running.shutdown()).await;
    Ok(())
}
