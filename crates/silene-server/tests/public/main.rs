//! The public side as its visitors meet it: every test goes through the router.

#![allow(clippy::unwrap_used)]

mod api;
#[path = "../../../silene-policy/tests/canary/mod.rs"]
mod canary;
mod catalogue;
mod direct;
mod forms;
mod guard;
mod media;
mod oai;
mod openapi;
mod page;
mod serve;
mod withheld;

use axum::{
    Router,
    body::{Body, HttpBody},
    http::{HeaderMap, HeaderValue, Request, Response, StatusCode, header::HOST},
};
use silene_server::{AppState, Settings, public_router};
use silene_store::{Store, public_id};
use std::sync::{
    Arc,
    atomic::{AtomicI64, Ordering},
};
use tempfile::TempDir;
use tower::ServiceExt;

const NOON: i64 = 1_798_027_200; // 2026-12-23T12:00:00Z
const BASE: &str = "https://catalogue.example.org";

struct App {
    folder: TempDir,
    store: Store,
    state: AppState,
    router: Router,
    time: Arc<AtomicI64>,
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: Vec<u8>,
}

impl Reply {
    fn text(&self) -> &str {
        std::str::from_utf8(&self.body).unwrap()
    }

    fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap()
    }

    fn header(&self, name: &str) -> &str {
        self.headers.get(name).map_or("", |v| v.to_str().unwrap())
    }
}

fn settings() -> Settings {
    let mut settings = Settings {
        per_minute: 0,
        search_page: true,
        ..Settings::default()
    };
    settings.site.base_url = BASE.to_owned();
    settings.site.name = "Musée & archives".to_owned();
    settings
        .sources
        .insert("musee".into(), "Musée de Kervenec".into());
    settings
}

impl App {
    /// An open catalogue without a record.
    fn empty() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let time = Arc::new(AtomicI64::new(NOON));
        let clock = time.clone();
        let store = Store::open_with_clock(
            folder.path().join("silene.db"),
            Arc::new(move || clock.load(Ordering::SeqCst)),
        )
        .unwrap();
        let state = AppState::new(store.clone(), settings()).unwrap();
        state.set_published(true).unwrap();
        let router = public_router(state.clone());
        Self {
            folder,
            store,
            state,
            router,
            time,
        }
    }

    fn full() -> Self {
        let app = Self::empty();
        catalogue::fill(&app.store);
        app.wait(60);
        app
    }

    fn wait(&self, seconds: i64) {
        self.time.fetch_add(seconds, Ordering::SeqCst);
    }

    /// Asks under the public name, unless the request says another.
    async fn ask(&self, mut request: Request<Body>) -> Response<Body> {
        let host = HeaderValue::from_static("catalogue.example.org");
        request.headers_mut().entry(HOST).or_insert(host);
        self.router.clone().oneshot(request).await.unwrap()
    }

    async fn send(&self, request: Request<Body>) -> Reply {
        let answer = self.ask(request).await;
        let (head, body) = answer.into_parts();
        Reply {
            status: head.status,
            headers: head.headers,
            body: axum::body::to_bytes(body, usize::MAX).await.unwrap().into(),
        }
    }

    async fn with(&self, path: &str, headers: &[(&str, &str)]) -> Reply {
        let mut request = Request::get(path);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        self.send(request.body(Body::empty()).unwrap()).await
    }

    async fn get(&self, path: &str) -> Reply {
        self.with(path, &[]).await
    }
}

/// The next piece of a long answer.
async fn next(body: &mut Body) -> Option<Result<Vec<u8>, axum::Error>> {
    let frame = std::future::poll_fn(|cx| std::pin::Pin::new(&mut *body).poll_frame(cx));
    let data = |f: hyper::body::Frame<axum::body::Bytes>| f.into_data().unwrap().to_vec();
    frame.await.map(|frame| frame.map(data))
}

/// A page, with the characters of its addresses as they are.
fn read(html: &str) -> String {
    html.replace("&#x2f;", "/").replace("&amp;", "&")
}

/// Our own addresses in a page.
fn links(html: &str) -> Vec<String> {
    let html = read(html);
    let found = html.split("href=\"").skip(1);
    found
        .filter_map(|l| l.split('"').next())
        .map(|l| l.strip_prefix(BASE).unwrap_or(l))
        .filter(|l| l.starts_with('/'))
        .filter_map(|l| l.split('#').next())
        .map(str::to_owned)
        .collect()
}
