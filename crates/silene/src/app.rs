//! A Silene that runs: what the page, the icon and the second launch act on.

use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use anyhow::{Context, Result};
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use semver::Version;
use tokio::net::TcpListener;
use tokio::sync::watch;

use crate::access::{Access, same_secret, secret};
use crate::backup::{self, Origin};
use crate::browsers::{Answer, Browsers};
use crate::config::{PREFERRED_PORT, Settings};
use crate::install::Install;
use crate::instance::Running;
use crate::login::AtLogin;
use crate::online::{Ask, Front};
use crate::update::{self, Ready, Release};
use crate::{logs, notice, page, say};

/// Longer, and the person wonders whether anything happened.
const BROWSER_OPENS_IN: Duration = Duration::from_secs(30);

pub struct App {
    pub settings: Settings,
    pub install: Install,
    pub access: Access,
    /// `None` for the desktop.
    pub browsers: Option<Browsers>,
    /// `None` for a server.
    pub at_login: Option<AtLogin>,
    pub update_daily: AtomicBool,
    pub log_days: AtomicU32,
    pub front: Arc<Front>,
    pub running: Running,
    status: watch::Sender<Status>,
    /// What the end waits for; empty once it is over.
    step: Mutex<&'static str>,
}

/// How long the end may take: more than the sum of what it waits for.
pub const END: Duration = Duration::from_secs(35);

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
    /// The backup to put in place.
    Restore(PathBuf, Origin),
}

impl App {
    pub fn new(
        settings: Settings,
        install: Install,
        at_login: Option<AtLogin>,
        address: SocketAddr,
    ) -> Result<Arc<Self>> {
        let running = Running {
            address,
            secret: secret()?,
        };
        running.write(&settings.data)?;
        Ok(Arc::new(Self {
            access: Access::new(address.port(), &settings.data),
            browsers: at_login
                .is_none()
                .then(|| Browsers::new(address.port(), &settings.data)),
            update_daily: settings.update_daily.into(),
            log_days: settings.log_days.into(),
            front: Front::new(&settings.data, &settings.online),
            settings,
            install,
            at_login,
            running,
            status: watch::Sender::new(Status::default()),
            step: Mutex::new("the icon"),
        }))
    }

    /// The address people use, without a final slash.
    pub fn url(&self) -> String {
        if let Some(url) = self.front.url() {
            return url;
        }
        match &self.settings.public_url {
            Some(url) => url.trim_end_matches('/').to_owned(),
            None => format!("http://{}", self.running.local()),
        }
    }

    /// Browsers must come by HTTPS, but for an administrator who comes from
    /// this computer, or through an SSH tunnel to it.
    pub fn wants_encryption(&self, headers: &HeaderMap) -> bool {
        let host = headers
            .get(header::HOST)
            .and_then(|host| host.to_str().ok());
        let name = host.map_or("", |host| {
            host.rsplit_once(':').map_or(host, |parts| parts.0)
        });
        self.url().starts_with("https://") && !["localhost", "127.0.0.1", "[::1]"].contains(&name)
    }

    pub fn port(&self) -> u16 {
        self.running.address.port()
    }

    /// Opens the private pages, once.
    pub fn link(&self) -> Result<String> {
        Ok(format!(
            "{}/enter?code={}",
            self.url(),
            self.access.new_code()?
        ))
    }

    /// Opens the page, and says how to reach it by hand if nothing came: no
    /// browser, or one that stops at a question of its own. The other accounts
    /// of this computer can read the address: its code is no use to them.
    pub fn open_browser(self: &Arc<Self>) {
        let app = self.clone();
        std::thread::spawn(move || {
            let code = match app.access.new_code_for_us() {
                Ok(code) => code,
                Err(error) => return tracing::error!(%error, "no code"),
            };
            let page = format!("http://{}", app.running.local());
            let link = format!("{page}/enter?code={code}");
            let opened = match &app.settings.browser {
                Some(browser) => Command::new(browser).arg(link).spawn().map(drop),
                None => open::that_detached(link),
            };
            match opened {
                Ok(()) => std::thread::sleep(BROWSER_OPENS_IN),
                // Not its words, which may hold the address and its code.
                Err(error) => {
                    let (kind, system) = (error.kind(), error.raw_os_error());
                    tracing::warn!(%kind, system, "no browser could be started");
                }
            }
            if app.access.is_unspent(&code) && app.status().exit.is_none() {
                tracing::warn!("the browser did not open the page");
                // Only this screen shows this one.
                if let Ok(code) = app.access.new_code() {
                    notice::no_browser(&page, &code);
                }
            }
        });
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

    pub fn waits_for(&self, step: &'static str) {
        *self.step.lock().unwrap_or_else(PoisonError::into_inner) = step;
    }

    /// Asked to stop, the process ends whatever happens: as long as it lives,
    /// Silene can neither be opened again nor updated.
    pub async fn bound_the_end(self: Arc<Self>) {
        self.stopped().await;
        tracing::info!("stopping");
        std::thread::spawn(move || {
            std::thread::sleep(END);
            let step = *self.step.lock().unwrap_or_else(PoisonError::into_inner);
            if !step.is_empty() {
                tracing::error!(step, "the end took too long");
                std::process::exit(1);
            }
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

    /// Blocking: contacts the update address. Without a key, nothing that came
    /// from there could be believed.
    pub fn look_for_update(&self) {
        if self.settings.update_key.is_none() {
            return;
        }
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
        if self.settings.update_key.is_none() {
            return;
        }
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

    /// Makes the backup of the day, and erases what was kept long enough.
    pub async fn tend_data(self: Arc<Self>) {
        // A personal computer does not always have room for one a day.
        let daily = self.settings.backup_daily;
        let daily = daily.unwrap_or(self.at_login.is_none());
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            let app = self.clone();
            let tended = move || {
                let settings = &app.settings;
                if daily && let Err(error) = backup::make_daily(settings) {
                    tracing::error!("no backup today: {error:#}");
                }
                if let Err(error) =
                    logs::forget(&settings.data, app.log_days.load(Ordering::Relaxed))
                {
                    tracing::error!("old logs are still there: {error:#}");
                }
                let forgotten = backup::forget_replaced(&settings.data, backup::KEPT);
                if let Err(error) = forgotten {
                    tracing::error!("what was replaced is still there: {error:#}");
                }
                if let Err(error) = update::forget_backups(&settings.data) {
                    tracing::error!("the backups of old updates are still there: {error:#}");
                }
            };
            tokio::task::spawn_blocking(tended).await.ok();
            tokio::time::sleep(Duration::from_secs(60 * 60)).await;
        }
    }

    /// Serves until Silene must stop, then lets the requests under way finish.
    ///
    /// `private` is for who runs Silene, `public` for everyone. The public
    /// address of a personal computer only shows the latter.
    pub async fn serve(
        self: Arc<Self>,
        listener: TcpListener,
        private: Router,
        public: Router,
    ) -> Result<()> {
        let pages = self.clone().pages(private, public.clone());
        let shown = match self.at_login {
            Some(_) => public,
            None => pages.clone(),
        };
        let local = Router::new()
            .route("/local/online", post(online))
            .route("/local/{what}", post(local))
            .route_layer(middleware::from_fn_with_state(self.clone(), same_user_only))
            .with_state(self.clone());
        let stop = async { drop(self.stopped().await) };
        let (served, ()) = tokio::join!(
            silene_server::serve(listener, pages.merge(local), stop),
            self.front.run(shown, self.stopped()),
        );
        Ok(served?)
    }

    fn pages(self: Arc<Self>, private: Router, public: Router) -> Router {
        let private =
            private.route_layer(middleware::from_fn_with_state(self.clone(), private_only));
        Router::new()
            .route("/health", get(|| async { "Silene\n" }))
            .merge(page::doorstep(self.clone()))
            .merge(private)
            .merge(public)
            .layer(middleware::from_fn_with_state(self, protect))
    }
}

async fn private_only(State(app): State<Arc<App>>, request: Request, next: Next) -> Response {
    let headers = request.headers();
    let kept = app.browsers.as_ref().map_or(Answer::Closed, |browsers| {
        browsers.admits(headers, app.wants_encryption(headers), now())
    });
    let renewed = match kept {
        Answer::Closed if app.access.is_open(headers) => None,
        Answer::Closed => return page::closed(&app, headers, StatusCode::UNAUTHORIZED),
        // Its access is the one that can be taken away.
        Answer::Open | Answer::Renewed(_) => {
            app.access.close(headers);
            match kept {
                Answer::Renewed(cookie) => Some(cookie),
                _ => None,
            }
        }
    };
    let mut response = next.run(request).await;
    if let Some(cookie) = renewed {
        response.headers_mut().append(header::SET_COOKIE, cookie);
    }
    response
}

/// In seconds since 1970.
pub fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

/// The second launch and the command line read the secret in the data folder.
async fn same_user_only(State(app): State<Arc<App>>, request: Request, next: Next) -> Response {
    let local = app.running.local().to_string();
    // A client does not write the usual port.
    let local = local.strip_suffix(":80").unwrap_or(&local);
    let host = request.headers().get(header::HOST);
    // A web server in front passes on the public name.
    if host.is_none_or(|host| host.as_bytes() != local.as_bytes()) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let given = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "));
    if given.is_some_and(|given| same_secret(given, &app.running.secret)) {
        next.run(request).await
    } else {
        StatusCode::UNAUTHORIZED.into_response()
    }
}

async fn online(State(app): State<Arc<App>>, Json(ask): Json<Ask>) -> Response {
    Json(app.front.clone().answer(ask).await).into_response()
}

async fn local(
    State(app): State<Arc<App>>,
    axum::extract::Path(what): axum::extract::Path<String>,
) -> Result<String, StatusCode> {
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
