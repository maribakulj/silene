//! The door of the private pages, and what is shown when Silene itself does
//! not run. All the rest is in `silene-server`.

use std::net::SocketAddr;
use std::sync::{Arc, LazyLock};

use axum::extract::{ConnectInfo, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::get;
use axum::{Extension, Form, Router};
use minijinja::{Environment, Value, context};
use serde::Deserialize;

use crate::account;
use crate::app::App;
use crate::lang::Lang;

const TEMPLATES: [(&str, &str); 2] = [
    ("layout.html", include_str!("page/layout.html")),
    ("closed.html", include_str!("page/closed.html")),
];

fn render(name: &str, values: Value) -> String {
    static ENVIRONMENT: LazyLock<Environment> = LazyLock::new(|| {
        let mut environment = Environment::new();
        for (name, source) in TEMPLATES {
            if let Err(error) = environment.add_template(name, source) {
                tracing::error!(%error, "template");
            }
        }
        environment.add_function("say", |fr: String, en: String| match Lang::current() {
            Lang::Fr => fr,
            Lang::En => en,
        });
        environment.add_function("lang", || Lang::current().tag());
        environment
    });
    ENVIRONMENT
        .get_template(name)
        .and_then(|template| template.render(values))
        .unwrap_or_else(|error| {
            tracing::error!(%error, "template");
            String::new()
        })
}

/// Shown to whoever has no session.
pub fn closed(app: &App, headers: &HeaderMap, status: StatusCode) -> Response {
    let refused = status == StatusCode::FORBIDDEN;
    // A browser that keeps its access does not say so when it follows a link
    // from another site.
    let from_a_link = headers
        .get("sec-fetch-site")
        .is_some_and(|site| site == "cross-site");
    let server = app.browsers.is_some();
    let page = render("closed.html", context! { refused, server, from_a_link });
    (status, Html(page)).into_response()
}

/// What anyone can reach: the door, and what it is drawn with.
pub fn doorstep(app: Arc<App>) -> Router {
    Router::new()
        .route(
            "/enter",
            get(|state, peer, headers, Query(code)| enter(state, peer, headers, code))
                .post(|state, peer, headers, Form(code)| enter(state, peer, headers, code)),
        )
        .route(
            "/silene.css",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/css")],
                    include_str!("page/silene.css"),
                )
            }),
        )
        .route("/licences.txt", get(|| async { crate::LICENCES }))
        .route(
            "/silene.svg",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "image/svg+xml")],
                    include_str!("../../../packaging/icons/silene.svg"),
                )
            }),
        )
        .with_state(app)
}

#[derive(Deserialize)]
struct Code {
    #[serde(default)]
    code: String,
}

async fn enter(
    State(app): State<Arc<App>>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    Code { code }: Code,
) -> Response {
    let secure = app.wants_encryption(&headers);
    let (door, asked) = (app.clone(), headers.clone());
    let exchange = move || {
        let is_ours = || {
            peer.is_some_and(|Extension(ConnectInfo(peer))| {
                account::is_ours(peer, app.running.local())
            })
        };
        app.access.exchange(&code, is_ours, secure)
    };
    // The system may be asked who has connected.
    match tokio::task::spawn_blocking(exchange).await {
        Ok(Some(cookie)) => {
            tracing::info!("session opened");
            // The code leaves the address bar and the history.
            ([(header::SET_COOKIE, cookie)], Redirect::to("/admin")).into_response()
        }
        _ => closed(&door, &asked, StatusCode::FORBIDDEN),
    }
}
