//! The first page. The assistant will take its place; what it does stays in
//! `App`.

use std::sync::atomic::Ordering;
use std::sync::{Arc, LazyLock};

use anyhow::Result;
use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Form, Router};
use minijinja::{Environment, Value, context};
use serde::Deserialize;
use tokio::task::spawn_blocking;
use tokio_util::io::ReaderStream;

use crate::app::{App, Exit, Update};
use crate::config::save_preference;
use crate::lang::Lang;
use crate::{VERSION, backup, say, update};

const TEMPLATES: [(&str, &str); 4] = [
    ("layout.html", include_str!("page/layout.html")),
    ("closed.html", include_str!("page/closed.html")),
    ("home.html", include_str!("page/home.html")),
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
            ([(header::SET_COOKIE, cookie)], Redirect::to("/")).into_response()
        }
        None => closed(StatusCode::FORBIDDEN, true),
    }
}

pub fn private(app: Arc<App>) -> Router {
    let router = Router::new()
        .route("/", get(home))
        .route("/language", post(language))
        .route("/backup", post(download_backup))
        .route("/update/daily", post(update_daily))
        .route("/update/check", post(update_check))
        .route("/update/install", post(update_install));
    let router = if app.at_login.is_some() {
        router
            .route("/update/undo", post(update_undo))
            .route("/login", post(at_login))
            .route("/quit", post(quit))
            .route("/erase", post(erase))
    } else {
        router
    };
    router.with_state(app)
}

struct Failure(anyhow::Error);

impl<E: Into<anyhow::Error>> From<E> for Failure {
    fn from(error: E) -> Self {
        Self(error.into())
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let title = say!("Cela n'a pas marché", "That did not work");
        let page = message(&title, &format!("{:#}", self.0));
        (StatusCode::INTERNAL_SERVER_ERROR, Html(page)).into_response()
    }
}

async fn home(State(app): State<Arc<App>>) -> Html<String> {
    let status = app.status();
    let (state, version, detail, page) = match &status.update {
        Update::Unknown => ("unknown", None, None, None),
        Update::Latest => ("latest", None, None, None),
        Update::Available(release) if release.installs_on(&app.install) => (
            "available",
            Some(release.version.to_string()),
            Some(notes(release)),
            Some(&release.page),
        ),
        Update::Available(release) => (
            "elsewhere",
            Some(release.version.to_string()),
            Some(notes(release)),
            Some(&release.page),
        ),
        Update::Downloading(version) => ("downloading", Some(version.to_string()), None, None),
        Update::Failed(error) => ("failed", None, Some(error.clone()), None),
    };
    let host = reqwest::Url::parse(&app.settings.update_url)
        .ok()
        .and_then(|url| url.host_str().map(ToOwned::to_owned));
    let previous =
        update::previous(&app.settings.data).map(|previous| previous.version.to_string());
    Html(render(
        "home.html",
        context! {
            version => VERSION,
            url => app.url(),
            data => app.settings.data.display().to_string(),
            desktop => app.at_login.is_some(),
            icon => status.icon,
            at_login => app.starts_at_login(),
            update => context! {
                state,
                version,
                detail,
                page,
                host,
                daily => app.update_daily.load(Ordering::Relaxed),
                // The Store brings the new versions by itself.
                store => app.install == crate::install::Install::Store,
                previous,
            },
        },
    ))
}

fn notes(release: &update::Release) -> String {
    match Lang::current() {
        Lang::Fr => release.notes.fr.clone(),
        Lang::En => release.notes.en.clone(),
    }
}

#[derive(Deserialize)]
struct Language {
    language: Lang,
}

async fn language(
    State(app): State<Arc<App>>,
    Form(form): Form<Language>,
) -> Result<Redirect, Failure> {
    save_preference(&app.settings.data, |layer| {
        layer.language = Some(form.language)
    })?;
    form.language.make_current();
    app.change(|_| ());
    Ok(Redirect::to("/"))
}

/// A checkbox: absent when not ticked.
#[derive(Deserialize)]
struct Tick {
    on: Option<String>,
}

async fn at_login(
    State(app): State<Arc<App>>,
    Form(form): Form<Tick>,
) -> Result<Redirect, Failure> {
    spawn_blocking(move || app.set_at_login(form.on.is_some())).await??;
    Ok(Redirect::to("/"))
}

async fn update_daily(
    State(app): State<Arc<App>>,
    Form(form): Form<Tick>,
) -> Result<Redirect, Failure> {
    let daily = form.on.is_some();
    save_preference(&app.settings.data, |layer| layer.update.daily = Some(daily))?;
    app.update_daily.store(daily, Ordering::Relaxed);
    Ok(Redirect::to("/"))
}

async fn update_check(State(app): State<Arc<App>>) -> Result<Redirect, Failure> {
    spawn_blocking(move || app.look_for_update()).await?;
    Ok(Redirect::to("/"))
}

async fn update_install(State(app): State<Arc<App>>) -> Redirect {
    // Not awaited: the page shows that the download is under way.
    spawn_blocking(move || app.install_update());
    Redirect::to("/")
}

async fn update_undo(State(app): State<Arc<App>>) -> Html<String> {
    app.stop(Exit::RollBack);
    Html(message(
        &say!(
            "Retour à la version précédente",
            "Going back to the previous version"
        ),
        &say!(
            "Silene s'arrête, puis se rouvre dans une nouvelle page.",
            "Silene stops, then opens again in a new page."
        ),
    ))
}

async fn download_backup(State(app): State<Arc<App>>) -> Result<Response, Failure> {
    let file = spawn_blocking(move || {
        let folder = backup::folder(&app.settings.data);
        crate::instance::create_private_dir(&folder)?;
        let path = folder.join(format!("{}.zip", crate::access::secret()?));
        backup::make(
            &app.settings.data,
            app.settings.config.as_deref(),
            false,
            &path,
        )?;
        let file = std::fs::File::open(&path)?;
        // Its content stays readable until the file is closed.
        std::fs::remove_file(&path)?;
        anyhow::Ok(file)
    })
    .await??;
    let disposition = format!("attachment; filename=\"{}\"", backup::file_name(""));
    let body = Body::from_stream(ReaderStream::new(tokio::fs::File::from_std(file)));
    Ok((
        [
            (header::CONTENT_TYPE, "application/zip".to_owned()),
            (header::CONTENT_DISPOSITION, disposition),
        ],
        body,
    )
        .into_response())
}

async fn quit(State(app): State<Arc<App>>) -> Html<String> {
    app.stop(Exit::Quit);
    Html(message(
        &say!("Silene est arrêté", "Silene has stopped"),
        &say!(
            "Vous pouvez fermer cette page. Pour reprendre, ouvrez Silene comme la première fois.",
            "You can close this page. To resume, open Silene as you did the first time."
        ),
    ))
}

#[derive(Deserialize)]
struct Erase {
    word: String,
}

/// The word that confirms, in the language of the page.
pub fn erase_word() -> String {
    say!("effacer", "erase")
}

async fn erase(State(app): State<Arc<App>>, Form(form): Form<Erase>) -> Response {
    if form.word.trim().to_lowercase() != erase_word() {
        let page = message(
            &say!("Rien n'a été effacé", "Nothing was erased"),
            &say!(
                "Le mot de confirmation n'est pas le bon.",
                "The confirmation word is not the right one."
            ),
        );
        return (StatusCode::BAD_REQUEST, Html(page)).into_response();
    }
    app.stop(Exit::Erase);
    Html(message(
        &say!("Données effacées", "Data erased"),
        &if cfg!(target_os = "macos") {
            say!(
                "Silene s'arrête. Il ne reste qu'à mettre l'application Silene à la corbeille.",
                "Silene is stopping. All that is left is to move the Silene application to the bin."
            )
        } else {
            say!(
                "Silene s'arrête. Vous pouvez maintenant le désinstaller.",
                "Silene is stopping. You can now uninstall it."
            )
        },
    ))
    .into_response()
}
