//! What the public reaches: the API, OAI-PMH and the consultation page.
//!
//! ```no_run
//! # async fn run() -> Result<(), Box<dyn std::error::Error>> {
//! let store = silene_store::Store::open("silene.db")?;
//! let state = silene_server::AppState::new(store, silene_server::Settings::default())?;
//! let router = silene_server::public_router(state);
//! let listener = tokio::net::TcpListener::bind("127.0.0.1:7453").await?;
//! silene_server::serve(listener, router, std::future::pending()).await?;
//! # Ok(()) }
//! ```

pub mod admin;
mod answer;
mod api;
mod direct;
mod download;
mod formats;
mod guard;
mod linked_art;
mod media;
mod oai;
mod openapi;
mod page;
mod params;
mod serve;
mod state;
mod summary;
mod usage;

pub use formats::{Export, Format, Items, OaiFormat, Units, Writer, default_formats};
pub use serve::{serve, serve_over};
pub use state::{Access, ApiKey, AppState, Language, Network, Settings, Warning, hash_key};
pub use usage::{Day, LastReading};

use axum::{Router, http::Method, middleware, routing::get};
use tower_http::compression::CompressionLayer;

/// What the operator's tools read: `/metrics`, for whoever has its key. It is
/// no part of what the public reaches: the program serves it where it decides.
pub fn metrics_router(state: AppState) -> Router {
    Router::new()
        .route("/metrics", get(guard::metrics))
        .with_state(state)
}

/// Every public route, with its protections. It holds no private one: the
/// administration is another router, served beside it.
pub fn public_router(state: AppState) -> Router {
    let open = Router::new()
        .merge(page::router())
        .merge(api::router())
        .route("/media/{id}/{file}", get(media::picture))
        .route("/oai", get(oai::get).post(oai::post))
        .fallback(guard::not_found)
        .method_not_allowed_fallback(guard::wrong_method)
        .layer(middleware::from_fn_with_state(state.clone(), guard::gate));
    Router::new()
        .route("/healthz", get(guard::healthz))
        .route("/readyz", get(guard::readyz))
        .fallback_service(open.with_state(state.clone()))
        .layer(middleware::from_fn_with_state(state.clone(), guard::outer))
        .layer(CompressionLayer::new())
        .with_state(state)
}

pub(crate) fn is_read(method: &Method) -> bool {
    matches!(*method, Method::GET | Method::HEAD)
}
