//! What a person decided: kept in the store apart from the records, so that
//! no reading undoes it, and carried from one Silene to another as a file.

use super::{Authority, Slot, Topic, names::Years};
use serde::{Deserialize, Serialize};
use silene_formats::names;
use silene_model::{Agent, Cited, Match};
use silene_policy::PublicRecord;
use silene_store::{Error, Result, Store, fold, parse_rfc3339, rfc3339};
use std::collections::HashMap;

pub(super) const SPACE: &str = "reconcile";
const RULINGS: &str = "reconcile.ruling";
const REVISION: &str = "revision";

/// More than any institution decides by hand.
const MAX_IMPORT: usize = 500_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum Verdict {
    /// One link, or one for each part of a term that says several things.
    Accepted {
        matches: Vec<Match>,
    },
    /// Nothing of this authority is it.
    Refused,
    Postponed,
}

/// One decision, on one term and one authority.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ruling {
    pub topic: Topic,
    /// The term as it was written when it was decided.
    pub label: String,
    pub authority: Authority,
    #[serde(flatten)]
    pub verdict: Verdict,
    /// The life of the person accepted: a namesake whose dates contradict it
    /// does not get the link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub born: Option<Years>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub died: Option<Years>,
    /// Seconds since 1970.
    pub at: i64,
}

fn key(topic: &Topic, authority: Authority) -> String {
    format!("{}|{topic}", authority.name())
}

pub(super) fn all(store: &Store) -> Result<Vec<Ruling>> {
    let rows = store.state_list::<Ruling>(RULINGS)?;
    Ok(rows.into_iter().map(|(_, ruling)| ruling).collect())
}

pub(super) fn get(store: &Store, topic: &Topic, authority: Authority) -> Result<Option<Ruling>> {
    store.state_get(RULINGS, &key(topic, authority))
}

pub(super) fn set(store: &Store, ruling: &Ruling) -> Result<()> {
    store.state_set(RULINGS, &key(&ruling.topic, ruling.authority), ruling)
}

pub(super) fn remove(store: &Store, topic: &Topic, authority: Authority) -> Result<()> {
    store.state_delete(RULINGS, &key(topic, authority))
}

/// Raised at each change of the links.
pub(crate) fn revision(store: &Store) -> Result<u64> {
    Ok(store.state_get(SPACE, REVISION)?.unwrap_or(0))
}

pub(super) fn raise(store: &Store) -> Result<u64> {
    let next = revision(store)? + 1;
    store.state_set(SPACE, REVISION, &next)?;
    Ok(next)
}

/// The links to publish: what was accepted, by term.
pub struct Links {
    pub(crate) revision: u64,
    accepted: HashMap<Topic, Vec<Ruling>>,
}

impl Links {
    pub fn load(store: &Store) -> Result<Self> {
        // The number first: a decision made meanwhile is then seen as newer.
        let revision = revision(store)?;
        let mut accepted: HashMap<Topic, Vec<Ruling>> = HashMap::new();
        for ruling in all(store)? {
            if matches!(ruling.verdict, Verdict::Accepted { .. }) {
                accepted
                    .entry(ruling.topic.clone())
                    .or_default()
                    .push(ruling);
            }
        }
        Ok(Self { revision, accepted })
    }

    /// The record with the links accepted for what it cites, and no other.
    pub fn apply(&self, record: PublicRecord) -> PublicRecord {
        record.matched(&|cited| self.of(cited))
    }

    fn of(&self, cited: &Cited<'_>) -> Vec<Match> {
        let Some(rulings) = Topic::of(cited).and_then(|t| self.accepted.get(&t)) else {
            return Vec::new();
        };
        let ids = match cited {
            Cited::Agent { agent, .. } => &agent.ids,
            Cited::Place(place) => &place.ids,
            Cited::Type(c) | Cited::Material(c) | Cited::Technique(c) | Cited::Subject(c) => &c.ids,
        };
        let fits = |r: &&Ruling| {
            // What the source says of itself comes first.
            let given = ids.iter().any(|iri| r.authority.iri(iri).is_some());
            let lived = match cited {
                Cited::Agent { agent, .. } => same_life(agent, r),
                _ => true,
            };
            !given && lived
        };
        rulings
            .iter()
            .filter(fits)
            .filter_map(|r| match &r.verdict {
                Verdict::Accepted { matches } => Some(matches),
                _ => None,
            })
            .flatten()
            .cloned()
            .collect()
    }
}

fn same_life(agent: &Agent, ruling: &Ruling) -> bool {
    use super::names::Agreement::Contradicts;
    let agrees = |ours: &Option<silene_model::DateSpan>, theirs: Option<Years>| {
        let ours = ours.as_ref().and_then(Years::of);
        !ours
            .zip(theirs)
            .is_some_and(|(a, b)| a.agrees(b) == Contradicts)
    };
    agrees(&agent.birth, ruling.born) && agrees(&agent.death, ruling.died)
}

impl Topic {
    /// What a decision on this citation is kept under. An agent and a place by
    /// their public identifier, which only the source's own words make: it
    /// does not move when a link is accepted. A term by its folded label.
    pub fn of(cited: &Cited<'_>) -> Option<Self> {
        let (slot, key) = match cited {
            Cited::Agent { agent, .. } => (Slot::Agent, names::agent_id(agent)?),
            Cited::Place(place) => (Slot::Place, names::place_id(place)?),
            Cited::Type(c) => (Slot::Type, fold(c.first_label()?)),
            Cited::Material(c) => (Slot::Material, fold(c.first_label()?)),
            Cited::Technique(c) => (Slot::Technique, fold(c.first_label()?)),
            Cited::Subject(c) => (Slot::Subject, fold(c.first_label()?)),
        };
        (!key.is_empty()).then_some(Self { slot, key })
    }
}

/// What an import did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Imported {
    pub taken: u64,
    /// Already here, the same.
    pub same: u64,
    /// The rows that are not decisions, by number from 1, the first hundred.
    pub refused: Vec<usize>,
}

#[derive(Serialize, Deserialize)]
struct File {
    /// Which file this is.
    silene: String,
    rulings: Vec<serde_json::Value>,
}

const FILE: &str = "rulings-1";

pub(super) fn to_json(rulings: &[Ruling]) -> Result<String> {
    let rulings: std::result::Result<_, _> = rulings.iter().map(serde_json::to_value).collect();
    let file = File {
        silene: FILE.to_owned(),
        rulings: rulings?,
    };
    Ok(serde_json::to_string_pretty(&file)?)
}

const COLUMNS: [&str; 11] = [
    "kind",
    "term",
    "label",
    "authority",
    "decision",
    "links",
    "link_labels",
    "parts",
    "born",
    "died",
    "decided",
];

/// A label that a spreadsheet would run as a formula is quoted.
fn safe(text: &str) -> String {
    match text.starts_with(['=', '+', '-', '@', '\'', '\t']) {
        true => format!("'{text}"),
        false => text.to_owned(),
    }
}

fn unsafe_again(text: &str) -> &str {
    text.strip_prefix('\'').unwrap_or(text)
}

fn years_text(years: Option<Years>) -> String {
    years.map(|y| y.to_string()).unwrap_or_default()
}

fn years_of(text: &str) -> Option<Option<Years>> {
    if text.is_empty() {
        return Some(None);
    }
    let bare = text.trim_start_matches('~');
    let (from, to) = bare.split_once('/').unwrap_or((bare, bare));
    Some(Some(Years {
        from: from.parse().ok()?,
        to: to.parse().ok()?,
        about: bare.len() < text.len(),
    }))
}

pub(super) fn to_csv(rulings: &[Ruling]) -> Result<String> {
    let failed = |e: csv::Error| Error::BadRequest(e.to_string());
    let mut out = csv::Writer::from_writer(Vec::new());
    out.write_record(COLUMNS).map_err(failed)?;
    for r in rulings {
        let (decision, matches) = match &r.verdict {
            Verdict::Accepted { matches } => ("accepted", matches.as_slice()),
            Verdict::Refused => ("refused", [].as_slice()),
            Verdict::Postponed => ("postponed", [].as_slice()),
        };
        let links: Vec<&str> = matches.iter().map(|m| m.iri.as_str()).collect();
        let labels = matches.iter().map(|m| m.label.as_deref().unwrap_or(""));
        let labels: Vec<String> = labels.map(|l| l.replace('|', "/")).collect();
        out.write_record([
            r.topic.slot.name(),
            &safe(&r.topic.key),
            &safe(&r.label),
            r.authority.name(),
            decision,
            &links.join(" "),
            &safe(&labels.join("|")),
            if matches.iter().any(|m| m.part) {
                "yes"
            } else {
                ""
            },
            &years_text(r.born),
            &years_text(r.died),
            &rfc3339(r.at),
        ])
        .map_err(failed)?;
    }
    let bytes = out
        .into_inner()
        .map_err(|e| Error::BadRequest(e.to_string()))?;
    String::from_utf8(bytes).map_err(|e| Error::BadRequest(e.to_string()))
}

fn from_row(row: &csv::StringRecord) -> Option<Ruling> {
    let cell = |i: usize| row.get(i).map(str::trim).unwrap_or_default();
    let part = !cell(7).is_empty();
    let label = unsafe_again(cell(6));
    let labels: Vec<&str> = label.split('|').collect();
    let verdict = match cell(4) {
        "accepted" => Verdict::Accepted {
            matches: cell(5)
                .split_whitespace()
                .enumerate()
                .map(|(i, iri)| Match {
                    iri: iri.to_owned(),
                    label: labels
                        .get(i)
                        .filter(|l| !l.is_empty())
                        .map(|l| (*l).to_owned()),
                    part,
                })
                .collect(),
        },
        "refused" => Verdict::Refused,
        "postponed" => Verdict::Postponed,
        _ => return None,
    };
    Some(Ruling {
        topic: Topic {
            slot: Slot::from_name(cell(0))?,
            key: unsafe_again(cell(1)).to_owned(),
        },
        label: unsafe_again(cell(2)).to_owned(),
        authority: Authority::from_name(cell(3))?,
        verdict,
        born: years_of(cell(8))?,
        died: years_of(cell(9))?,
        at: parse_rfc3339(cell(10))?,
    })
}

/// The decisions of an exported file, in either form; `None` for a row that
/// is not one.
pub(super) fn read(text: &str) -> Result<Vec<Option<Ruling>>> {
    let bad = || Error::BadRequest("not a file of decisions".to_owned());
    let text = text.trim_start_matches('\u{feff}');
    let rows: Vec<Option<Ruling>> = if text.trim_start().starts_with('{') {
        let file: File = serde_json::from_str(text).map_err(|_| bad())?;
        if file.silene != FILE {
            return Err(bad());
        }
        let rows = file.rulings.into_iter().take(MAX_IMPORT);
        rows.map(|r| serde_json::from_value(r).ok()).collect()
    } else {
        // A spreadsheet may have saved it with semicolons.
        let first = text.lines().next().unwrap_or_default();
        let delimiter = [b',', b';', b'\t']
            .into_iter()
            .find(|d| first.split(char::from(*d)).count() == COLUMNS.len())
            .ok_or_else(bad)?;
        let mut rows = csv::ReaderBuilder::new()
            .delimiter(delimiter)
            .flexible(true)
            .from_reader(text.as_bytes());
        let named = rows.headers().map_err(|_| bad())?;
        if !named.iter().eq(COLUMNS) {
            return Err(bad());
        }
        let rows = rows.records().take(MAX_IMPORT);
        rows.map(|r| from_row(&r.ok()?)).collect()
    };
    Ok(rows
        .into_iter()
        .map(|r| r.and_then(|r| checked(r).ok()))
        .collect())
}

/// A decision whose links are of its authority, in their one spelling.
pub(super) fn checked(mut ruling: Ruling) -> Result<Ruling> {
    let bad = |what: &str| Err(Error::BadRequest(what.to_owned()));
    let Topic { slot, key } = &ruling.topic;
    if key.is_empty() || key.len() > 1000 || ruling.label.len() > 2000 {
        return bad("term");
    }
    if !ruling.authority.answers(*slot) {
        return bad("this authority does not know this kind of term");
    }
    if let Verdict::Accepted { matches } = &mut ruling.verdict {
        let one = matches!(slot, Slot::Agent | Slot::Place);
        if matches.is_empty() || matches.len() > if one { 1 } else { 12 } {
            return bad("links");
        }
        // Two links are two parts: a term is not two things at once.
        let parts = matches.len() > 1;
        for m in matches {
            let Some(iri) = ruling.authority.iri(&m.iri) else {
                return bad("not an address of this authority");
            };
            m.iri = iri;
            m.part = (parts || m.part) && !one;
            if m.label.as_ref().is_some_and(|l| l.len() > 2000) {
                return bad("label");
            }
        }
    }
    Ok(ruling)
}
