//! The private side: the assistant that puts a catalogue online, the page of
//! every day, and the settings.
//!
//! It opens no door itself: whoever serves this router has checked that the
//! request comes from the person who runs Silene, under the right host name.

mod columns;
mod dashboard;
mod draft;
mod expert;
mod finder;
mod health;
mod hidden;
mod history;
mod links;
mod looks;
mod online;
mod origin;
mod preview;
mod program;
mod readings;
pub mod restored;
mod secrets;
mod setup;
mod silent;
mod state;
mod upkeep;
mod values;
mod view;
mod words;

pub use program::{
    About, Authority, Browser, DomainReport, Extras, Finding, News, NewsState, Online, OnlineState,
    Program, Reach, Said,
};
pub use secrets::FILE as SECRETS;
pub use state::AdminState;

use axum::{
    Router,
    extract::Request,
    http::{HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Redirect, Response},
    routing::get,
};

/// The folder, in the data, of the files people send.
pub const UPLOADS: &str = "uploads";

const STYLE: &str = concat!(
    include_str!("../page/style.css"),
    "\n",
    include_str!("admin.css")
);
const SCRIPT: &str = include_str!("admin.js");
/// A script of ours only makes the pages smoother; the pictures of a preview
/// are where the institution keeps them.
const POLICY: &str = "default-src 'none'; style-src 'self'; script-src 'self'; connect-src 'self'; \
     img-src 'self' https: http:; form-action 'self'; base-uri 'none'; frame-ancestors 'none'";

/// Every private page. All its addresses begin with `/admin`.
pub fn router(admin: AdminState) -> Router {
    Router::new()
        .merge(setup::router())
        .merge(preview::router())
        .merge(dashboard::router())
        .merge(upkeep::router())
        .merge(expert::router())
        .merge(hidden::router())
        .merge(history::router())
        .merge(links::router())
        .merge(online::router())
        .merge(origin::router())
        .route(
            "/admin/assets/admin.css",
            get(|| asset("text/css; charset=utf-8", STYLE)),
        )
        .route(
            "/admin/assets/admin.js",
            get(|| asset("text/javascript; charset=utf-8", SCRIPT)),
        )
        .route("/admin/{*rest}", get(missing))
        // The address of a form that was sent, typed or reloaded.
        .method_not_allowed_fallback(|| async { Redirect::to("/admin") })
        .with_state(admin)
        .layer(middleware::from_fn(protect))
}

async fn asset(mime: &'static str, text: &'static str) -> Response {
    ([(header::CONTENT_TYPE, mime)], text).into_response()
}

async fn missing(page: view::Page) -> Response {
    page.refuse(StatusCode::NOT_FOUND, "failed.missing")
}

async fn protect(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    for (name, value) in [
        (header::CONTENT_SECURITY_POLICY, POLICY),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "same-origin"),
        (header::X_FRAME_OPTIONS, "DENY"),
        // Records nobody may see yet are not left in a browser's memory.
        (header::CACHE_CONTROL, "no-store"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response
}

/// 256 random bits, in hexadecimal.
fn secret() -> std::io::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(std::io::Error::other)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests;
