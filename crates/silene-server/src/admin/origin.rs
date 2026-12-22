//! The page of one source: how it is read, and what to do when something about
//! it changes.

use super::{
    state::AdminState,
    view::{Page, Posted, Trouble},
};
use axum::{
    Router,
    extract::Path,
    response::Response,
    routing::{get, post},
};
use minijinja::context;
use silene_sources::sync::Request;

pub fn router() -> Router<AdminState> {
    Router::new()
        .route("/admin/s/{key}/origin", get(origin))
        .route("/admin/s/{key}/read_all", post(read_all))
}

async fn origin(page: Page, Path(key): Path<String>) -> Response {
    page.run(move |page| {
        let kept = page.admin.source(&key)?.ok_or_else(Trouble::missing)?;
        let connection = &kept.source.connection;
        page.show(
            "origin.html",
            context! {
                key => &key,
                name => page.name_of_source(&key, &kept),
                software => &kept.software,
                address => &connection.address,
                file => &kept.file,
                account => kept.account.is_some() || connection.credential.is_some(),
                direct => connection.options.direct,
                daily => kept.source.schedule.full_every_hours <= 24
                    && kept.source.schedule.every_minutes > 0,
            },
        )
    })
    .await
}

/// A record deleted at the source leaves no trace in what has changed: only
/// a whole reading finds it.
async fn read_all(Path(key): Path<String>, Posted { page, .. }: Posted) -> Response {
    page.run(move |page| {
        let request = Request {
            full: true,
            ..Request::default()
        };
        page.read_now(&key, request)
    })
    .await
}
