//! Names and terms linked to the reference authorities: Silene proposes and
//! says why, a person decides, and nothing is asked of anyone before they
//! have seen what would be sent.

use super::{
    state::AdminState,
    view::{Page, Posted, Trouble, go, name_of},
};
use axum::{
    Router,
    extract::{Path, Query},
    http::header,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use minijinja::{Value, context};
use serde::Deserialize;
use silene_model::AgentKind;
use silene_sources::{
    failure::Code,
    http::Cancel,
    reconcile::{
        Agreement, Asked, Authority, Candidate, Entry, Item, NameFit, Online, Reason, Reconciler,
        Show, Slot, Standing, Topic, Verdict, Years,
    },
};
use std::{
    collections::{BTreeMap, HashMap},
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Mutex, MutexGuard, PoisonError},
};

const PAGE: usize = 20;
/// About as many questions as minutes one waits for: two.
const AT_ONCE: usize = 100;

/// What the pages remember between two requests.
#[derive(Default)]
pub struct Linking {
    /// The terms shown lately, under a name that says nothing of them: what a
    /// record holds is not written in an address.
    topics: Mutex<HashMap<String, Topic>>,
    asking: Mutex<Option<Asking>>,
    publishing: Mutex<bool>,
}

/// Proposals being prepared, or how the last ones ended.
struct Asking {
    slot: Slot,
    authority: Authority,
    cancel: Cancel,
    asked: Asked,
    ended: Option<Option<Code>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Linking {
    pub fn stop(&self) {
        if let Some(asking) = &*lock(&self.asking) {
            asking.cancel.cancel();
        }
    }

    fn name(&self, topic: &Topic) -> String {
        let name: String = crate::hash_key(&topic.to_string())
            .chars()
            .take(24)
            .collect();
        lock(&self.topics).insert(name.clone(), topic.clone());
        name
    }

    fn topic(&self, name: &str) -> Option<Topic> {
        lock(&self.topics).get(name).cloned()
    }
}

pub fn router() -> Router<AdminState> {
    Router::new()
        .route("/admin/links", get(home))
        .route("/admin/links/publish", post(publish))
        .route("/admin/links/decisions.csv", get(export))
        .route("/admin/links/import", post(import))
        .route("/admin/links/{slot}", get(list))
        .route("/admin/links/{slot}/allow", post(allow))
        .route("/admin/links/{slot}/ask", post(ask_many))
        .route("/admin/links/{slot}/stop", post(stop))
        .route("/admin/links/{slot}/{term}", get(term))
        .route("/admin/links/{slot}/{term}/ask", post(ask))
        .route("/admin/links/{slot}/{term}/decide", post(decide))
}

#[derive(Deserialize, Default)]
struct With {
    #[serde(default)]
    with: String,
    #[serde(default)]
    show: String,
    #[serde(default)]
    from: u64,
}

fn slot(name: &str) -> Result<Slot, Trouble> {
    Slot::from_name(name).ok_or_else(Trouble::missing)
}

/// The one asked for, else the first that knows such things.
fn authority(slot: Slot, name: &str) -> Result<Authority, Trouble> {
    let mut all = Authority::ALL.into_iter().filter(|a| a.answers(slot));
    let found = match name {
        "" => all.next(),
        _ => all.find(|a| a.name() == name),
    };
    found.ok_or_else(Trouble::missing)
}

fn shown(name: &str) -> Show {
    match name {
        "accepted" => Show::Accepted,
        "refused" => Show::Refused,
        "postponed" => Show::Postponed,
        _ => Show::Undecided,
    }
}

impl AdminState {
    pub(super) fn links(&self) -> Reconciler {
        Reconciler::new(self.store().clone())
    }

    /// Writes the decisions in the public records, without waiting for it.
    fn publish_links(&self) {
        let mut publishing = lock(&self.0.linking.publishing);
        if *publishing {
            return;
        }
        *publishing = true;
        let admin = self.clone();
        std::thread::spawn(move || {
            match admin.links().publish() {
                Ok(records) => tracing::info!(records, "links published"),
                Err(error) => tracing::error!(%error, "links"),
            }
            *lock(&admin.0.linking.publishing) = false;
        });
    }

    fn ask_authority(&self, slot: Slot, authority: Authority, lang: &'static str) {
        let mut asking = lock(&self.0.linking.asking);
        if asking.as_ref().is_some_and(|a| a.ended.is_none()) {
            return;
        }
        let cancel = Cancel::default();
        *asking = Some(Asking {
            slot,
            authority,
            cancel: cancel.clone(),
            asked: Asked::default(),
            ended: None,
        });
        drop(asking);
        let admin = self.clone();
        std::thread::spawn(move || {
            let prefs = admin.prefs();
            let online = Online {
                network: &prefs.network,
                cancel: &cancel,
                geonames: prefs.geonames.as_deref(),
                lang,
                instead: None,
            };
            let mut tell = |asked: &Asked| {
                if let Some(asking) = &mut *lock(&admin.0.linking.asking) {
                    asking.asked = asked.clone();
                }
            };
            let links = admin.links();
            // The page would say for ever that it is looking.
            let done = catch_unwind(AssertUnwindSafe(|| {
                links.ask_many(slot, authority, AT_ONCE, &online, &mut tell)
            }));
            let failed = match done {
                Ok(done) => done.err().map(|f| f.code),
                Err(_) => Some(Code::NotUnderstood),
            };
            tracing::info!(
                authority = authority.name(),
                failed = failed.map(Code::name),
                "proposals"
            );
            if let Some(asking) = &mut *lock(&admin.0.linking.asking) {
                asking.ended = Some(failed);
            }
        });
    }
}

impl Page {
    fn years(&self, years: Years) -> String {
        let span = match years.from == years.to {
            true => years.from.to_string(),
            false => format!("{}–{}", years.from, years.to),
        };
        match years.about {
            true => self.say_with("links.about", &[("years", &span)]),
            false => span,
        }
    }

    fn life(&self, born: Option<Years>, died: Option<Years>) -> String {
        let year = |y: Option<Years>| y.map(|y| self.years(y)).unwrap_or_default();
        match (born, died) {
            (None, None) => String::new(),
            _ => format!("{} – {}", year(born), year(died)).trim().to_owned(),
        }
    }

    /// Whether it speaks for the candidate, and the sentence.
    fn reason(&self, reason: &Reason) -> Value {
        let life = |key: &str, fit: &Agreement, ours: &Years, theirs: &Years| {
            let key = match fit {
                Agreement::Exact => format!("{key}.same"),
                Agreement::Near => format!("{key}.near"),
                Agreement::Contradicts => format!("{key}.other"),
            };
            let (ours, theirs) = (self.years(*ours), self.years(*theirs));
            let text = self.say_with(&key, &[("ours", &ours), ("theirs", &theirs)]);
            (*fit != Agreement::Contradicts, text)
        };
        let (good, text) = match reason {
            Reason::Name { fit, theirs } => {
                let key = match fit {
                    NameFit::Same => "because.name.same",
                    NameFit::Initials => "because.name.initials",
                    NameFit::Near => "because.name.near",
                    NameFit::Part => "because.name.part",
                };
                (true, self.say_with(key, &[("theirs", theirs)]))
            }
            Reason::Birth { fit, ours, theirs } => life("because.birth", fit, ours, theirs),
            Reason::Death { fit, ours, theirs } => life("because.death", fit, ours, theirs),
            Reason::SharedId { .. } => (true, self.say("because.shared")),
            Reason::OtherId { .. } => (false, self.say("because.other_id")),
            Reason::OtherKind => (false, self.say("because.other_kind")),
            Reason::BornAfter { works } => {
                let works = self.years(*works);
                (
                    false,
                    self.say_with("because.born_after", &[("works", &works)]),
                )
            }
            Reason::DiedBefore { works } => {
                let works = self.years(*works);
                (
                    false,
                    self.say_with("because.died_before", &[("works", &works)]),
                )
            }
            Reason::Trade { theirs } => {
                (true, self.say_with("because.trade", &[("theirs", theirs)]))
            }
            Reason::Within { theirs } => {
                (true, self.say_with("because.within", &[("theirs", theirs)]))
            }
            Reason::Nearby => (true, self.say("because.nearby")),
            Reason::FarAway => (false, self.say("because.far_away")),
            Reason::OtherBranch { theirs } => (
                false,
                self.say_with("because.other_branch", &[("theirs", theirs)]),
            ),
            Reason::Table => (true, self.say("because.table")),
            Reason::Parts => (true, self.say("because.parts")),
        };
        context!(good, text)
    }

    fn candidate(&self, n: usize, found: &Candidate) -> Value {
        let Entry {
            label,
            note,
            born,
            died,
            trades,
            within,
            ..
        } = &found.entry;
        let labels: Vec<&str> = found
            .matches
            .iter()
            .map(|m| m.label.as_deref().unwrap_or(&m.iri))
            .collect();
        context! {
            n,
            label => if label.is_empty() { labels.join(" + ") } else { label.clone() },
            address => found.matches.first().map(|m| m.iri.clone()),
            life => self.life(*born, *died),
            trades => trades.iter().take(4).cloned().collect::<Vec<_>>(),
            within => within.iter().take(4).cloned().collect::<Vec<_>>(),
            note => note.clone(),
            reasons => found.reasons.iter().map(|r| self.reason(r)).collect::<Vec<_>>(),
        }
    }

    fn line(&self, item: &Item) -> Value {
        let proposal = item.proposal.as_ref();
        let sure = proposal.filter(|p| p.standing == Standing::Strong);
        let linked = item.ruling.as_ref().and_then(|r| match &r.verdict {
            Verdict::Accepted { matches } => Some(matches),
            _ => None,
        });
        context! {
            term => self.admin.0.linking.name(&item.topic),
            label => item.label.clone(),
            records => item.records,
            standing => proposal.map(|p| name_of(p.standing)),
            sure => sure.and_then(|p| p.candidates.first()).map(|c| self.candidate(0, c)),
            linked => linked.map(|all| {
                let label = |m: &silene_model::Match| m.label.clone().unwrap_or(m.iri.clone());
                all.iter().map(label).collect::<Vec<_>>().join(" + ")
            }),
        }
    }
}

/// The kinds of names and terms there are, and how far each is.
async fn home(page: Page) -> Response {
    page.run(|page| {
        let links = page.admin.links();
        let mut kinds = Vec::new();
        for slot in Slot::ALL {
            let mut linked = 0;
            let mut terms = 0;
            for authority in Authority::ALL.into_iter().filter(|a| a.answers(slot)) {
                let progress = links.progress(slot, authority)?;
                terms = progress.terms;
                linked = linked.max(progress.accepted + progress.given);
            }
            if terms > 0 {
                kinds.push(context!(name => slot.name(), terms, linked));
            }
        }
        page.show(
            "links.html",
            context!(kinds, pending => links.is_pending()?, publishing => page.is_publishing()),
        )
    })
    .await
}

impl Page {
    fn is_publishing(&self) -> bool {
        *lock(&self.admin.0.linking.publishing)
    }
}

async fn list(page: Page, Path(name): Path<String>, Query(asked): Query<With>) -> Response {
    page.run(move |page| {
        let slot = slot(&name)?;
        let chosen = authority(slot, &asked.with)?;
        let links = page.admin.links();
        let allowed = links.allowed()?.contains(&chosen);
        let found = links.list(slot, chosen, shown(&asked.show), asked.from, PAGE)?;
        let asking = lock(&page.admin.0.linking.asking).as_ref().and_then(|a| {
            (a.slot == slot && a.authority == chosen).then(|| {
                context! {
                    running => a.ended.is_none(),
                    asked => a.asked.asked,
                    of => AT_ONCE,
                    sure => a.asked.strong,
                    failed => a.ended.flatten().map(|code| page.code(code)),
                }
            })
        });
        let to_ask = found.items.iter().any(|i| i.proposal.is_none());
        page.show(
            "links_list.html",
            context! {
                slot => slot.name(),
                with => chosen.name(),
                title => chosen.title(),
                host => chosen.host(),
                authorities => Authority::ALL
                    .into_iter()
                    .filter(|a| a.answers(slot))
                    .map(|a| context!(name => a.name(), title => a.title()))
                    .collect::<Vec<_>>(),
                allowed,
                account => chosen.needs_account() && page.admin.prefs().geonames.is_none(),
                show => name_of_show(shown(&asked.show)),
                items => found.items.iter().map(|i| page.line(i)).collect::<Vec<_>>(),
                next => found.next,
                asking,
                to_ask,
                pending => links.is_pending()?,
                publishing => page.is_publishing(),
            },
        )
    })
    .await
}

fn name_of_show(show: Show) -> &'static str {
    match show {
        Show::Undecided => "undecided",
        Show::Accepted => "accepted",
        Show::Refused => "refused",
        Show::Postponed => "postponed",
    }
}

fn back_to(slot: Slot, authority: Authority) -> String {
    format!("/admin/links/{}?with={}", slot.name(), authority.name())
}

/// The person agrees to one authority hearing words of the public catalogue,
/// or takes it back.
async fn allow(Path(name): Path<String>, Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let slot = slot(&name)?;
        let chosen = authority(slot, fields.get("with"))?;
        if chosen.needs_account() && fields.has("on") {
            let Some(account) = fields.some("account") else {
                return go(back_to(slot, chosen));
            };
            page.admin.change(|p| p.geonames = Some(account))?;
        }
        let links = page.admin.links();
        let mut allowed = links.allowed()?;
        if fields.has("on") {
            allowed.insert(chosen);
        } else {
            allowed.remove(&chosen);
        }
        links.allow(&allowed)?;
        go(back_to(slot, chosen))
    })
    .await
}

async fn ask_many(Path(name): Path<String>, Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let slot = slot(&name)?;
        let chosen = authority(slot, fields.get("with"))?;
        page.admin.ask_authority(slot, chosen, page.language.code());
        go(back_to(slot, chosen))
    })
    .await
}

async fn stop(Path(name): Path<String>, Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let slot = slot(&name)?;
        page.admin.0.linking.stop();
        go(back_to(slot, authority(slot, fields.get("with"))?))
    })
    .await
}

/// One name or one term: what the catalogue knows, what the authority has.
async fn term(
    page: Page,
    Path((name, term)): Path<(String, String)>,
    Query(asked): Query<With>,
) -> Response {
    page.run(move |page| {
        let slot = slot(&name)?;
        let chosen = authority(slot, &asked.with)?;
        let links = page.admin.links();
        let topic = page.admin.0.linking.topic(&term);
        let detail = match &topic {
            Some(topic) => links.detail(topic, chosen)?,
            None => None,
        };
        let Some(detail) = detail else {
            // Silene was closed in between: the list names it again.
            return go(back_to(slot, chosen));
        };
        let known = &detail.known;
        let proposal = detail.item.proposal.as_ref();
        let all = |found: &[Candidate]| -> Vec<Value> {
            let each = found.iter().enumerate();
            each.map(|(n, c)| page.candidate(n, c)).collect()
        };
        page.show(
            "links_term.html",
            context! {
                term,
                slot => slot.name(),
                with => chosen.name(),
                title => chosen.title(),
                label => &detail.item.label,
                records => detail.item.records,
                group => known.kind == AgentKind::Group,
                life => page.life(known.born, known.died),
                active => known.active.map(|y| page.years(y)),
                within => known.within.clone(),
                several => known.several,
                names => known.names.iter().filter(|n| **n != detail.item.label).cloned().collect::<Vec<_>>(),
                examples => known.examples.clone(),
                standing => proposal.map(|p| name_of(p.standing)),
                candidates => proposal.map(|p| all(&p.candidates)),
                excluded => proposal.map(|p| all(&p.excluded)),
                more => proposal.is_some_and(|p| p.more),
                question => detail.question.as_ref().map(|q| q.words.clone()),
                host => chosen.host(),
                allowed => links.allowed()?.contains(&chosen),
                decided => detail.item.ruling.is_some(),
            },
        )
    })
    .await
}

async fn ask(
    Path((name, term)): Path<(String, String)>,
    Posted { page, fields }: Posted,
) -> Response {
    page.run(move |page| {
        let slot = slot(&name)?;
        let chosen = authority(slot, fields.get("with"))?;
        let topic = page.admin.0.linking.topic(&term);
        let topic = topic.ok_or_else(Trouble::missing)?;
        let links = page.admin.links();
        if fields.has("allow") {
            let mut allowed = links.allowed()?;
            allowed.insert(chosen);
            links.allow(&allowed)?;
        }
        let prefs = page.admin.prefs();
        let online = Online {
            network: &prefs.network,
            cancel: &Cancel::default(),
            geonames: prefs.geonames.as_deref(),
            lang: page.language.code(),
            instead: None,
        };
        links.ask(&topic, chosen, &online, fields.has("again"))?;
        go(format!(
            "/admin/links/{}/{term}?with={}",
            slot.name(),
            chosen.name()
        ))
    })
    .await
}

/// Yes, no, later, or as if nothing had been said; then the next one.
async fn decide(
    Path((name, term)): Path<(String, String)>,
    Posted { page, fields }: Posted,
) -> Response {
    page.run(move |page| {
        let slot = slot(&name)?;
        let chosen = authority(slot, fields.get("with"))?;
        let topic = page.admin.0.linking.topic(&term);
        let topic = topic.ok_or_else(Trouble::missing)?;
        let links = page.admin.links();
        let verdict = match fields.get("say") {
            "undo" => {
                links.undo(&topic, chosen)?;
                return go(format!(
                    "{}&show={}",
                    back_to(slot, chosen),
                    fields.get("show")
                ));
            }
            "no" => Verdict::Refused,
            "later" => Verdict::Postponed,
            // The address accepted is the one that was on the page, not what
            // stands at its place now.
            address => {
                let found = links.detail(&topic, chosen)?;
                let proposal = found.and_then(|d| d.item.proposal);
                let mut candidates = proposal.into_iter().flat_map(|p| p.candidates);
                let accepted = candidates
                    .find(|c| c.matches.first().is_some_and(|m| m.iri == address))
                    .ok_or_else(Trouble::missing)?;
                Verdict::Accepted {
                    matches: accepted.matches,
                }
            }
        };
        links.decide(&topic, chosen, verdict)?;
        if fields.has("list") {
            return go(back_to(slot, chosen));
        }
        let next = links.list(slot, chosen, Show::Undecided, 0, PAGE)?;
        let next = next.items.iter().find(|i| i.proposal.is_some());
        go(match next {
            Some(item) => format!(
                "/admin/links/{}/{}?with={}",
                slot.name(),
                page.admin.0.linking.name(&item.topic),
                chosen.name()
            ),
            None => back_to(slot, chosen),
        })
    })
    .await
}

async fn publish(Posted { page, .. }: Posted) -> Response {
    page.run(|page| {
        page.admin.publish_links();
        go("/admin/links")
    })
    .await
}

/// The decisions, to keep or to give to another Silene.
async fn export(page: Page) -> Response {
    page.run(|page| {
        let headers = [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"silene-links.csv\"",
            ),
        ];
        Ok((headers, page.admin.links().export_csv()?).into_response())
    })
    .await
}

async fn import(Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let done = page.admin.links().import(fields.get("decisions"))?;
        let texts = BTreeMap::from([
            ("taken", done.taken.to_string()),
            ("same", done.same.to_string()),
            ("refused", done.refused.len().to_string()),
        ]);
        let values: Vec<(&str, &str)> = texts.iter().map(|(k, v)| (*k, v.as_str())).collect();
        page.show(
            "message.html",
            context! {
                title => page.say("links.imported.title"),
                text => page.say_with("links.imported", &values),
            },
        )
    })
    .await
}
