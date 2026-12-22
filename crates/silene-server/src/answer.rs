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
use std::time::{Duration, SystemTime};

/// What went wrong, for the public: RFC 9457.
#[derive(Debug, Clone)]
pub(crate) struct Problem {
    pub status: StatusCode,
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
            "status": self.status.as_u16(),
            "detail": self.detail,
        });
        if let Some(name) = self.parameter {
            body["parameter"] = Value::String(name);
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
    let waited = tokio::time::timeout(Duration::from_secs(5), state.0.workers.acquire()).await;
    let Ok(Ok(_permit)) = waited else {
        return Err(Problem::busy());
    };
    let store = state.store().clone();
    match tokio::task::spawn_blocking(move || work(&store)).await {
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
    let value = |name| asked.get(name).and_then(|v: &HeaderValue| v.to_str().ok());
    let same = match value(header::IF_NONE_MATCH) {
        Some(tags) => tags.split(',').any(|t| {
            let t = t.trim();
            t == "*" || t.trim_start_matches("W/") == tag.trim_start_matches("W/")
        }),
        None => match (updated, value(header::IF_MODIFIED_SINCE)) {
            (Some(updated), Some(since)) => {
                httpdate::parse_http_date(since).is_ok_and(|since| since >= updated)
            }
            _ => false,
        },
    };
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
