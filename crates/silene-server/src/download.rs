//! Answers too long to be held: made while they are sent, a few at a time.

use crate::{AppState, answer::Problem, guard::Who};
use axum::{
    body::{Body, Bytes, HttpBody},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use hyper::body::Frame;
use std::{
    io,
    panic::{AssertUnwindSafe, catch_unwind},
    pin::Pin,
    sync::{
        Arc, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll},
    time::Duration,
};
use tokio::{runtime::Handle, sync::mpsc, time::Instant};

const PIECE: usize = 64 * 1024;
/// Under way at once, for one client, for one network and for all.
const MOST_EACH: usize = 2;
const MOST_NETWORK: usize = 4;
const MOST: usize = 6;
/// While this much time is spent waiting for a client, it has to take
/// [`LEAST`], or it is let go: a place is not held by reading drop by drop.
/// Before compression, so a telephone far from everything still follows.
const PATIENCE: Duration = Duration::from_secs(30);
const LEAST: usize = 512 * 1024;

/// The place a download takes until it ends.
struct Place(AppState, Who);

impl Place {
    fn take(state: &AppState, who: Who) -> Result<Self, Problem> {
        let mut all = state
            .0
            .downloads
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if all.iter().filter(|w| **w == who).count() >= MOST_EACH {
            return Err(Problem {
                retry_after: Some(30),
                ..Problem::new(
                    StatusCode::TOO_MANY_REQUESTS,
                    "Too many downloads",
                    format!("At most {MOST_EACH} at once."),
                )
            });
        }
        let near = all.iter().filter(|w| w.network() == who.network());
        if all.len() >= MOST || near.count() >= MOST_NETWORK {
            return Err(Problem {
                retry_after: Some(60),
                ..Problem::busy()
            });
        }
        all.push(who);
        Ok(Self(state.clone(), who))
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut all = self
            .0
            .0
            .downloads
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(at) = all.iter().position(|w| *w == self.1) {
            all.swap_remove(at);
        }
    }
}

/// Whether nothing was withdrawn since a download began.
#[derive(Clone)]
struct Since(AppState, u64);

impl Since {
    fn check(&self) -> io::Result<()> {
        if self.0.withdrawals() == self.1 && self.0.published() {
            Ok(())
        } else {
            Err(io::Error::other("something was withdrawn"))
        }
    }
}

/// The writer's end: what is written waits for the client to take it.
struct Pipe {
    _place: Place,
    since: Since,
    send: mpsc::Sender<Bytes>,
    held: Vec<u8>,
    /// The time the client has left to take the rest of [`LEAST`].
    left: Duration,
    taken: usize,
}

impl Pipe {
    fn send(&mut self, piece: Bytes) -> io::Result<()> {
        self.taken += piece.len();
        let started = Instant::now();
        let sent =
            Handle::current().block_on(tokio::time::timeout(self.left, self.send.send(piece)));
        if !matches!(sent, Ok(Ok(()))) {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        self.left = self.left.saturating_sub(started.elapsed());
        if self.taken >= LEAST {
            (self.left, self.taken) = (PATIENCE, 0);
        }
        Ok(())
    }
}

impl io::Write for Pipe {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.held.extend_from_slice(bytes);
        if self.held.len() >= PIECE {
            self.flush()?;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.since.check()?;
        let piece = std::mem::take(&mut self.held);
        self.send(piece.into())
    }
}

/// The client's end.
struct Taken {
    pieces: mpsc::Receiver<Bytes>,
    since: Since,
    /// Set when the writer has given all there is.
    whole: Arc<AtomicBool>,
}

impl HttpBody for Taken {
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<io::Result<Frame<Bytes>>>> {
        let next = std::task::ready!(self.pieces.poll_recv(cx));
        Poll::Ready(match next {
            // What waited for the client is not given to it either.
            Some(piece) => Some(self.since.check().map(|()| Frame::data(piece))),
            // Said once, so that the client knows: it was cut.
            None if self.whole.swap(true, Ordering::SeqCst) => None,
            None => Some(Err(io::ErrorKind::BrokenPipe.into())),
        })
    }
}

/// Answers with what `write` writes. If it fails on the way, the answer is cut
/// so that the client knows it is not whole.
pub(crate) fn stream(
    state: &AppState,
    who: Who,
    mime: &'static str,
    write: impl FnOnce(&mut dyn io::Write) -> io::Result<()> + Send + 'static,
) -> Result<Response, Problem> {
    let place = Place::take(state, who)?;
    let since = Since(state.clone(), state.withdrawals());
    let (send, taken) = mpsc::channel(2);
    let whole = Arc::new(AtomicBool::new(false));
    let body = Body::new(Taken {
        pieces: taken,
        since: since.clone(),
        whole: whole.clone(),
    });
    tokio::task::spawn_blocking(move || {
        let mut pipe = Pipe {
            _place: place,
            since,
            send,
            held: Vec::new(),
            left: PATIENCE,
            taken: 0,
        };
        // A writer that panics would else end the answer as if it were whole.
        let done = catch_unwind(AssertUnwindSafe(|| {
            write(&mut pipe).and_then(|()| io::Write::flush(&mut pipe))
        }))
        .unwrap_or_else(|_| Err(io::Error::other("the writer panicked")));
        match done {
            Ok(()) => whole.store(true, Ordering::SeqCst),
            // The client left, or was too slow.
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => {}
            Err(error) => tracing::error!(%error, "a download was cut"),
        }
    });
    let headers = [
        (header::CONTENT_TYPE, mime),
        (header::CACHE_CONTROL, "no-cache"),
    ];
    Ok((headers, body).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Settings;
    use silene_store::Store;

    const TICK: Duration = Duration::from_secs(14);

    async fn pass(time: Duration) {
        tokio::time::advance(time).await;
        // The writers are real threads: they have to see it.
        std::thread::sleep(Duration::from_millis(5));
        tokio::task::yield_now().await;
    }

    /// Never lets the runtime rest: it would move the clock by itself, to the
    /// end of the patience of a writer that is only late.
    async fn next(body: &mut Body) -> Option<Result<Frame<Bytes>, axum::Error>> {
        let mut quiet = Context::from_waker(std::task::Waker::noop());
        loop {
            if let Poll::Ready(piece) = Pin::new(&mut *body).poll_frame(&mut quiet) {
                return piece;
            }
            pass(Duration::ZERO).await;
        }
    }

    /// Without the cut, this never ends: what is written has no end.
    #[tokio::test(start_paused = true)]
    async fn reading_drop_by_drop_keeps_no_place() {
        let folder = tempfile::tempdir().expect("a folder");
        let store = Store::open(folder.path().join("silene.db")).expect("a store");
        store.set_serving(true).expect("open");
        let state = AppState::new(store, Settings::default()).expect("a state");
        let start = |last: u8| {
            let who = Who::of([203, 0, 113, last].into());
            let endless = |out: &mut dyn io::Write| loop {
                out.write_all(&[b'x'; 1000])?;
            };
            let answer = stream(&state, who, "text/plain", endless);
            answer.map(|a| a.into_body()).ok()
        };
        let places = || state.0.downloads.lock().expect("no panic").len();

        // One takes a piece from time to time.
        let mut slow = start(1).expect("a place");
        let mut pieces = 0;
        while next(&mut slow).await.expect("an end that is said").is_ok() {
            pieces += 1;
            pass(TICK).await;
        }
        assert!(pieces > 1, "it was given some time");
        assert!(next(&mut slow).await.is_none());

        // The others take nothing.
        let mut idle: Vec<Body> = (2..6).map(|n| start(n).expect("a place")).collect();
        assert!(start(6).is_none());
        while places() > 0 {
            pass(TICK).await;
        }
        for body in &mut idle {
            while next(body)
                .await
                .expect("a cut file must not look whole")
                .is_ok()
            {}
        }

        // One that keeps up is left alone.
        let mut quick = start(7).expect("a place");
        for _ in 0..200 {
            assert!(next(&mut quick).await.is_some_and(|piece| piece.is_ok()));
            pass(Duration::from_secs(1)).await;
        }
    }
}
