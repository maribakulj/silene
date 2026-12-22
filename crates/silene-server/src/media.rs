//! `/media`: the pictures derived from the institution's own files.

use crate::{
    AppState,
    answer::{Problem, ask},
};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use silene_store::Picture;

pub(crate) async fn picture(
    State(state): State<AppState>,
    Path((id, file)): Path<(String, String)>,
    asked: HeaderMap,
) -> Result<Response, Problem> {
    let picture = Picture::from_file(&file).ok_or_else(Problem::not_found)?;
    // The identifier changes with the picture, and the store knows it: it can
    // be sent back as it is.
    let tag = format!("\"{id}\"");
    let bytes = ask(&state, move |s| {
        s.media(&id, picture)?.ok_or_else(Problem::not_found)
    })
    .await?;
    let same = asked
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|tags| tags.contains(&tag));
    let mut out = if same {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        ([(header::CONTENT_TYPE, "image/jpeg")], bytes).into_response()
    };
    let headers = out.headers_mut();
    // Asked again each time: a withdrawn picture is closed at once.
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    if let Ok(tag) = HeaderValue::from_str(&tag) {
        headers.insert(header::ETAG, tag);
    }
    Ok(out)
}
