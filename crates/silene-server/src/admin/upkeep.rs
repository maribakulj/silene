//! Looking after Silene itself: updates, backup, starting, stopping, erasing.

use super::{
    program::{Extras, Program, Reach},
    setup::{LARGEST_UPLOAD, Received, receive},
    state::AdminState,
    view::{Page, Posted, Trouble, go, name_of},
};
use axum::{
    Router,
    body::Body,
    extract::{DefaultBodyLimit, Multipart},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use minijinja::context;
use tokio_util::io::ReaderStream;

const HERE: &str = "/admin/maintenance";
const BROWSERS: &str = "/admin/maintenance#browsers";

pub fn router() -> Router<AdminState> {
    let restoring = post(restore).layer(DefaultBodyLimit::max(LARGEST_UPLOAD));
    Router::new()
        .route(HERE, get(show))
        .route("/admin/backup", post(backup))
        .route("/admin/restore", restoring)
        .route("/admin/reach", post(reach))
        .route("/admin/search-page", post(search_page))
        .route("/admin/login", post(at_login))
        .route("/admin/update/check", post(check))
        .route("/admin/update/install", post(install))
        .route("/admin/update/undo", post(undo))
        .route("/admin/update/daily", post(daily))
        .route("/admin/replaced/erase", post(erase_replaced))
        .route("/admin/browsers/keep", post(keep_browser))
        .route("/admin/browsers/forget", post(forget_browsers))
        .route("/admin/quit", post(quit))
        .route("/admin/erase", post(erase))
}

async fn show(page: Page, headers: HeaderMap) -> Response {
    page.run(move |page| {
        let program = &page.admin.0.program;
        let sent = page.admin.has_files()?;
        let (about, news) = (program.about(), program.news());
        let browsers = program.browsers(&headers).map(|all| {
            context! {
                here => all.iter().any(|b| b.here),
                all => all.iter().map(|b| context! {
                    id => &b.id, name => &b.name, used => page.when(b.used), here => b.here,
                }).collect::<Vec<_>>(),
            }
        });
        page.show(
            "maintenance.html",
            context! {
                program_version => about.version,
                data => about.data.display().to_string(),
                icon => about.icon,
                sent,
                nothing_yet => page.admin.sources()?.is_empty(),
                health => page.health()?,
                replaced => page.replaced(),
                at_login => about.at_login,
                network => about.reach == Reach::Network,
                url => about.public_url,
                search_page => page.admin.prefs().site.search_page,
                browsers,
                update => context! {
                    state => name_of(news.state),
                    version => news.version,
                    notes => news.notes,
                    page => news.page,
                    host => news.host,
                    daily => news.daily,
                    store => news.store,
                    previous => news.previous,
                },
            },
        )
    })
    .await
}

async fn backup(Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let made = page.admin.0.program.backup(Extras {
            pictures: fields.has("pictures"),
            files: fields.has("files"),
        });
        let (name, file) = made.map_err(Trouble::Told)?;
        let body = Body::from_stream(ReaderStream::new(tokio::fs::File::from_std(file)));
        let headers = [
            (header::CONTENT_TYPE, "application/zip".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
        ];
        Ok((headers, body).into_response())
    })
    .await
}

async fn restore(page: Page, form: Multipart) -> Response {
    let Received { file, .. } = match receive(&page, form).await {
        Ok(received) => received,
        Err(response) => return response,
    };
    page.run(move |page| {
        let program = page.only_desktop()?;
        let Some(file) = file else {
            return Err(Trouble::Said(StatusCode::BAD_REQUEST, "restore.missing"));
        };
        let waiting = page.admin.0.data.join(super::UPLOADS).join("restore.zip");
        file.replace(&waiting)?;
        let told = program.restore(&waiting);
        if told.is_err() {
            std::fs::remove_file(&waiting).ok();
        }
        told.map_err(Trouble::Told)?;
        page.message("restore.title", "restore.done")
    })
    .await
}

async fn reach(Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let reach = match fields.get("reach") {
            "network" => Reach::Network,
            _ => Reach::Computer,
        };
        let told = page.admin.0.program.set_reach(reach);
        told.map_err(Trouble::Told)?;
        page.admin.change(|p| p.reach_chosen = true)?;
        go(HERE)
    })
    .await
}

async fn search_page(Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        page.admin
            .change(|p| p.site.search_page = fields.has("on"))?;
        go("/admin/maintenance#search-page")
    })
    .await
}

async fn at_login(Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let told = page.admin.0.program.set_at_login(fields.has("on"));
        told.map_err(Trouble::Told)?;
        let from_home = fields.get("back") == "/admin";
        go(if from_home { "/admin" } else { HERE })
    })
    .await
}

async fn check(Posted { page, .. }: Posted) -> Response {
    page.run(|page| {
        page.admin.0.program.look_for_update();
        go(HERE)
    })
    .await
}

async fn install(Posted { page, .. }: Posted) -> Response {
    page.run(|page| {
        page.admin.0.program.install_update();
        go(HERE)
    })
    .await
}

async fn undo(Posted { page, .. }: Posted) -> Response {
    page.run(|page| {
        page.only_desktop()?.undo_update();
        page.message("undo.title", "undo.text")
    })
    .await
}

async fn daily(Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let told = page.admin.0.program.set_update_daily(fields.has("on"));
        told.map_err(Trouble::Told)?;
        go(HERE)
    })
    .await
}

async fn erase_replaced(Posted { page, .. }: Posted) -> Response {
    page.run(|page| {
        let told = page.admin.0.program.forget_replaced();
        told.map_err(Trouble::Told)?;
        go("/admin")
    })
    .await
}

async fn keep_browser(headers: HeaderMap, Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let program = &page.admin.0.program;
        let told = program.keep_browser(&headers, fields.get("name"));
        let cookie = told.map_err(Trouble::Told)?;
        Ok(([(header::SET_COOKIE, cookie)], go(BROWSERS)?).into_response())
    })
    .await
}

async fn forget_browsers(Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let which = fields.some("id");
        if which.is_none() && !fields.has("all") {
            return Err(Trouble::missing());
        }
        let told = page.admin.0.program.forget_browsers(which.as_deref());
        told.map_err(Trouble::Told)?;
        go(BROWSERS)
    })
    .await
}

async fn quit(Posted { page, .. }: Posted) -> Response {
    page.run(|page| {
        page.only_desktop()?.quit();
        page.message("quit.title", "quit.text")
    })
    .await
}

async fn erase(Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let program = page.only_desktop()?;
        if fields.get("word").to_lowercase() != page.say("erase.word") {
            return Err(Trouble::Said(StatusCode::BAD_REQUEST, "erase.wrong"));
        }
        program.erase();
        let text = if cfg!(target_os = "macos") {
            "erase.done.mac"
        } else {
            "erase.done"
        };
        page.message("erase.done.title", text)
    })
    .await
}

impl Page {
    /// A service is stopped, and removed, by whoever runs the server.
    fn only_desktop(&self) -> Result<&dyn Program, Trouble> {
        let program = &self.admin.0.program;
        if program.about().desktop {
            Ok(program.as_ref())
        } else {
            Err(Trouble::missing())
        }
    }
}
