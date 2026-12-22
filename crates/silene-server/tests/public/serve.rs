//! Over a real connection.

use super::*;
use std::time::{Duration, Instant};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::oneshot,
};

async fn say(stream: &mut TcpStream, text: &str) -> String {
    stream.write_all(text.as_bytes()).await.unwrap();
    let mut out = vec![0; 64 * 1024];
    let length = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut out))
        .await
        .unwrap()
        .unwrap();
    String::from_utf8_lossy(&out[..length]).into_owned()
}

#[tokio::test]
async fn serves_and_stops() {
    let app = App::full();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (stop, stopped) = oneshot::channel::<()>();
    let server = tokio::spawn(silene_server::serve(
        listener,
        app.router.clone(),
        async move {
            let _ = stopped.await;
        },
    ));
    let mut stream = TcpStream::connect(address).await.unwrap();
    let ask = |path: &str| format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n\r\n");
    assert!(
        say(&mut stream, &ask("/healthz"))
            .await
            .starts_with("HTTP/1.1 200")
    );
    // The same connection again; the router knows who is at the other end.
    assert!(
        say(&mut stream, &ask("/metrics"))
            .await
            .starts_with("HTTP/1.1 200")
    );

    let mut other = TcpStream::connect(address).await.unwrap();
    let large = format!(
        "GET / HTTP/1.1\r\nHost: a\r\nX: {}\r\n\r\n",
        "a".repeat(200_000)
    );
    let _ = other.write_all(large.as_bytes()).await;
    let mut refused = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), other.read_to_end(&mut refused)).await;
    assert!(!refused.starts_with(b"HTTP/1.1 200"));

    // An idle connection does not hold the stop back.
    let start = Instant::now();
    stop.send(()).unwrap();
    server.await.unwrap().unwrap();
    assert!(start.elapsed() < Duration::from_secs(5));
}
