//! A Silene that runs: what the page, the icon and the second launch act on.

use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Context, Result};
use axum::Router;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use semver::Version;
use tokio::net::TcpListener;
use tokio::sync::watch;

use crate::access::{Access, same_secret, secret};
use crate::config::{PREFERRED_PORT, Settings};
use crate::install::Install;
use crate::instance::Running;
use crate::login::AtLogin;
use crate::update::{self, Ready, Release};
use crate::{page, say};

pub struct App {
    pub settings: Settings,
    pub install: Install,
    pub access: Access,
    /// `None` for a server.
    pub at_login: Option<AtLogin>,
    pub update_daily: AtomicBool,
    running: Running,
    status: watch::Sender<Status>,
}

/// What changes while Silene runs.
#[derive(Debug, Clone, Default)]
pub struct Status {
    /// The icon is visible.
    pub icon: bool,
    pub update: Update,
    pub exit: Option<Exit>,
}

#[derive(Debug, Clone, Default)]
pub enum Update {
    #[default]
    Unknown,
    Latest,
    Available(Release),
    Downloading(Version),
    Failed(String),
}

/// What to do once the server has stopped.
#[derive(Debug, Clone)]
pub enum Exit {
    Quit,
    Erase,
    Update(Ready),
    RollBack,
}

impl App {
    pub fn new(
        settings: Settings,
        install: Install,
        at_login: Option<AtLogin>,
        address: SocketAddr,
    ) -> Result<Arc<Self>> {
        let secure = settings
            .public_url
            .as_ref()
            .is_some_and(|url| url.starts_with("https:"));
        let running = Running {
            address,
            secret: secret()?,
        };
        running.write(&settings.data)?;
        Ok(Arc::new(Self {
            access: Access::new(address.port(), secure),
            update_daily: settings.update_daily.into(),
            settings,
            install,
            at_login,
            running,
            status: watch::Sender::new(Status::default()),
        }))
    }

    /// The address people use, without a final slash.
    pub fn url(&self) -> String {
        match &self.settings.public_url {
            Some(url) => url.trim_end_matches('/').to_owned(),
            None => format!("http://{}", self.running.local()),
        }
    }

    /// Opens the private pages, once.
    pub fn link(&self) -> Result<String> {
        Ok(format!(
            "{}/enter?code={}",
            self.url(),
            self.access.new_code()?
        ))
    }

    pub fn open_browser(&self) {
        let opened = self.link().and_then(|link| {
            match &self.settings.browser {
                Some(browser) => drop(Command::new(browser).arg(link).spawn()?),
                None => open::that_detached(link)?,
            }
            Ok(())
        });
        if let Err(error) = opened {
            tracing::warn!("the browser did not open");
            eprintln!("Silene: {error:#}");
        }
    }

    pub fn status(&self) -> Status {
        self.status.borrow().clone()
    }

    pub fn watch(&self) -> watch::Receiver<Status> {
        self.status.subscribe()
    }

    /// Those who watch are told, even if only the start at login changed.
    pub fn change(&self, change: impl FnOnce(&mut Status)) {
        self.status.send_modify(change);
    }

    pub fn stop(&self, exit: Exit) {
        self.change(|status| {
            status.exit.get_or_insert(exit);
        });
    }

    pub async fn stopped(&self) -> Exit {
        let mut watch = self.watch();
        match watch.wait_for(|status| status.exit.is_some()).await {
            Ok(status) => status.exit.clone().unwrap_or(Exit::Quit),
            Err(_) => Exit::Quit,
        }
    }

    pub fn set_at_login(&self, wanted: bool) -> Result<()> {
        if let Some(at_login) = &self.at_login {
            at_login.set(wanted)?;
        }
        self.change(|_| ());
        Ok(())
    }

    pub fn starts_at_login(&self) -> bool {
        self.at_login.as_ref().is_some_and(AtLogin::is_set)
    }

    /// Blocking: contacts the update address.
    pub fn look_for_update(&self) {
        let found = match update::check(&self.settings) {
            Ok(Some(release)) => Update::Available(release),
            Ok(None) => Update::Latest,
            Err(error) => Update::Failed(format!("{error:#}")),
        };
        self.change(|status| status.update = found);
    }

    /// Blocking: downloads, then stops Silene so that it can be replaced.
    pub fn install_update(&self) {
        let Update::Available(release) = self.status().update else {
            return;
        };
        self.change(|status| status.update = Update::Downloading(release.version.clone()));
        match release.download(&self.settings.data, &self.install) {
            Ok(ready) => self.stop(Exit::Update(ready)),
            Err(error) => {
                self.change(|status| status.update = Update::Failed(format!("{error:#}")));
            }
        }
    }

    pub async fn look_for_updates_daily(self: Arc<Self>) {
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            if self.update_daily.load(Ordering::Relaxed) {
                let app = self.clone();
                tokio::task::spawn_blocking(move || app.look_for_update())
                    .await
                    .ok();
                tokio::time::sleep(Duration::from_secs(24 * 60 * 60)).await;
            }
        }
    }

    /// Serves until `stop`, then lets the requests under way finish.
    ///
    /// `private` is for who runs Silene, `public` for everyone.
    pub async fn serve(
        self: Arc<Self>,
        listener: TcpListener,
        private: Router,
        public: Router,
    ) -> Result<()> {
        let router = self.clone().router(private, public);
        let app = self.clone();
        let server = axum::serve(listener, router)
            .with_graceful_shutdown(async move { drop(app.stopped().await) })
            .into_future();
        tokio::select! {
            ended = server => ended?,
            () = async {
                self.stopped().await;
                tokio::time::sleep(Duration::from_secs(10)).await;
            } => tracing::warn!("a request did not finish in time"),
        }
        Ok(())
    }

    fn router(self: Arc<Self>, private: Router, public: Router) -> Router {
        let private =
            private.route_layer(middleware::from_fn_with_state(self.clone(), private_only));
        let local = Router::new()
            .route("/local/{what}", post(local))
            .with_state(self.clone());
        Router::new()
            .route("/health", get(|| async { "Silene\n" }))
            .merge(page::doorstep(self.clone()))
            .merge(local)
            .merge(private)
            .merge(public)
            .layer(middleware::from_fn_with_state(self, protect))
    }
}

async fn private_only(State(app): State<Arc<App>>, request: Request, next: Next) -> Response {
    if app.access.is_open(request.headers()) {
        next.run(request).await
    } else {
        page::closed(StatusCode::UNAUTHORIZED, false)
    }
}

/// Requests of the second launch and of the command line.
async fn local(
    State(app): State<Arc<App>>,
    axum::extract::Path(what): axum::extract::Path<String>,
    headers: HeaderMap,
) -> Result<String, StatusCode> {
    let given = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "));
    if !given.is_some_and(|given| same_secret(given, &app.running.secret)) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    match what.as_str() {
        "open" => app.open_browser(),
        "link" => return app.link().map_err(|_| StatusCode::INTERNAL_SERVER_ERROR),
        "quit" => app.stop(Exit::Quit),
        _ => return Err(StatusCode::NOT_FOUND),
    }
    Ok(String::new())
}

async fn protect(State(app): State<Arc<App>>, request: Request, next: Next) -> Response {
    let headers = request.headers();
    let text = |name| headers.get(name).and_then(|value| value.to_str().ok());
    let host = text(header::HOST).unwrap_or_default();
    // Another site may have its name lead to this computer.
    if app.at_login.is_some() {
        let port = app.running.address.port();
        if host != format!("127.0.0.1:{port}") && host != format!("localhost:{port}") {
            return StatusCode::MISDIRECTED_REQUEST.into_response();
        }
    }
    // The cookie is also sent by pages of the other ports of this address.
    let changes = !matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    );
    let from_elsewhere = text(header::ORIGIN).is_some_and(|origin| {
        let origin = origin.split_once("://").map_or("", |(_, host)| host);
        origin != host && !app.url().ends_with(&format!("://{origin}"))
    });
    if changes && from_elsewhere {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    for (name, value) in [
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; style-src 'self'; img-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'",
        ),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CACHE_CONTROL, "no-store"),
    ] {
        headers
            .entry(name)
            .or_insert(HeaderValue::from_static(value));
    }
    response
}

/// Listens on the given port, or for the desktop on the preferred port, else
/// on any free one.
pub fn listen(settings: &Settings, desktop: bool) -> Result<std::net::TcpListener> {
    let ip = if desktop {
        Ipv4Addr::LOCALHOST.into()
    } else {
        settings.address
    };
    let port = settings.port.unwrap_or(PREFERRED_PORT);
    let listener = match std::net::TcpListener::bind((ip, port)) {
        // Windows reserves some ports, and then says "permission denied".
        Err(error)
            if desktop
                && matches!(
                    error.kind(),
                    ErrorKind::AddrInUse | ErrorKind::PermissionDenied
                ) =>
        {
            tracing::info!(port, "port in use, taking another");
            std::net::TcpListener::bind((ip, 0))
        }
        other => other,
    }
    .with_context(|| {
        say!(
            "Impossible d'écouter sur {ip}, port {port}.",
            "Cannot listen on {ip}, port {port}."
        )
    })?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}
