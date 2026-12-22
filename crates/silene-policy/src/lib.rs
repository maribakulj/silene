//! What may leave Silene.
//!
//! Every exporter, the store and the API take a [`PublicRecord`]. Only
//! [`Policy::apply`] makes one from a source, so a field nobody approved cannot
//! be published by oversight: the code would not compile.
//!
//! ```compile_fail
//! use silene_policy::PublicRecord;
//! // The field is private: no other crate builds one.
//! let leaked = PublicRecord(silene_model::Record::default());
//! ```

mod apply;
mod field;

pub use apply::{Decision, Refusal, Withheld};
pub use field::{Field, Risk};

use serde::{Deserialize, Serialize};
use silene_model::{Archival, Cited, Domain, Link, Match, Point, Record, SubjectKind};
use std::collections::BTreeSet;

/// How [`Withheld`] names the links to records that are not published.
pub const UNPUBLISHED_LINKS: &str = "unpublished_links";

/// A record as the public may see it. Read it as a [`Record`]; there is no way
/// to change it or to make one outside this crate.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(transparent)]
pub struct PublicRecord(Record);

impl PublicRecord {
    /// Reads back what Silene's own store wrote from a `PublicRecord`. For the
    /// store only: a workspace test checks that no other crate calls it.
    pub fn from_store(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json).map(Self)
    }

    /// The same without the links to records the public cannot `open`, asked by
    /// the source's own identifier: neither their address nor their name is
    /// left, for the name of a link is often the title of what is hidden.
    pub fn linked(mut self, open: impl Fn(&str) -> bool, withheld: &mut Withheld) -> Self {
        let mut keep = |link: &Link| {
            let shown = link.record_id.as_deref().is_none_or(&open);
            if !shown {
                withheld.insert(UNPUBLISHED_LINKS.to_owned());
            }
            shown
        };
        let record = &mut self.0;
        record.relations.retain(|r| keep(r.link()));
        record.subjects.retain(|s| match &s.kind {
            SubjectKind::Work { link } => keep(link),
            _ => true,
        });
        if let Some(archival) = &mut record.archival {
            archival.ancestors.retain(&mut keep);
        }
        record.archival.take_if(|a| *a == Archival::default());
        self
    }

    /// Replaces the links the institution validated by those `of` gives. They
    /// can only stand beside a value that is already public, and be addresses.
    pub fn matched(mut self, of: &dyn Fn(&Cited<'_>) -> Vec<Match>) -> Self {
        self.0.cited(&mut |mut cited| {
            let mut matches = of(&cited);
            matches.retain(|m| {
                let address = m
                    .iri
                    .strip_prefix("https://")
                    .or(m.iri.strip_prefix("http://"));
                address.is_some_and(|a| !a.is_empty() && !a.contains(char::is_whitespace))
            });
            *match &mut cited {
                Cited::Agent { agent, .. } => &mut agent.matches,
                Cited::Place(place) => &mut place.matches,
                Cited::Type(c) | Cited::Material(c) | Cited::Technique(c) | Cited::Subject(c) => {
                    &mut c.matches
                }
            } = matches;
        });
        self
    }
}

impl std::ops::Deref for PublicRecord {
    type Target = Record;
    fn deref(&self) -> &Record {
        &self.0
    }
}

/// A public record with its public address in this Silene.
#[derive(Debug, Clone, PartialEq)]
pub struct Published {
    /// Unique across sources; safe in a URL path segment.
    pub id: String,
    /// The source's own key in this Silene.
    pub source: String,
    pub record: PublicRecord,
    /// When Silene last saw it change (RFC 3339, UTC).
    pub updated: String,
}

impl Published {
    /// The same, with the addresses of Silene's own pictures (`/media/…`)
    /// written in full: what leaves for another site must carry them so.
    pub fn absolute(&self, base_url: &str) -> Self {
        let mut out = self.clone();
        for m in &mut out.record.0.media {
            if m.url.starts_with("/media/") {
                m.url.insert_str(0, base_url);
            }
        }
        out
    }
}

/// Which records of a source go out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "on")]
pub enum Selector {
    Type,
    Collection,
    /// One of the institution's own fields.
    Extra {
        name: String,
    },
}

/// Keeps out the records where the selected value is one of `values`
/// (compared without case).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exclusion {
    #[serde(flatten)]
    pub selector: Selector,
    pub values: Vec<String>,
}

/// What an operator approved for one source.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Policy {
    /// Raised at each change: the store rebuilds what an older one made.
    pub revision: u32,
    /// The approved fields. Everything else is withheld, by default.
    pub fields: BTreeSet<Field>,
    /// The collections to publish, by label; `None` for all.
    pub collections: Option<BTreeSet<String>>,
    pub exclusions: Vec<Exclusion>,
    /// The operator answers that a source which says nothing of visibility
    /// (a file they chose) only holds records the public may see.
    pub unknown_visibility_is_public: bool,
}

impl Policy {
    /// The starting point shown to the operator: only what carries no risk in
    /// this trade. It publishes nothing until they approve it.
    pub fn proposed(domain: Domain) -> Self {
        Self {
            revision: 1,
            fields: Field::all()
                .into_iter()
                .filter(|f| f.risk(domain) == Risk::Safe)
                .collect(),
            ..Self::default()
        }
    }

    pub fn allows(&self, field: &Field) -> bool {
        self.fields.contains(field)
    }
}

/// What the decision depends on besides the record: this crate has no clock.
#[derive(Debug, Clone, Copy)]
pub struct Context {
    /// Today, to refuse images whose licence has ended.
    pub today: Point,
}
