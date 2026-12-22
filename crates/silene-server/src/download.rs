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
    sync::PoisonError,
    task::{Context, Poll},
    time::Duration,
};
use tokio::{runtime::Handle, sync::mpsc};

const PIECE: usize = 64 * 1024;
/// Under way at once, for one client and for all.
const MOST_EACH: usize = 2;
const MOST: usize = 6;
/// A client that takes nothing for so long is let go.
const PATIENCE: Duration = Duration::from_secs(60);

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
        if all.len() >= MOST {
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

/// The writer's end: what is written waits for the client to take it.
struct Pipe {
    place: Place,
    send: mpsc::Sender<io::Result<Bytes>>,
    held: Vec<u8>,
}

impl Pipe {
    fn send(&self, piece: io::Result<Bytes>) -> io::Result<()> {
        Handle::current().block_on(async {
            match tokio::time::timeout(PATIENCE, self.send.send(piece)).await {
                Ok(Ok(())) => Ok(()),
                _ => Err(io::ErrorKind::BrokenPipe.into()),
            }
        })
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
        if !self.place.0.published() {
            return Err(io::Error::other("the publication was closed"));
        }
        let piece = std::mem::take(&mut self.held);
        self.send(Ok(piece.into()))
    }
}

struct Taken(mpsc::Receiver<io::Result<Bytes>>);

impl HttpBody for Taken {
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<io::Result<Frame<Bytes>>>> {
        self.0.poll_recv(cx).map(|p| p.map(|p| p.map(Frame::data)))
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
    let (send, taken) = mpsc::channel(2);
    tokio::task::spawn_blocking(move || {
        let mut pipe = Pipe {
            place,
            send,
            held: Vec::new(),
        };
        // A writer that panics would else end the answer as if it were whole.
        let done = catch_unwind(AssertUnwindSafe(|| {
            write(&mut pipe).and_then(|()| io::Write::flush(&mut pipe))
        }))
        .unwrap_or_else(|_| Err(io::Error::other("the writer panicked")));
        if let Err(error) = done {
            if error.kind() != io::ErrorKind::BrokenPipe {
                tracing::error!(%error, "a download was cut");
            }
            let _ = pipe.send(Err(error));
        }
    });
    let headers = [
        (header::CONTENT_TYPE, mime),
        (header::CACHE_CONTROL, "no-cache"),
    ];
    Ok((headers, Body::new(Taken(taken))).into_response())
}
