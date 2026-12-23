use crate::EntityKind;
use silene_model::Kind;
use silene_policy::Published;
use std::collections::BTreeMap;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("store: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("store: a record could not be read back: {0}")]
    Corrupt(#[from] serde_json::Error),
    #[error("this data was written by a newer Silene (format {found}, this one reads {known})")]
    TooNew { found: i64, known: i64 },
    /// Only one Silene at a time works on a store.
    #[error("another Silene is using this data")]
    InUse,
    #[error("the data folder cannot be used: {0}")]
    Io(#[from] std::io::Error),
    #[error("another reading of this source is running")]
    Busy,
    /// See [`crate::Store::close_source`].
    #[error("this source is closed until it can be read again")]
    SourceClosed,
    /// See [`crate::MAX_HIDDEN`].
    #[error("too many records of this source are hidden one by one")]
    TooManyHidden,
    /// What an older policy let through can only be corrected by reading
    /// everything again.
    #[error("the publication rules changed since the last reading: a full one is needed")]
    FullNeeded,
    /// Past the time one question may take.
    #[error("the search took too long")]
    TooSlow,
    /// A reading that would remove most of what is published is not applied
    /// without the operator's word.
    #[error("the reading holds {new} records where {old} are published")]
    Shrunk { old: u64, new: u64 },
    #[error("bad request: {0}")]
    BadRequest(String),
}

/// How a reading replaces what was there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The reading holds everything: what it does not hold is gone.
    Full,
    /// Only what changed since the last one.
    Incremental,
}

/// What can be counted and filtered on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Facet {
    Source,
    Domain,
    Kind,
    Type,
    Collection,
    /// Plainly attributed makers only.
    Maker,
    Subject,
    Material,
    Technique,
    Place,
    Language,
    /// "yes" when a picture is published.
    HasImage,
}

impl Facet {
    pub const ALL: [Facet; 12] = [
        Facet::Source,
        Facet::Domain,
        Facet::Kind,
        Facet::Type,
        Facet::Collection,
        Facet::Maker,
        Facet::Subject,
        Facet::Material,
        Facet::Technique,
        Facet::Place,
        Facet::Language,
        Facet::HasImage,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Facet::Source => "source",
            Facet::Domain => "domain",
            Facet::Kind => "kind",
            Facet::Type => "type",
            Facet::Collection => "collection",
            Facet::Maker => "maker",
            Facet::Subject => "subject",
            Facet::Material => "material",
            Facet::Technique => "technique",
            Facet::Place => "place",
            Facet::Language => "language",
            Facet::HasImage => "has_image",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.name() == name)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Sort {
    /// By relevance when there is a text, by title otherwise.
    #[default]
    Relevance,
    Title,
    Oldest,
    Newest,
    RecentlyUpdated,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Query {
    /// The visitor's words: all must match, as typed, without operators.
    pub text: Option<String>,
    /// The visitor's words, in the title only.
    pub title: Option<String>,
    /// Same facet: any of the values. Different facets: all of them.
    pub filters: Vec<(Facet, Vec<String>)>,
    /// Years, both included; a record matches when its dates overlap them.
    pub from_year: Option<i32>,
    pub to_year: Option<i32>,
    pub sort: Sort,
    pub offset: u32,
    /// At most 100; `offset + limit` at most [`crate::MAX_DEPTH`].
    pub limit: u32,
    pub facets: Vec<Facet>,
    pub facet_size: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub item: Published,
    /// Where the words were found, with `<mark>` left to the caller: byte
    /// ranges in the text. Empty when there is nothing to show.
    pub snippet: Option<(String, Vec<(usize, usize)>)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FacetValue {
    /// What to filter on: the value itself, or the slug of a collection.
    pub value: String,
    /// As most records write it.
    pub label: String,
    /// How many records of the search have it. For a facet the search filters
    /// on, its own filter is set aside: how many each other value would give.
    pub count: u64,
}

/// Something visitors can search, that holds what they typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Suggestion {
    Value { facet: Facet, value: FacetValue },
    Record { id: String, title: String },
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    pub total: u64,
    pub hits: Vec<Hit>,
    pub facets: BTreeMap<Facet, Vec<FacetValue>>,
}

/// One line of the change list served to harvesters.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Present(Box<Published>),
    /// It was public and no longer is.
    Deleted {
        id: String,
        source: String,
        /// The collections it was in, by slug.
        collections: Vec<String>,
        at: String,
    },
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChangePage {
    pub changes: Vec<Change>,
    /// Opaque; to pass back for the rest. `None` at the end.
    pub next: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collection {
    /// Stable, safe in a URL and as an OAI set.
    pub slug: String,
    pub label: String,
    pub count: u64,
}

/// A part of the change list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Set {
    Source(String),
    /// By slug.
    Collection(String),
}

/// Which records a change list gives. What is gone is told whatever it was.
#[derive(Debug, Clone, Copy, Default)]
pub struct Among<'a> {
    pub set: Option<&'a Set>,
    /// Any of these; every kind when empty.
    pub kinds: &'a [Kind],
    /// Only those under no other published record.
    pub tops: bool,
}

/// An agent, a place, a concept, an exhibition or a collection, as the published records cite it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entity {
    pub id: String,
    pub kind: EntityKind,
    /// The most frequent first.
    pub labels: Vec<String>,
    /// The authority addresses the records give, the most frequent first.
    pub iris: Vec<String>,
    /// Those the institution validated, which its sources do not give; one
    /// for each thing a term says.
    pub validated: Vec<String>,
    /// How many published records cite it.
    pub count: u64,
}

/// What the store knows of one source.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceState {
    pub records: u64,
    /// When the last reading that succeeded ended (RFC 3339, UTC).
    pub last_success: Option<String>,
    /// Where an incremental reading resumes: opaque, the connector's own.
    pub cursor: Option<String>,
    pub policy_revision: u32,
    /// How many records were put away when the source was closed; `None` while
    /// it is open. See [`crate::Store::close_source`].
    pub closed: Option<u64>,
}
