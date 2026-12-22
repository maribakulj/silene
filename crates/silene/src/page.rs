//! The door of the private pages, and what is shown when Silene itself does
//! not run. All the rest is in `silene-server`.

use std::sync::{Arc, LazyLock};

use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::get;
use axum::{Form, Router};
use minijinja::{Environment, Value, context};
use serde::Deserialize;

use crate::app::App;
use crate::lang::Lang;

const TEMPLATES: [(&str, &str); 3] = [
    ("layout.html", include_str!("page/layout.html")),
    ("closed.html", include_str!("page/closed.html")),
    ("message.html", include_str!("page/message.html")),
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

pub fn message(title: &str, text: &str) -> String {
    render("message.html", context! { title, text })
}

/// Shown to whoever has no session.
pub fn closed(status: StatusCode, refused: bool) -> Response {
    let page = render("closed.html", context! { refused });
    (status, Html(page)).into_response()
}

/// What anyone can reach: the door, and what it is drawn with.
pub fn doorstep(app: Arc<App>) -> Router {
    Router::new()
        .route(
            "/enter",
            get(|state, Query(code)| enter(state, code))
                .post(|state, Form(code)| enter(state, code)),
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

async fn enter(State(app): State<Arc<App>>, Code { code }: Code) -> Response {
    match app.access.exchange(&code) {
        Some(cookie) => {
            tracing::info!("session opened");
            // The code leaves the address bar and the history.
            ([(header::SET_COOKIE, cookie)], Redirect::to("/admin")).into_response()
        }
        None => closed(StatusCode::FORBIDDEN, true),
    }
}
