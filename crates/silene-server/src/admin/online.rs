//! Putting the catalogue on the Internet. On a personal computer: why it takes
//! a server, what to ask for, and the file that moves what was prepared. On a
//! server: the name, what stands in the way, the certificate, the result.

use super::{
    program::{DomainReport, Finding, OnlineState, Reach},
    setup::{LARGEST_UPLOAD, Received, receive},
    state::{AdminState, Kept},
    view::{Page, Posted, Trouble, go},
};
use axum::{
    Router,
    extract::{DefaultBodyLimit, Multipart},
    http::StatusCode,
    response::Response,
    routing::{get, post},
};
use minijinja::{Value, context};
use silene_sources::config::Kind;
use std::sync::{Mutex, PoisonError};

const HERE: &str = "/admin/online";
const WRONG_NAME: [&str; 3] = ["not_a_name", "name_inside_only", REFUSED];
const REFUSED: &str = "refused";

/// The last name looked at, and what was found.
pub type Checked = Mutex<Option<DomainReport>>;

pub fn router() -> Router<AdminState> {
    let taking = post(take).layer(DefaultBodyLimit::max(LARGEST_UPLOAD));
    Router::new()
        .route(HERE, get(show))
        .route("/admin/online/check", post(check))
        .route("/admin/online/obtain", post(obtain))
        .route("/admin/online/certificate", post(certificate))
        .route("/admin/online/enter", post(enter))
        .route("/admin/online/off", post(off))
        .route("/admin/online/take", taking)
}

impl AdminState {
    fn checked(&self) -> Option<DomainReport> {
        let checked = self.0.checked.lock();
        checked.unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn set_checked(&self, report: Option<DomainReport>) {
        let checked = self.0.checked.lock();
        *checked.unwrap_or_else(PoisonError::into_inner) = report;
    }
}

/// What stays behind when the catalogue moves to another computer.
fn left_behind(kept: &Kept) -> Option<&'static str> {
    let connection = &kept.source.connection;
    if connection.credential.is_some() {
        return Some("online.left.account");
    }
    if kept.file.is_some() {
        return Some("online.left.file");
    }
    matches!(connection.kind, Kind::File | Kind::Folder).then_some("online.left.folder")
}

fn shown(finding: &Finding) -> Value {
    let Finding {
        text,
        remedy,
        blocks,
        ..
    } = finding.clone();
    context!(text, remedy, blocks)
}

async fn show(page: Page) -> Response {
    page.run(|page| {
        let admin = &page.admin;
        let program = &admin.0.program;
        let about = program.about();
        if about.desktop {
            let sources = admin.sources()?;
            let left: Vec<_> = sources
                .iter()
                .filter_map(|(key, kept)| {
                    let why = left_behind(kept)?;
                    Some(context!(name => page.name_of_source(key, kept), why))
                })
                .collect();
            let site = Some(admin.prefs().site.name).filter(|s| !s.is_empty());
            let site = site.unwrap_or_else(|| page.say("online.letter_site"));
            return page.show(
                "online_desktop.html",
                context! {
                    left,
                    published => !sources.is_empty(),
                    sent => admin.has_files()?,
                    // The server could not make them again without the folder.
                    pictures => sources.values().any(|k| k.source.connection.kind == Kind::Folder),
                    letter => page.say_with("x.online.letter", &[("site", &site)]),
                },
            );
        }
        let online = program.online();
        let checked = admin.checked().filter(|_| online.state == OnlineState::Off);
        let ready = checked.as_ref().is_some_and(DomainReport::is_ready);
        // Its terms are read before one agrees to them.
        let authority = ready.then(|| program.authority());
        let (authority, unreachable) = match authority {
            Some(Ok(authority)) => (Some(authority), None),
            Some(Err(said)) => (None, Some(said)),
            None => (None, None),
        };
        page.show(
            "online.html",
            context! {
                state => super::view::name_of(online.state),
                domain => online.domain,
                ends => online.ends.map(|at| page.when(at)),
                own => online.own_certificate,
                trouble => online.trouble.as_ref().map(shown),
                elsewhere => about.reach == Reach::Internet && online.state == OnlineState::Off,
                url => about.public_url,
                // Not for a name that nobody could make lead here.
                request => checked
                    .as_ref()
                    .filter(|c| !c.findings.iter().any(|f| WRONG_NAME.contains(&f.code.as_str())))
                    .map(|c| program.access_request(&c.domain)),
                checked => checked.as_ref().map(|c| context! {
                    domain => c.domain.clone(),
                    findings => c.findings.iter().map(shown).collect::<Vec<_>>(),
                }),
                ready,
                authority => authority.map(|a| context!(name => a.name, terms => a.terms)),
                unreachable,
                contact => admin.prefs().site.contact,
                published => admin.0.public.published(),
            },
        )
    })
    .await
}

async fn check(Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let program = page.only_server()?;
        let Some(domain) = fields.some("domain") else {
            return go(HERE);
        };
        let report = program.check_domain(&domain).unwrap_or_else(|said| {
            // Not a name at all: said beside it, like the rest.
            DomainReport {
                domain,
                findings: vec![Finding {
                    code: REFUSED.to_owned(),
                    blocks: true,
                    text: said,
                    remedy: String::new(),
                }],
                ..DomainReport::default()
            }
        });
        page.admin.set_checked(Some(report));
        go(HERE)
    })
    .await
}

impl Page {
    /// The name that was looked at, and that can be used.
    fn ready_domain(&self) -> Result<String, Trouble> {
        let checked = self.admin.checked().filter(DomainReport::is_ready);
        Ok(checked.ok_or_else(Trouble::missing)?.domain)
    }

    fn only_server(&self) -> Result<&dyn super::Program, Trouble> {
        let program = &self.admin.0.program;
        if program.about().desktop {
            Err(Trouble::missing())
        } else {
            Ok(program.as_ref())
        }
    }
}

async fn obtain(Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let program = page.only_server()?;
        let domain = page.ready_domain()?;
        if !fields.has("agreed") {
            return Err(Trouble::Said(StatusCode::BAD_REQUEST, "online.not_agreed"));
        }
        let contact = fields.some("contact");
        let asked = program.obtain(&domain, contact.as_deref(), true);
        asked.map_err(Trouble::Told)?;
        go(HERE)
    })
    .await
}

async fn certificate(Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let program = page.only_server()?;
        let domain = page.ready_domain()?;
        let (chain, key) = (fields.get("chain"), fields.get("key"));
        let used = program.use_certificate(&domain, chain.as_bytes(), key.as_bytes());
        used.map_err(Trouble::Told)?;
        go(HERE)
    })
    .await
}

/// The way to these pages at the public address: the session of this one is
/// worth nothing there.
async fn enter(Posted { page, .. }: Posted) -> Response {
    page.run(|page| {
        let address = page.only_server()?.way_in().map_err(Trouble::Told)?;
        page.show("online_enter.html", context!(address))
    })
    .await
}

async fn off(Posted { page, .. }: Posted) -> Response {
    page.run(|page| {
        page.only_server()?.go_offline().map_err(Trouble::Told)?;
        page.admin.set_checked(None);
        // Said here: the next page may have to be opened another way.
        page.message("online.is_off", "online.is_off_text")
    })
    .await
}

/// What was prepared on another computer takes the place of what is here.
async fn take(page: Page, form: Multipart) -> Response {
    let Received { file, .. } = match receive(&page, form).await {
        Ok(received) => received,
        Err(response) => return response,
    };
    page.run(move |page| {
        let program = page.only_server()?;
        let Some(file) = file else {
            return Err(Trouble::Said(StatusCode::BAD_REQUEST, "restore.missing"));
        };
        let waiting = page.admin.0.data.join(super::UPLOADS).join("transfer.zip");
        file.replace(&waiting)?;
        let told = program.import(&waiting);
        if told.is_err() {
            std::fs::remove_file(&waiting).ok();
        }
        told.map_err(Trouble::Told)?;
        page.message("online.take", "online.taken")
    })
    .await
}
