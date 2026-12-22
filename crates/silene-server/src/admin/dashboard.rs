//! The page of every day: is it published, what was read, what is wrong and
//! the one thing to do about it.

use super::{
    draft::Draft,
    preview::code_named,
    program::Reach,
    setup::{LARGEST_UPLOAD, Received, receive},
    state::{AdminState, Kept},
    view::{Page, Posted, Trouble, go, name_of, seen},
};
use crate::{Language, Warning};
use axum::{
    Router,
    extract::{DefaultBodyLimit, Multipart, Path, Query},
    http::{HeaderMap, StatusCode},
    response::Response,
    routing::{get, post},
};
use minijinja::{Value, context};
use serde::Deserialize;
use silene_sources::{config::Kind, failure::Code, sync::Request};
use std::{collections::BTreeSet, time::Duration};

const PATIENCE: Duration = Duration::from_secs(5);

pub fn router() -> Router<AdminState> {
    let sending = post(send_again).layer(DefaultBodyLimit::max(LARGEST_UPLOAD));
    Router::new()
        .route("/admin", get(home))
        .route("/admin/restored", get(restored).post(agree))
        .route("/admin/pause", post(pause))
        .route("/admin/contact", post(contact))
        .route("/admin/open", post(open))
        .route("/admin/s/{key}/read", post(read))
        .route("/admin/s/{key}/accept", post(accept))
        .route("/admin/s/{key}/keep", post(keep))
        .route("/admin/s/{key}/change", post(change))
        .route("/admin/s/{key}/remove", get(ask_remove).post(remove))
        .route("/admin/s/{key}/replace", get(ask_replace).merge(sending))
}

impl Page {
    /// "3 hours ago", "in 5 minutes": this computer's clock says enough, no
    /// time zone is involved.
    pub(super) fn when(&self, at: i64) -> String {
        let away = at.saturating_sub(self.admin.store().now());
        let side = if away > 0 { "in" } else { "ago" };
        let minutes = away.unsigned_abs() / 60;
        let (unit, n) = match minutes {
            0 => return self.say(&format!("time.{side}.now")),
            1..60 => ("minutes", minutes),
            60..2880 => ("hours", (minutes + 30) / 60),
            _ => ("days", (minutes + 720) / 1440),
        };
        self.say_with(&format!("time.{side}.{unit}"), &[("n", &n.to_string())])
    }

    /// When the copy of what a backup replaced is erased.
    pub(super) fn replaced(&self) -> Option<String> {
        let until = self.admin.0.program.replaced_until()?;
        Some(self.when(until))
    }

    pub(super) fn date(&self, at: i64) -> String {
        let text = silene_store::rfc3339(at);
        self.written(text.get(..10).unwrap_or_default())
    }

    /// "2027-01-21" as "21 janvier 2027".
    pub(super) fn written(&self, date: &str) -> String {
        let mut parts = date.split('-');
        let mut part = || parts.next().unwrap_or_default().trim_start_matches('0');
        let (year, month, day) = (part(), part(), part());
        let first = self.language == Language::French && day == "1";
        let month = self.say(&format!("month.{month}"));
        format!("{day}{} {month} {year}", if first { "er" } else { "" })
    }

    fn card(&self, kept: &Kept) -> Result<Value, Trouble> {
        let admin = &self.admin;
        let source = &kept.source;
        let key = &source.key;
        let outcome = admin.outcome(key)?.unwrap_or_default();
        let seen = seen(&outcome);
        let state = admin.store().source_state(key)?;
        let reading = admin.progress(key);
        let closed = state.as_ref().and_then(|s| s.closed);
        let silent = admin.silent(kept, &outcome).map(|s| {
            context! {
                since => self.date(s.since),
                until => s.shown_until.map(|at| self.date(at)),
            }
        });
        // Nothing reads it by itself: how old it is matters more.
        let on_demand = source.schedule.every_minutes == 0;
        let lacks_file = admin.lacks_file(kept);
        let failure = outcome.failure.filter(|(name, _)| {
            let told = lacks_file && name == Code::FileMissing.name();
            !outcome.settled && !told
        });
        let problem = failure.map(|(name, detail)| {
            let code = code_named(&name);
            let action = match code {
                Code::Shrunk => "shrunk",
                Code::HiddenLost => "lost",
                Code::NewColumn | Code::ColumnGone => "columns",
                Code::AccessDenied | Code::MissingSecret | Code::InsecureCredentials => "account",
                Code::Busy | Code::NoSpace | Code::Store => "read",
                _ if kept.file.is_some() => "replace",
                _ => "read",
            };
            context!(text => self.code(code), code => name, detail, action)
        });
        let report = outcome.report.unwrap_or_default();
        let asks: Vec<Value> = super::columns::unanswered(source, &report)
            .into_iter()
            .map(|(column, values)| context!(column, values => values.join(" · ")))
            .collect();
        let refused: Vec<Value> = report
            .refused
            .iter()
            .map(|(why, count)| context!(why => why.as_str(), count => *count))
            .collect();
        Ok(context! {
            key,
            name => self.name_of_source(key, kept),
            software => &kept.software,
            file => &kept.file,
            lacks_file,
            closed,
            silent,
            trade => name_of(source.domain),
            records => state.map_or(0, |s| s.records),
            direct => source.connection.options.direct,
            last => outcome.succeeded.map(|at| if on_demand { self.date(at) } else { self.when(at) }),
            next => admin.next_reading(kept).map(|at| self.when(at)),
            reading => reading.map(|p| context!(read => p.report.read, total => p.report.announced)),
            held => admin.prefs().held.contains_key(key),
            problem,
            seen,
            asks,
            lost => self.lost_ones(key, &report.lost)?,
            // One sent to take the place of the file waits for an answer.
            newer => admin.newer_file(kept).is_some_and(|file| file.is_file()),
            refused,
            failed => report.failed,
            words => report
                .unknown_parts
                .iter()
                .map(|(word, n)| context!(word, n))
                .collect::<Vec<_>>(),
            no_picture => report.pictures_failed,
            draft => admin.draft(key)?.is_some(),
        })
    }
}

impl Page {
    /// Its own name, else that of its file, of its folder or of its site.
    pub(super) fn name_of_source(&self, key: &str, kept: &Kept) -> String {
        let source = &kept.source;
        if !source.name.is_empty() {
            return source.name.clone();
        }
        let address = source.connection.address.trim_end_matches(['/', '\\']);
        let last = match source.connection.kind {
            Kind::File | Kind::Folder => address.rsplit(['/', '\\']).next(),
            _ => address
                .split("://")
                .nth(1)
                .and_then(|a| a.split('/').next()),
        };
        let last = last.filter(|l| !l.is_empty()).unwrap_or(key);
        kept.file.clone().unwrap_or_else(|| last.to_owned())
    }
}

async fn home(page: Page, headers: HeaderMap) -> Response {
    page.run(move |page| {
        let admin = &page.admin;
        let prefs = admin.prefs();
        let sources = admin.sources()?;
        let drafts = admin.drafts()?;
        let waits = admin.waits_for_an_answer();
        if waits && !sources.is_empty() {
            return go("/admin/restored");
        }
        if sources.is_empty() {
            if admin.restored()?.is_some_and(|asked| !asked.forgotten) {
                // All of it was removed: nothing is left to agree to. What was
                // hidden and is forgotten is asked about with a catalogue.
                admin.confirm_restored()?;
            }
            // The first time: the language, then straight to the question.
            return go(match (&prefs.language, drafts.last()) {
                (None, _) => "/admin/language".to_owned(),
                (_, Some((key, _))) => format!("/admin/s/{key}"),
                _ => "/admin/new".to_owned(),
            });
        }
        let cards = sources.values().map(|s| page.card(s));
        let cards = cards.collect::<Result<Vec<_>, _>>()?;
        let begun: Vec<Value> = drafts
            .iter()
            .filter(|(key, _)| !sources.contains_key(key))
            .map(|(key, draft)| context!(key, name => draft.file.as_ref().unwrap_or(&draft.typed)))
            .collect();
        let mut total = 0;
        for key in sources.keys() {
            total += admin.store().source_state(key)?.map_or(0, |s| s.records);
        }
        // Asked at each visit: nobody here counts what they hold.
        let direct = !admin.0.public.settings().direct.is_empty();
        let about = admin.0.program.about();
        let browsers = admin.0.program.browsers(&headers);
        let state = if !prefs.open {
            "paused"
        } else if !prefs.held.is_empty() {
            "held"
        } else if admin.is_all_silent()? {
            "silent"
        } else if total == 0 && !direct {
            "empty"
        } else {
            "open"
        };
        let mut trades: BTreeSet<String> =
            sources.values().map(|s| name_of(s.source.domain)).collect();
        let trade = trades.pop_first().filter(|_| trades.is_empty());
        page.show(
            "dashboard.html",
            context! {
                state,
                total,
                trade => trade.unwrap_or_else(|| "general".to_owned()),
                sources => cards,
                begun,
                replaced => page.replaced(),
                little_room => page.little_room(),
                url => about.public_url,
                reach => name_of(about.reach),
                // Portals ask for it; they cannot come to this computer alone.
                no_contact => about.reach != Reach::Computer
                    && admin.0.public.settings().warnings().contains(&Warning::NoContact),
                at_login => about.at_login,
                may_keep => browsers.is_some_and(|all| !all.iter().any(|b| b.here)),
                // The page follows a reading by itself.
                moving => sources.keys().any(|k| admin.progress(k).is_some()),
            },
        )
    })
    .await
}

async fn contact(Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        page.admin
            .change(|p| p.site.contact = fields.some("contact"))?;
        go("/admin")
    })
    .await
}

async fn pause(Posted { page, .. }: Posted) -> Response {
    page.run(|page| {
        page.admin.change(|p| p.open = false)?;
        go("/admin")
    })
    .await
}

async fn open(Posted { page, .. }: Posted) -> Response {
    page.run(|page| {
        page.admin.change(|p| p.open = true)?;
        go("/admin")
    })
    .await
}

impl Page {
    pub(super) fn read_now(&self, key: &str, request: Request) -> Result<Response, Trouble> {
        if self.admin.source(key)?.is_none() {
            return Err(Trouble::missing());
        }
        self.admin.read(key, request);
        self.admin.wait_for_reading(key, PATIENCE);
        go("/admin")
    }
}

async fn read(Path(key): Path<String>, Posted { page, .. }: Posted) -> Response {
    page.run(move |page| page.read_now(&key, Request::default()))
        .await
}

/// Most records have gone, and the person says that it is right.
async fn accept(Path(key): Path<String>, Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let outcome = page.admin.outcome(&key)?.unwrap_or_default();
        let failure = outcome.failure.as_ref();
        let lost = failure.is_some_and(|f| f.0 == Code::HiddenLost.name());
        if lost && fields.get("looked") != "yes" {
            return Err(Trouble::Said(StatusCode::BAD_REQUEST, "lost.missing"));
        }
        if fields.get("seen") != seen(&outcome) {
            return go("/admin");
        }
        let request = Request {
            allow_shrink: !lost,
            allow_lost: match lost {
                true => outcome
                    .report
                    .unwrap_or_default()
                    .lost
                    .into_iter()
                    .collect(),
                false => BTreeSet::new(),
            },
            ..Request::default()
        };
        page.read_now(&key, request)
    })
    .await
}

/// It is not right: what is published stays, and the next reading will tell.
async fn keep(Path(key): Path<String>, Posted { page, .. }: Posted) -> Response {
    page.run(move |page| {
        if page.admin.drop_newer_file(&key) {
            // What is said of the catalogue is about the former file again.
            return page.read_now(&key, Request::default());
        }
        page.admin.settle_question(&key)?;
        go("/admin")
    })
    .await
}

impl Page {
    /// The draft of a source in force, with what its last reading met.
    fn begin_change(&self, key: &str, kept: &Kept) -> Result<(), Trouble> {
        let mut draft = match self.admin.draft(key)? {
            Some(draft) => draft,
            None => Draft::of(kept),
        };
        let report = self.admin.outcome(key)?.and_then(|o| o.report);
        let report = report.unwrap_or_default();
        draft.words = report.unknown_parts;
        draft.unanswered = report.unanswered;
        let newer = self.admin.newer_file(kept).filter(|file| file.is_file());
        if let Some((file, source)) = newer.zip(draft.source.as_mut()) {
            // The questions are about the file that waits for the answers.
            source.connection.address = file.to_string_lossy().into_owned();
        }
        Ok(self.admin.set_draft(key, &draft)?)
    }

    /// The records hidden one by one among `lost`, with what was said of them.
    pub(super) fn lost_ones(&self, key: &str, lost: &[String]) -> Result<Vec<Value>, Trouble> {
        let hidden = self.admin.store().hidden()?.into_iter();
        let hidden = hidden.filter(|h| h.source == key && lost.contains(&h.record));
        Ok(hidden
            .map(|h| context!(record => h.record, reason => h.reason))
            .collect())
    }
}

/// Opens the answers of a source in force, in a draft.
async fn change(Path(key): Path<String>, Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let kept = page.admin.source(&key)?.ok_or_else(Trouble::missing)?;
        if page.admin.lacks_file(&kept) {
            return go(format!("/admin/s/{key}/replace?change=1"));
        }
        page.begin_change(&key, &kept)?;
        go(match fields.get("to") {
            "account" => format!("/admin/s/{key}/account"),
            "people" => format!("/admin/s/{key}/people"),
            "columns" => format!("/admin/s/{key}/columns"),
            "expert" => format!("/admin/expert/s/{key}"),
            _ => format!("/admin/s/{key}/review"),
        })
    })
    .await
}

/// What a backup or a transfer would make public that is not today.
async fn restored(page: Page) -> Response {
    page.run(|page| {
        let Some(asked) = page.admin.restored()? else {
            return go("/admin");
        };
        let kept = page.admin.sources()?;
        let sources: Vec<Value> = asked
            .sources
            .iter()
            .filter_map(|s| Some((s, kept.get(&s.key)?)))
            .map(|(s, kept)| {
                let trade = kept.source.domain;
                let fields = s.fields.iter().map(|f| page.field_label(f, trade));
                context! {
                    key => &s.key,
                    name => page.name_of_source(&s.key, kept),
                    address => kept.file.as_ref().unwrap_or(&s.address),
                    trade => name_of(trade),
                    fields => fields.collect::<Vec<_>>(),
                    looser => s.looser,
                    records => s.records,
                    new_records => s.new_records,
                }
            })
            .collect();
        page.show(
            "restored.html",
            context!(sources, forgotten => asked.forgotten),
        )
    })
    .await
}

async fn agree(Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let forgotten = page.admin.restored()?.is_some_and(|asked| asked.forgotten);
        if forgotten && fields.get("looked") != "yes" {
            return Err(Trouble::Said(StatusCode::BAD_REQUEST, "lost.missing"));
        }
        page.admin.change(|p| p.open = true)?;
        page.admin.confirm_restored()?;
        go("/admin")
    })
    .await
}

async fn ask_remove(page: Page, Path(key): Path<String>) -> Response {
    page.run(move |page| {
        let kept = page.admin.source(&key)?.ok_or_else(Trouble::missing)?;
        page.show("remove.html", context!(source => page.card(&kept)?))
    })
    .await
}

async fn remove(Path(key): Path<String>, Posted { page, .. }: Posted) -> Response {
    page.run(move |page| {
        page.admin.withdraw(&key)?;
        go("/admin")
    })
    .await
}

#[derive(Deserialize)]
struct Replacing {
    /// The person wanted to change what is published.
    #[serde(default)]
    change: Option<String>,
}

async fn ask_replace(
    page: Page,
    Path(key): Path<String>,
    Query(asked): Query<Replacing>,
) -> Response {
    page.run(move |page| {
        let kept = page.admin.source(&key)?.ok_or_else(Trouble::missing)?;
        let lacks_file = page.admin.lacks_file(&kept);
        let change = asked.change.is_some();
        page.show(
            "replace.html",
            context!(key, file => kept.file, lacks_file, change),
        )
    })
    .await
}

/// A newer export takes the place of the file, and is read under the same
/// rules: a new column is not published by itself.
async fn send_again(page: Page, Path(key): Path<String>, form: Multipart) -> Response {
    let Received { file, fields } = match receive(&page, form).await {
        Ok(received) => received,
        Err(response) => return response,
    };
    page.run(move |page| {
        let mut kept = page.admin.source(&key)?.ok_or_else(Trouble::missing)?;
        // Only a file Silene keeps is replaced: never one of the person's own.
        let name = kept.own_file().ok_or_else(Trouble::missing)?;
        let change = fields.has("change");
        let Some(file) = file else {
            let lacks_file = page.admin.lacks_file(&kept);
            return page.show(
                "replace.html",
                context!(key, file => kept.file, lacks_file, change, missing => true),
            );
        };
        let path = page.admin.uploads(&key).join(name);
        let address = path.to_string_lossy();
        if kept.source.connection.address != address {
            // Restored from another computer's backup.
            kept.source.connection.address = address.into_owned();
            page.admin.set_source(&kept)?;
        }
        // One under way reads the file that this one replaces.
        page.admin.cancel_reading(&key);
        page.admin.wait_for_reading(&key, Duration::from_secs(60));
        // The former one stays until this one was read.
        let newer = page.admin.newer_file(&kept).filter(|_| path.is_file());
        file.replace(newer.as_ref().unwrap_or(&path))?;
        // It has the name of the one that waited, not its records.
        page.admin.0.looks.forget(&key);
        // Due at once, should it find no room now.
        page.admin.settle_question(&key)?;
        page.admin.read_soon(&key);
        let read = page.read_now(&key, Request::default())?;
        if !change {
            return Ok(read);
        }
        page.begin_change(&key, &kept)?;
        go(format!("/admin/s/{key}/review"))
    })
    .await
}
