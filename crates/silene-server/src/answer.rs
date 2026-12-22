//! Answers: their headers, their conditions, their errors.

use crate::AppState;
use axum::{
    body::Body,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use silene_store::{Store, parse_rfc3339};
use std::{
    hash::{BuildHasher, RandomState},
    time::{Duration, SystemTime},
};

tokio::task_local! {
    /// Of the request being answered: an error repeats it, and so does the log.
    pub(crate) static REQUEST: String;
}

pub(crate) fn new_request() -> String {
    format!("{:016x}", RandomState::new().hash_one(()))
}

/// What went wrong, for the public: RFC 9457.
#[derive(Debug, Clone)]
pub(crate) struct Problem {
    pub status: StatusCode,
    /// Programs know the error by it, as `code`: it does not change.
    pub title: &'static str,
    pub detail: String,
    /// The parameter at fault.
    pub parameter: Option<String>,
    pub retry_after: Option<u64>,
}

impl Problem {
    pub fn new(status: StatusCode, title: &'static str, detail: impl Into<String>) -> Self {
        Self {
            status,
            title,
            detail: detail.into(),
            parameter: None,
            retry_after: None,
        }
    }

    pub fn parameter(name: &str, detail: impl Into<String>) -> Self {
        Self {
            parameter: Some(name.chars().take(64).collect()),
            ..Self::new(StatusCode::BAD_REQUEST, "Invalid parameter", detail)
        }
    }

    pub fn not_found() -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            "Not found",
            "Nothing is published at this address.",
        )
    }

    pub fn busy() -> Self {
        Self {
            retry_after: Some(5),
            ..Self::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "Busy",
                "Too many searches are running. Try again in a few seconds.",
            )
        }
    }
}

impl From<silene_store::Error> for Problem {
    fn from(error: silene_store::Error) -> Self {
        match error {
            silene_store::Error::BadRequest(what) => Self::parameter(&what, "Out of bounds."),
            silene_store::Error::TooSlow => Self::busy(),
            silene_store::Error::SourceClosed => Self {
                retry_after: Some(24 * 60 * 60),
                ..Self::new(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "Source closed",
                    "This catalogue could not be checked for too long. \
                     It opens again as soon as it can be read.",
                )
            },
            // The cause is for the operator's log, not for the public.
            other => {
                tracing::error!(error = %other, "the store failed");
                Self::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Internal error",
                    "The catalogue could not be read.",
                )
            }
        }
    }
}

impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        let mut body = json!({
            "type": "about:blank",
            "title": self.title,
            "code": self.title.to_lowercase().replace(' ', "_"),
            "status": self.status.as_u16(),
            "detail": self.detail,
        });
        if let Some(name) = self.parameter {
            body["parameter"] = Value::String(name);
        }
        if let Ok(request) = REQUEST.try_with(String::clone) {
            body["request_id"] = Value::String(request);
        }
        let mut out = (
            self.status,
            [
                (header::CONTENT_TYPE, "application/problem+json"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            body.to_string(),
        )
            .into_response();
        if let Some(seconds) = self.retry_after {
            out.headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(seconds));
        }
        out
    }
}

/// Runs a blocking question to the store, a bounded number at once.
pub(crate) async fn ask<T: Send + 'static>(
    state: &AppState,
    work: impl FnOnce(&Store) -> Result<T, Problem> + Send + 'static,
) -> Result<T, Problem> {
    let place = state.0.workers.clone().acquire_owned();
    let Ok(Ok(place)) = tokio::time::timeout(Duration::from_secs(5), place).await else {
        return Err(Problem::busy());
    };
    let store = state.store().clone();
    let work = move || {
        // The work goes on when the client leaves: its place is taken until
        // it ends, not until nobody waits for it.
        let _place = place;
        work(&store)
    };
    match tokio::task::spawn_blocking(work).await {
        Ok(out) => out,
        Err(error) => {
            tracing::error!(%error, "an answer could not be made");
            Err(Problem::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Internal error",
                "The answer could not be made.",
            ))
        }
    }
}

/// A body, or "not modified" when the client holds the same one. It is always
/// asked again: what is withdrawn must not be shown from a cache.
pub(crate) fn body(
    asked: &HeaderMap,
    mime: &'static str,
    text: String,
    updated: Option<&str>,
) -> Response {
    let digest = Sha256::digest(text.as_bytes());
    // Weak: the compressed forms share it.
    let tag: String = digest.iter().take(12).map(|b| format!("{b:02x}")).collect();
    let tag = format!("W/\"{tag}\"");
    let updated = updated
        .and_then(parse_rfc3339)
        .and_then(|s| u64::try_from(s).ok())
        .map(|s| SystemTime::UNIX_EPOCH + Duration::from_secs(s));
    // A date alone proves nothing: a setting changes an answer without changing
    // the date of its record, and two changes may fall in one second.
    let same = asked
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|tags| tags.split(','))
        .map(str::trim)
        .any(|t| t == "*" || t.trim_start_matches("W/") == tag.trim_start_matches("W/"));
    let mut out = if same {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        ([(header::CONTENT_TYPE, mime)], Body::from(text)).into_response()
    };
    let headers = out.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    if let Ok(tag) = HeaderValue::from_str(&tag) {
        headers.insert(header::ETAG, tag);
    }
    if let Some(updated) = updated
        && let Ok(date) = HeaderValue::from_str(&httpdate::fmt_http_date(updated))
    {
        headers.insert(header::LAST_MODIFIED, date);
    }
    out
}

pub(crate) fn json(asked: &HeaderMap, value: &Value, updated: Option<&str>) -> Response {
    body(asked, "application/json", format!("{value:#}\n"), updated)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Settings;

    #[tokio::test]
    async fn work_nobody_waits_for_keeps_its_place() {
        let folder = tempfile::tempdir().expect("folder");
        let store = Store::open(folder.path().join("s.db")).expect("store");
        let state = AppState::new(store, Settings::default()).expect("state");
        let free = state.0.workers.available_permits();
        let (end, wait) = std::sync::mpsc::channel::<()>();
        let slow = ask(&state, move |_| {
            wait.recv().ok();
            Ok(())
        });
        // The client leaves.
        let left = tokio::time::timeout(Duration::from_millis(200), slow).await;
        assert!(left.is_err());
        assert_eq!(state.0.workers.available_permits(), free - 1);
        end.send(()).expect("still at work");
        while state.0.workers.available_permits() < free {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}
