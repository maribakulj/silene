//! A source being prepared: what the person answered, and what is left to ask.
//! The public sees nothing of it.

use super::{columns, looks::Sample, state::Kept};
use serde::{Deserialize, Serialize};
use silene_formats::mapping::Proposal;
use silene_model::Domain;
use silene_policy::Policy;
use silene_sources::{
    config::{Connection, Source},
    schedule::Schedule,
};
use std::collections::{BTreeMap, BTreeSet};

/// One question, one screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// What the catalogue describes.
    Trade,
    Collections,
    /// The columns Silene is not sure of.
    Columns,
    /// The part of the people whose tie to a thing is a word of theirs.
    People,
    /// Which information goes out.
    Fields,
    /// A yes for each sensitive one.
    Sensitive,
    /// "This file only holds records the public may see."
    Allowed,
    /// The institution's name, and who can open the pages.
    Reach,
    Preview,
}

impl Step {
    pub const ALL: [Step; 9] = [
        Step::Trade,
        Step::Collections,
        Step::Columns,
        Step::People,
        Step::Fields,
        Step::Sensitive,
        Step::Allowed,
        Step::Reach,
        Step::Preview,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Step::Trade => "trade",
            Step::Collections => "collections",
            Step::Columns => "columns",
            Step::People => "people",
            Step::Fields => "fields",
            Step::Sensitive => "sensitive",
            Step::Allowed => "allowed",
            Step::Reach => "reach",
            Step::Preview => "preview",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }
}

/// How far the address or the file got.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "is", content = "of")]
pub enum Found {
    Ready,
    NeedsAccount(Account),
    /// Its collections can only be read one at a time: which?
    Choose,
    /// The address is one of the internal network: is it theirs?
    ConfirmInternal,
    /// A configuration names this place: nothing is read there before a yes.
    ConfirmImported,
    /// Recognised, but it has no open door.
    Closed,
    /// The name of a failure's code.
    Nothing(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Account {
    Password,
    Key,
    UserAndKey,
}

/// Whether the source only gives what the public may see.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Openness {
    Yes,
    #[default]
    Ask,
    No,
}

/// A collection the person can choose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shelf {
    /// What to ask the source for; `None` when the choice is made on what it
    /// gives, by the label.
    pub key: Option<String>,
    pub label: String,
    pub count: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Draft {
    /// What the person typed, or where the file they sent is.
    pub typed: String,
    pub internal: bool,
    /// The file they sent, by its own name.
    pub file: Option<String>,
    pub found: Option<Found>,
    /// "Koha 23.11", "CSV".
    pub software: Option<String>,
    pub software_id: Option<String>,
    pub open: Openness,
    /// Where the catalogue seems to have moved: is it theirs?
    pub elsewhere: Option<String>,
    /// How many records the source says it has.
    pub records: Option<u64>,
    pub shelves: Vec<Shelf>,
    /// The codes of what failed on the way, for the expert mode.
    pub evidence: Vec<String>,
    pub source: Option<Source>,
    /// The trade was said by the software or the format.
    pub trade_known: bool,
    /// Who can open the pages is asked with this source: it is the first.
    pub asks_reach: bool,
    /// What the source says of itself was asked for.
    pub examined: bool,
    /// The account the software asks for, once it was given.
    pub account: Option<Account>,
    /// How Silene understands the columns, without any value of theirs.
    pub proposal: Option<Proposal>,
    /// The words the last reading could not explain, and in how many records:
    /// the few records looked at here may not hold them.
    pub words: BTreeMap<String, u64>,
    /// What the last reading met in the columns that say who sees a record,
    /// or may: see [`silene_sources::sync::Report::unanswered`].
    pub unanswered: BTreeMap<String, Vec<String>>,
    pub done: BTreeSet<Step>,
}

impl Draft {
    /// To change a source in force.
    pub fn of(kept: &Kept) -> Self {
        Self {
            typed: kept.source.connection.address.clone(),
            internal: kept.source.connection.internal,
            file: kept.file.clone(),
            account: kept.account,
            found: Some(Found::Ready),
            software: kept.software.clone(),
            open: Openness::Ask,
            source: Some(kept.source.clone()),
            trade_known: true,
            examined: true,
            done: Step::ALL
                .into_iter()
                .filter(|s| *s != Step::Preview)
                .collect(),
            ..Self::default()
        }
    }

    pub fn has_answered_columns(&self) -> bool {
        self.done.contains(&Step::Columns)
    }

    pub fn is_ready(&self) -> bool {
        self.found == Some(Found::Ready) && self.source.is_some()
    }

    /// The source found, before any question is answered.
    pub fn connect(&mut self, key: &str, name: String, domain: Domain, connection: Connection) {
        self.source = Some(Source {
            key: key.to_owned(),
            name,
            domain,
            connection,
            mapping: None,
            policy: Policy::proposed(domain),
            schedule: Schedule::default(),
        });
    }

    /// The questions this source raises, in order. Only those: a catalogue
    /// with one collection is not asked which.
    pub fn steps(&self, sample: &Sample) -> Vec<Step> {
        let Some(source) = &self.source else {
            return Vec::new();
        };
        Step::ALL
            .into_iter()
            .filter(|step| match step {
                Step::Trade => !self.trade_known,
                Step::Collections => self.shelves(sample).len() > 1,
                // Even what looks sure is seen before it is published.
                Step::Columns => self.proposal.is_some() || columns::waits(self, &sample.rows),
                Step::People => !self.ties(sample).is_empty(),
                Step::Sensitive => sample.fields.iter().any(|f| {
                    source.policy.allows(&f.field)
                        && f.field.risk(source.domain) == silene_policy::Risk::Sensitive
                }),
                Step::Allowed => self.open == Openness::Ask && sample.unknown > 0,
                Step::Reach => self.asks_reach,
                Step::Fields | Step::Preview => true,
            })
            .collect()
    }

    /// The collections to choose from: those the source lists, else those its
    /// records name when all of them were read.
    pub fn shelves(&self, sample: &Sample) -> Vec<Shelf> {
        if self.shelves.is_empty() && sample.whole {
            return sample.shelves.clone();
        }
        self.shelves.clone()
    }

    /// The words that tie people to things, with the number of records when it
    /// is known.
    pub fn ties(&self, sample: &Sample) -> BTreeMap<String, Option<u64>> {
        let mut out = BTreeMap::new();
        if let Some(source) = &self.source {
            let answered = source.connection.options.parts.keys();
            out.extend(answered.map(|word| (word.clone(), None)));
        }
        let mut count = |word: &str, n: u64| {
            let known = out.entry(word.to_owned()).or_default();
            *known = (*known).max(Some(n));
        };
        self.words.iter().for_each(|(word, n)| count(word, *n));
        sample
            .ties
            .iter()
            .for_each(|(word, t)| count(word, t.records));
        out
    }

    fn asks_about_people(&self, sample: &Sample) -> bool {
        let parts = self.source.as_ref().map(|s| &s.connection.options.parts);
        let words = self.ties(sample);
        parts.is_some_and(|parts| words.keys().any(|word| !parts.contains_key(word)))
    }

    /// The first question without an answer.
    pub fn next(&self, sample: &Sample) -> Step {
        self.steps(sample)
            .into_iter()
            .find(|s| match s {
                Step::People => self.asks_about_people(sample),
                Step::Columns if columns::waits(self, &sample.rows) => true,
                _ => !self.done.contains(s),
            })
            .unwrap_or(Step::Preview)
    }

    /// An answer given; what depends on it is asked again.
    pub fn answer(&mut self, step: Step) {
        self.done.insert(step);
        match step {
            Step::Trade | Step::Columns => {
                self.done.remove(&Step::Fields);
                self.done.remove(&Step::Sensitive);
                let source = self.source.as_ref();
                if source.is_some_and(|s| !s.policy.unknown_visibility_is_public) {
                    self.done.remove(&Step::Allowed);
                }
            }
            Step::Fields => {
                self.done.remove(&Step::Sensitive);
            }
            _ => {}
        }
    }
}
