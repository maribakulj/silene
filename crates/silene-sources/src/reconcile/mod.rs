//! Links between what the catalogue cites and the reference authorities:
//! proposed with their reasons, decided by a person, never applied otherwise.
//!
//! Everything starts from the published records: a value the policy withheld
//! is not in the store, so it cannot be proposed, sent, or counted here.

mod authority;
mod judge;
mod names;
pub(crate) mod rulings;
mod services;

pub use authority::Authority;
pub use judge::{Candidate, Entry, Known, Proposal, Reason, Standing};
pub use names::{Agreement, NameFit, Years};
pub use rulings::{Imported, Links, Ruling, Verdict};
pub use services::{Online, Question};

use crate::failure::{Code, Failure};
use serde::{Deserialize, Serialize};
use sha2::Digest;
use silene_formats::vocab;
use silene_model::{AgentKind, Cited, Concept, EventKind, Match, Role};
use silene_store::{EntityKind, Facet, Result, Scope, Store, Term, TermKind};
use std::collections::{BTreeSet, HashMap};
use std::sync::{Mutex, PoisonError};

/// Where a term stands in a record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Slot {
    Agent,
    Place,
    Type,
    Material,
    Technique,
    Subject,
}

impl Slot {
    pub const ALL: [Slot; 6] = [
        Self::Agent,
        Self::Place,
        Self::Type,
        Self::Material,
        Self::Technique,
        Self::Subject,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::Place => "place",
            Self::Type => "type",
            Self::Material => "material",
            Self::Technique => "technique",
            Self::Subject => "subject",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }

    fn list(self) -> TermKind {
        match self {
            Self::Agent => TermKind::Entity(EntityKind::Agent),
            Self::Place => TermKind::Entity(EntityKind::Place),
            Self::Type => TermKind::Facet(Facet::Type),
            Self::Material => TermKind::Facet(Facet::Material),
            Self::Technique => TermKind::Facet(Facet::Technique),
            Self::Subject => TermKind::Facet(Facet::Subject),
        }
    }

    /// What Silene's own table is asked for.
    fn facet(self) -> Option<vocab::Facet> {
        match self {
            Self::Type => Some(vocab::Facet::Type),
            Self::Material => Some(vocab::Facet::Material),
            Self::Technique => Some(vocab::Facet::Technique),
            _ => None,
        }
    }
}

/// What is decided once for every record that cites it. Written
/// `agent:agent-…`, `material:huile sur toile`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Topic {
    pub slot: Slot,
    pub key: String,
}

impl std::fmt::Display for Topic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.slot.name(), self.key)
    }
}

impl std::str::FromStr for Topic {
    type Err = ();

    fn from_str(text: &str) -> std::result::Result<Self, ()> {
        let (slot, key) = text.split_once(':').ok_or(())?;
        let slot = Slot::from_name(slot).ok_or(())?;
        let key = key.to_owned();
        if key.is_empty() {
            return Err(());
        }
        Ok(Self { slot, key })
    }
}

/// Which terms to list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Show {
    /// Nobody decided yet, and no source gives an address.
    #[default]
    Undecided,
    Postponed,
    Accepted,
    Refused,
}

/// One line of the list to decide.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub topic: Topic,
    /// As most records write it.
    pub label: String,
    /// How many published records cite it: what one decision changes.
    pub records: u64,
    pub ruling: Option<Ruling>,
    /// From Silene's own table, or what the authority last answered. `None`:
    /// it was not asked.
    pub proposal: Option<Proposal>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Listing {
    pub items: Vec<Item>,
    /// To pass back for the following ones.
    pub next: Option<u64>,
}

/// Everything about one term, for the person who decides.
#[derive(Debug, Clone, PartialEq)]
pub struct Detail {
    pub item: Item,
    pub known: Known,
    /// The words that would leave this computer, and for whom; `None` when
    /// there is nothing to ask.
    pub question: Option<Question>,
}

/// How far the work is, for one kind of term and one authority.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Progress {
    pub terms: u64,
    /// The sources already give an address.
    pub given: u64,
    pub accepted: u64,
    pub refused: u64,
    pub postponed: u64,
    /// The same, counted by the records that cite them.
    pub citations: u64,
    pub citations_linked: u64,
}

/// What asking about many terms gave.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Asked {
    pub asked: u64,
    pub strong: u64,
    pub ambiguous: u64,
    pub possible: u64,
    pub nothing: u64,
}

/// An answer kept: what the authority said, not what was made of it.
#[derive(Serialize, Deserialize)]
struct Kept {
    at: i64,
    entries: Vec<Entry>,
    more: bool,
}

const SETTINGS: &str = "authorities";
const ANSWERS: &str = "reconcile.answer";
const PENDING: &str = "reconcile.pending";
/// An answer is asked again after this.
const KEEP_FOR: i64 = 30 * 86_400;
/// Records read to know what a name stands for.
const SAMPLE: u32 = 40;
const PAGE: u64 = 200;

/// Decisions are written one at a time; a single Silene works on a store.
static WRITING: Mutex<()> = Mutex::new(());

/// The work of linking a catalogue to the authorities. Calls block.
#[derive(Clone)]
pub struct Reconciler {
    store: Store,
}

impl Reconciler {
    pub fn new(store: Store) -> Self {
        Self { store }
    }

    /// The authorities the operator lets Silene ask over the network: none
    /// until they choose. Silene's own table needs no leave.
    pub fn allowed(&self) -> Result<BTreeSet<Authority>> {
        let kept = self.store.state_get(rulings::SPACE, SETTINGS)?;
        Ok(kept.unwrap_or_default())
    }

    pub fn allow(&self, authorities: &BTreeSet<Authority>) -> Result<()> {
        self.store.state_set(rulings::SPACE, SETTINGS, authorities)
    }

    /// Terms to decide or decided, the most cited first. `from` is 0, then
    /// [`Listing::next`].
    pub fn list(
        &self,
        slot: Slot,
        authority: Authority,
        show: Show,
        from: u64,
        limit: usize,
    ) -> Result<Listing> {
        let mut decided: HashMap<Topic, Ruling> = rulings::all(&self.store)?
            .into_iter()
            .filter(|r| r.authority == authority && r.topic.slot == slot)
            .map(|r| (r.topic.clone(), r))
            .collect();
        let mut out = Listing::default();
        if show != Show::Undecided {
            decided.retain(|_, r| match r.verdict {
                Verdict::Accepted { .. } => show == Show::Accepted,
                Verdict::Refused => show == Show::Refused,
                Verdict::Postponed => show == Show::Postponed,
            });
            for (topic, ruling) in decided {
                let term = self.store.term(slot.list(), &topic.key)?;
                let (label, records) = term
                    .map(|t| (t.label, t.count))
                    .unwrap_or_else(|| (ruling.label.clone(), 0));
                out.items.push(Item {
                    topic,
                    label,
                    records,
                    ruling: Some(ruling),
                    proposal: None,
                });
            }
            out.items
                .sort_by(|a, b| b.records.cmp(&a.records).then(a.label.cmp(&b.label)));
            let from = usize::try_from(from).unwrap_or(usize::MAX);
            let more = out.items.len().saturating_sub(from) > limit;
            out.items = out.items.into_iter().skip(from).take(limit).collect();
            out.next = more.then_some((from + limit) as u64);
            return Ok(out);
        }
        let mut at = from;
        loop {
            let terms = self.store.terms(slot.list(), at, PAGE)?;
            let last = (terms.len() as u64) < PAGE;
            for term in terms {
                if out.items.len() == limit {
                    out.next = Some(at);
                    return Ok(out);
                }
                at += 1;
                let topic = Topic {
                    slot,
                    key: term.key.clone(),
                };
                if decided.contains_key(&topic) || given(&term, authority) {
                    continue;
                }
                let proposal = self.known_answer(&topic, authority, &term)?;
                out.items.push(Item {
                    topic,
                    label: term.label,
                    records: term.count,
                    ruling: None,
                    proposal,
                });
            }
            if last {
                return Ok(out);
            }
        }
    }

    /// `None` when no published record cites the term.
    pub fn detail(&self, topic: &Topic, authority: Authority) -> Result<Option<Detail>> {
        let Some(term) = self.store.term(topic.slot.list(), &topic.key)? else {
            return Ok(None);
        };
        let known = self.known(topic)?;
        Ok(Some(Detail {
            question: question(topic, authority, &term, &known),
            item: Item {
                ruling: rulings::get(&self.store, topic, authority)?,
                proposal: self.known_answer(topic, authority, &term)?,
                topic: topic.clone(),
                label: term.label,
                records: term.count,
            },
            known,
        }))
    }

    /// Asks the authority about one term, or gives what it answered lately
    /// unless `again`. Refused when the operator did not allow it.
    pub fn ask(
        &self,
        topic: &Topic,
        authority: Authority,
        online: &Online<'_>,
        again: bool,
    ) -> std::result::Result<Proposal, Failure> {
        if !self.allowed()?.contains(&authority) {
            return Err(Failure::new(Code::BadConfiguration, authority.title()));
        }
        let term = self.store.term(topic.slot.list(), &topic.key)?;
        let term = term.ok_or_else(|| Failure::new(Code::NotFound, "term"))?;
        let known = self.known(topic)?;
        let question = question(topic, authority, &term, &known)
            .ok_or_else(|| Failure::new(Code::BadConfiguration, authority.title()))?;
        if let Some(kept) = self.kept(&question)?.filter(|_| !again) {
            return Ok(judge::judge(topic.slot, &known, kept.entries, kept.more));
        }
        let answers = online.ask(&question)?;
        let kept = Kept {
            at: self.store.now(),
            entries: answers.entries,
            more: answers.more,
        };
        self.store.state_set(ANSWERS, &digest(&question), &kept)?;
        Ok(judge::judge(topic.slot, &known, kept.entries, kept.more))
    }

    /// Asks about the `count` most cited terms still undecided and not asked
    /// yet, so that a person finds the proposals ready. `progress` hears of
    /// each. Stops at the first failure: what was answered is kept.
    pub fn ask_many(
        &self,
        slot: Slot,
        authority: Authority,
        count: usize,
        online: &Online<'_>,
        progress: &mut dyn FnMut(&Asked),
    ) -> std::result::Result<Asked, Failure> {
        let mut out = Asked::default();
        let mut from = Some(0);
        while let Some(at) = from {
            let page = self.list(slot, authority, Show::Undecided, at, PAGE as usize)?;
            from = page.next;
            let waiting = page.items.into_iter().filter(|i| i.proposal.is_none());
            for item in waiting {
                if out.asked >= count as u64 {
                    return Ok(out);
                }
                online.cancel.check()?;
                let known = self.known(&item.topic)?;
                let term = self.store.term(slot.list(), &item.topic.key)?;
                let asks = term.and_then(|t| question(&item.topic, authority, &t, &known));
                if asks.is_none() {
                    continue;
                }
                match self.ask(&item.topic, authority, online, false)?.standing {
                    Standing::Strong => out.strong += 1,
                    Standing::Ambiguous => out.ambiguous += 1,
                    Standing::Possible => out.possible += 1,
                    Standing::Nothing => out.nothing += 1,
                }
                out.asked += 1;
                progress(&out);
            }
        }
        Ok(out)
    }

    /// Keeps a decision. It is published by [`Reconciler::publish`], and by
    /// every reading from now on.
    pub fn decide(&self, topic: &Topic, authority: Authority, verdict: Verdict) -> Result<Ruling> {
        let term = self.store.term(topic.slot.list(), &topic.key)?;
        let label = term
            .map(|t| t.label)
            .ok_or_else(|| silene_store::Error::BadRequest("no such term".to_owned()))?;
        let mut ruling = rulings::checked(Ruling {
            topic: topic.clone(),
            label,
            authority,
            verdict,
            born: None,
            died: None,
            at: self.store.now(),
        })?;
        if let Verdict::Accepted { matches } = &ruling.verdict
            && topic.slot == Slot::Agent
            && let Some(detail) = self.detail(topic, authority)?
            && let Some(question) = detail.question
            && let Some(kept) = self.kept(&question)?
            && let Some(entry) = kept.entries.iter().find(|e| e.iri == matches[0].iri)
        {
            (ruling.born, ruling.died) = (entry.born, entry.died);
        }
        self.write(topic, || rulings::set(&self.store, &ruling))?;
        Ok(ruling)
    }

    /// Forgets a decision: the term is to decide again, and its link goes at
    /// the next [`Reconciler::publish`].
    pub fn undo(&self, topic: &Topic, authority: Authority) -> Result<()> {
        self.write(topic, || rulings::remove(&self.store, topic, authority))
    }

    fn write(&self, topic: &Topic, change: impl FnOnce() -> Result<()>) -> Result<()> {
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let revision = rulings::raise(&self.store)?;
        // First: a program stopped in between looks once more for nothing.
        self.store
            .state_set(PENDING, &topic.to_string(), &revision)?;
        change()
    }

    /// Whether decisions wait to be seen by the public.
    pub fn is_pending(&self) -> Result<bool> {
        Ok(!self.store.state_list::<u64>(PENDING)?.is_empty())
    }

    /// Writes the links accepted since the last time into the published
    /// records, and takes out those undone, without reading any source. Gives
    /// how many records changed. Stopped, it is done again next time.
    pub fn publish(&self) -> Result<u64> {
        let (pending, links) = {
            let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
            let pending = self.store.state_list::<u64>(PENDING)?;
            (pending, Links::load(&self.store)?)
        };
        if pending.is_empty() {
            return Ok(0);
        }
        let terms: Vec<(TermKind, String)> = pending
            .iter()
            .filter_map(|(topic, _)| topic.parse::<Topic>().ok())
            .flat_map(|t| {
                // A material of a restoration is not a value to filter on: it
                // is only found by its entity.
                let entity = t.slot.facet().map(|_| {
                    let id = silene_formats::names::concept_id(&Concept::label(t.key.as_str()));
                    id.map(|id| (TermKind::Entity(EntityKind::Concept), id))
                });
                [Some((t.slot.list(), t.key)), entity.flatten()]
            })
            .flatten()
            .collect();
        let changed = self
            .store
            .revise(Scope::Citing(&terms), &|record| links.apply(record))?;
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        for (topic, revision) in pending {
            if self.store.state_get(PENDING, &topic)? == Some(revision) {
                self.store.state_delete(PENDING, &topic)?;
            }
        }
        Ok(changed)
    }

    pub fn progress(&self, slot: Slot, authority: Authority) -> Result<Progress> {
        let mut out = Progress::default();
        let mut linked = BTreeSet::new();
        for r in rulings::all(&self.store)? {
            if r.authority != authority || r.topic.slot != slot {
                continue;
            }
            match r.verdict {
                Verdict::Accepted { .. } => {
                    out.accepted += 1;
                    linked.insert(r.topic.key);
                }
                Verdict::Refused => out.refused += 1,
                Verdict::Postponed => out.postponed += 1,
            }
        }
        let mut at = 0;
        loop {
            let terms = self.store.terms(slot.list(), at, 1000)?;
            at += terms.len() as u64;
            for term in &terms {
                out.terms += 1;
                out.citations += term.count;
                let given = given(term, authority);
                out.given += u64::from(given);
                if given || linked.contains(&term.key) {
                    out.citations_linked += term.count;
                }
            }
            if terms.len() < 1000 {
                return Ok(out);
            }
        }
    }

    pub fn export_json(&self) -> Result<String> {
        rulings::to_json(&rulings::all(&self.store)?)
    }

    /// For a spreadsheet: one line for each decision.
    pub fn export_csv(&self) -> Result<String> {
        rulings::to_csv(&rulings::all(&self.store)?)
    }

    /// Takes the decisions of an exported file, in either form. One already
    /// made here on the same term and authority is replaced.
    pub fn import(&self, text: &str) -> Result<Imported> {
        let mut out = Imported::default();
        for (i, ruling) in rulings::read(text)?.into_iter().enumerate() {
            let Some(ruling) = ruling else {
                if out.refused.len() < 100 {
                    out.refused.push(i + 1);
                }
                continue;
            };
            if rulings::get(&self.store, &ruling.topic, ruling.authority)?.as_ref() == Some(&ruling)
            {
                out.same += 1;
                continue;
            }
            self.write(&ruling.topic, || rulings::set(&self.store, &ruling))?;
            out.taken += 1;
        }
        Ok(out)
    }

    fn kept(&self, question: &Question) -> Result<Option<Kept>> {
        let kept: Option<Kept> = self.store.state_get(ANSWERS, &digest(question))?;
        let now = self.store.now();
        Ok(kept.filter(|k| now - k.at < KEEP_FOR))
    }

    /// What can be proposed without the network: Silene's own table, or an
    /// answer already there.
    fn known_answer(
        &self,
        topic: &Topic,
        authority: Authority,
        term: &Term,
    ) -> Result<Option<Proposal>> {
        if authority == Authority::Aat
            && let Some(facet) = topic.slot.facet()
        {
            let label = term.label.as_str();
            let lang = self.language_of(topic)?;
            if let Some(found) = from_table(facet, label, lang.as_deref()) {
                return Ok(Some(found));
            }
        }
        // The kind of an agent is part of the question.
        let kinds = match topic.slot {
            Slot::Agent => [AgentKind::Unknown, AgentKind::Person, AgentKind::Group].as_slice(),
            _ => &[AgentKind::Unknown],
        };
        for kind in kinds {
            let known = Known {
                kind: *kind,
                ..Known::default()
            };
            let Some(question) = question(topic, authority, term, &known) else {
                return Ok(None);
            };
            if let Some(kept) = self.kept(&question)? {
                let known = self.known(topic)?;
                if known.kind == *kind {
                    let slot = topic.slot;
                    return Ok(Some(judge::judge(slot, &known, kept.entries, kept.more)));
                }
            }
        }
        Ok(None)
    }

    /// The language the records give a term, if they do.
    fn language_of(&self, topic: &Topic) -> Result<Option<String>> {
        let mut lang = None;
        self.each_citation(topic, 3, &mut |cited, _| {
            if let Cited::Type(c) | Cited::Material(c) | Cited::Technique(c) = cited {
                lang = lang
                    .take()
                    .or(c.labels.first().and_then(|l| l.lang.clone()));
            }
        })?;
        Ok(lang)
    }

    fn each_citation(
        &self,
        topic: &Topic,
        records: u32,
        visit: &mut dyn FnMut(&Cited<'_>, (&str, &str)),
    ) -> Result<()> {
        for item in self
            .store
            .records_of(topic.slot.list(), &topic.key, records)?
        {
            let mut record = (*item.record).clone();
            let title = record.title().map(|t| t.value.clone()).unwrap_or_default();
            record.cited(&mut |cited| {
                if Topic::of(&cited).as_ref() == Some(topic) {
                    visit(&cited, (&item.id, &title));
                }
            });
        }
        Ok(())
    }

    /// What the published records say of a term.
    fn known(&self, topic: &Topic) -> Result<Known> {
        let mut known = Known::default();
        let (mut births, mut deaths) = (Vec::new(), Vec::new());
        self.each_citation(topic, SAMPLE, &mut |cited, example| {
            if known.examples.len() < 5 && !known.examples.iter().any(|(id, _)| id == example.0) {
                known
                    .examples
                    .push((example.0.to_owned(), example.1.to_owned()));
            }
            let (names, ids) = match cited {
                Cited::Agent { agent, role, event } => {
                    if known.kind == AgentKind::Unknown {
                        known.kind = agent.kind;
                    }
                    births.extend(agent.birth.as_ref().and_then(Years::of));
                    deaths.extend(agent.death.as_ref().and_then(Years::of));
                    if let Some(role) = role
                        && !known.roles.contains(role)
                    {
                        known.roles.push(*role);
                    }
                    let made = matches!(role, Some(Role::Creator | Role::Photographer));
                    if let Some((EventKind::Production | EventKind::Capture, Some(date))) = event
                        && made
                        && let Some(y) = Years::of(date)
                    {
                        let all = known.active.unwrap_or(y);
                        known.active = Some(Years {
                            from: all.from.min(y.from),
                            to: all.to.max(y.to),
                            about: all.about || y.about,
                        });
                    }
                    (&agent.names, &agent.ids)
                }
                Cited::Place(place) => {
                    known.point = known.point.or(place.coordinates);
                    (&place.names, &place.ids)
                }
                Cited::Type(c) | Cited::Material(c) | Cited::Technique(c) | Cited::Subject(c) => {
                    (&c.labels, &c.ids)
                }
            };
            for name in names {
                if known.names.len() < 20 && !known.names.contains(&name.value) {
                    known.names.push(name.value.clone());
                }
            }
            for iri in ids.iter().filter_map(|i| Authority::of(i)) {
                if !known.ids.contains(&iri.1) {
                    known.ids.push(iri.1);
                }
            }
        })?;
        for (years, into) in [(births, &mut known.born), (deaths, &mut known.died)] {
            let against = |a: &Years| {
                let apart = |b: &Years| a.agrees(*b) == Agreement::Contradicts;
                years.iter().any(apart)
            };
            if years.iter().any(against) {
                known.several = true;
            } else {
                *into = years.into_iter().min_by_key(|y| (y.about, y.to - y.from));
            }
        }
        if known.several {
            (known.born, known.died) = (None, None);
        }
        for name in known.names.clone() {
            judge::aside(topic.slot, &name, &mut known);
        }
        Ok(known)
    }
}

/// Whether the sources give the address in every record.
fn given(term: &Term, authority: Authority) -> bool {
    let of = term
        .iris
        .iter()
        .filter(|(iri, _)| authority.iri(iri).is_some());
    of.map(|(_, count)| count).sum::<u64>() >= term.count
}

fn question(topic: &Topic, authority: Authority, term: &Term, known: &Known) -> Option<Question> {
    let (words, _) = judge::split(topic.slot, &term.label);
    let asked = authority.answers(topic.slot) && words.chars().any(char::is_alphabetic);
    // A sentence is not a name.
    (asked && words.chars().count() <= 200 && !words.contains("://")).then_some(Question {
        authority,
        slot: topic.slot,
        kind: known.kind,
        words,
    })
}

fn digest(question: &Question) -> String {
    let text = format!(
        "{}\n{:?}\n{:?}\n{}",
        question.authority.name(),
        question.slot,
        question.kind,
        question.words
    );
    let hash = sha2::Sha256::digest(text);
    hash.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// What Silene's own table says of a term: the very word, or each of its
/// parts.
fn from_table(facet: vocab::Facet, label: &str, lang: Option<&str>) -> Option<Proposal> {
    let concept = Concept {
        labels: vec![silene_model::Text::with_lang(label, lang)],
        ..Concept::default()
    };
    let whole = vocab::align(facet, &concept);
    let part = whole.is_none();
    let found = match whole {
        Some(one) => vec![one],
        None => vocab::parts(facet, &concept),
    };
    let first = found.first()?;
    let entry = Entry {
        iri: first.iri.clone(),
        label: found
            .iter()
            .filter_map(|a| a.label)
            .collect::<Vec<_>>()
            .join(" + "),
        ..Entry::default()
    };
    let matches = found
        .iter()
        .map(|a| Match {
            iri: a.iri.clone(),
            label: a.label.map(str::to_owned),
            part,
        })
        .collect();
    Some(Proposal {
        standing: if part {
            Standing::Possible
        } else {
            Standing::Strong
        },
        candidates: vec![Candidate {
            matches,
            entry,
            reasons: vec![if part { Reason::Parts } else { Reason::Table }],
        }],
        excluded: Vec::new(),
        more: false,
    })
}
