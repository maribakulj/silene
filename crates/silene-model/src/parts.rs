use crate::DateSpan;
use serde::{Deserialize, Serialize};

/// A piece of text with the language its source gives, if any (BCP 47).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Text {
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
}

impl Text {
    pub fn new(value: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            lang: None,
        }
    }

    pub fn with_lang(value: impl Into<String>, lang: Option<&str>) -> Self {
        Self {
            value: value.into(),
            lang: lang
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_owned),
        }
    }
}

impl From<&str> for Text {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

/// How firmly a statement is held, by its source or by a rule of Silene.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Certainty {
    /// The source says so, without reserve.
    #[default]
    Stated,
    /// The source says so with a doubt ("?", "probably", "fraglich").
    Uncertain,
    /// The source says it was held before and is no longer.
    Superseded,
    /// Computed by a closed rule from one value of the source.
    Derived,
}

impl Certainty {
    pub fn is_stated(&self) -> bool {
        matches!(self, Self::Stated)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TitleKind {
    #[default]
    Preferred,
    Alternative,
    Former,
    Translated,
    Subtitle,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Title {
    pub text: Text,
    #[serde(default)]
    pub kind: TitleKind,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IdentifierKind {
    /// Museum inventory or accession number.
    Inventory,
    /// Library call number or archival reference code.
    CallNumber,
    Isbn,
    Issn,
    Ark,
    Doi,
    /// The record's key in its own system.
    #[default]
    Local,
    Other,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identifier {
    pub value: String,
    #[serde(default)]
    pub kind: IdentifierKind,
    /// Who gave it, or its scheme, as the source names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// A link to an authority that a person of the institution validated in Silene.
/// Its source does not say it, and no reader makes one: it stands apart from
/// the source's own identifiers, which alone name an entity.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Match {
    /// The full IRI.
    pub iri: String,
    /// As the authority writes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// The term says several things at once ("oil on canvas"), this is one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub part: bool,
}

/// The source's identifiers, then the validated ones that say the same thing.
fn known<'a>(ids: &'a [String], matches: &'a [Match]) -> impl Iterator<Item = &'a str> {
    let ours = matches.iter().filter(|m| !m.part && !ids.contains(&m.iri));
    ids.iter()
        .map(String::as_str)
        .chain(ours.map(|m| m.iri.as_str()))
}

/// A term, with the identifiers its source gives (full IRIs, AAT first if any).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Concept {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<Text>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub matches: Vec<Match>,
}

impl Concept {
    pub fn label(text: impl Into<String>) -> Self {
        Self {
            labels: vec![Text::new(text)],
            ..Self::default()
        }
    }

    /// Every address of this very term.
    pub fn known_as(&self) -> impl Iterator<Item = &str> {
        known(&self.ids, &self.matches)
    }

    /// What it is made of, when it says several things at once.
    pub fn parts(&self) -> impl Iterator<Item = &Match> {
        self.matches.iter().filter(|m| m.part)
    }

    /// The first label: the one to show when no language is asked for.
    pub fn first_label(&self) -> Option<&str> {
        self.labels.first().map(|t| t.value.as_str())
    }

    pub fn is_empty(&self) -> bool {
        self.labels.is_empty() && self.ids.is_empty()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentKind {
    Person,
    Group,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Agent {
    /// The first name is the one to show.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<Text>,
    #[serde(default)]
    pub kind: AgentKind,
    /// Full IRIs only (ULAN, GND, IdRef, VIAF, Wikidata…).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub matches: Vec<Match>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub birth: Option<DateSpan>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub death: Option<DateSpan>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nationalities: Vec<Concept>,
}

impl Agent {
    pub fn named(name: impl Into<String>) -> Self {
        Self {
            names: vec![Text::new(name)],
            ..Self::default()
        }
    }

    pub fn first_name(&self) -> Option<&str> {
        self.names.first().map(|t| t.value.as_str())
    }

    pub fn known_as(&self) -> impl Iterator<Item = &str> {
        known(&self.ids, &self.matches)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Place {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<Text>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub matches: Vec<Match>,
    /// Latitude and longitude in WGS 84. Always a sensitive value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coordinates: Option<(f64, f64)>,
}

impl Place {
    pub fn named(name: impl Into<String>) -> Self {
        Self {
            names: vec![Text::new(name)],
            ..Self::default()
        }
    }

    pub fn first_name(&self) -> Option<&str> {
        self.names.first().map(|t| t.value.as_str())
    }

    pub fn known_as(&self) -> impl Iterator<Item = &str> {
        known(&self.ids, &self.matches)
    }
}

/// What the agent did, in general terms; the source's own words are kept
/// beside it in [`Participation::role_label`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Made or wrote the thing: author, painter, architect…
    Creator,
    Photographer,
    /// Took part without being its author: engraver after, translator, editor…
    Contributor,
    Publisher,
    Printer,
    Commissioner,
    Curator,
    /// Who gave, sold or lent it. Always a sensitive value.
    PreviousOwner,
    /// Who received or bought it.
    Acquirer,
    Finder,
    Restorer,
    Organizer,
    #[default]
    Other,
}

/// How a source ties an agent to a work it does not plainly attribute to them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Attribution {
    /// The agent did it.
    #[default]
    Direct,
    AttributedTo,
    WorkshopOf,
    CircleOf,
    FollowerOf,
    MannerOf,
    /// A copy, or a work after the agent's.
    After,
    FormerlyAttributedTo,
}

impl Attribution {
    /// Only a plain statement makes the agent the author.
    pub fn is_direct(&self) -> bool {
        matches!(self, Self::Direct)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Participation {
    pub agent: Agent,
    #[serde(default)]
    pub role: Role,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role_label: Option<Concept>,
    #[serde(default)]
    pub attribution: Attribution,
    /// The qualifier in the source's words ("follower of", "fraglich").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attribution_label: Option<Text>,
    #[serde(default, skip_serializing_if = "Certainty::is_stated")]
    pub certainty: Certainty,
    /// The part the agent made ("frame", "vol. 2"), when the source limits it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extent: Option<String>,
}

impl Participation {
    /// Whether the source plainly names the agent as author: the only case in
    /// which Silene shows them as such.
    pub fn is_maker(&self) -> bool {
        matches!(self.role, Role::Creator | Role::Photographer)
            && self.attribution.is_direct()
            && self.certainty.is_stated()
    }
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    Production,
    /// Design or invention, distinct from the making.
    Conception,
    Publication,
    Acquisition,
    /// Sale, gift, loan or transfer before the present holder.
    Provenance,
    Find,
    /// Restoration, conservation or alteration.
    Modification,
    Exhibition,
    /// When and where the picture was taken.
    Capture,
    Use,
    Move,
    Destruction,
    #[default]
    Other,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Event {
    #[serde(default)]
    pub kind: EventKind,
    /// The kind in the source's words, or the event's own name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<Concept>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub participations: Vec<Participation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<DateSpan>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<Place>,
    /// Materials brought by this event: a restoration's are not the object's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub materials: Vec<Concept>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub techniques: Vec<Concept>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cultures: Vec<Concept>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub descriptions: Vec<Text>,
}

impl Event {
    pub fn new(kind: EventKind) -> Self {
        Self {
            kind,
            ..Self::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::new(self.kind)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Dimension {
    /// "height", "width", "weight"… as a concept, AAT when known.
    pub kind: Concept,
    /// Absent when the source gives only a sentence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    /// UCUM or the source's own symbol ("cm", "kg", "px").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// The part measured ("frame", "sheet").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    /// The source's own sentence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<Text>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteKind {
    #[default]
    Description,
    Abstract,
    /// Physical description, extent ("312 p.", "3 boxes").
    Extent,
    /// Materials and technique said in one sentence ("oil on canvas, relined").
    Materials,
    Inscription,
    Provenance,
    Exhibition,
    Bibliography,
    TableOfContents,
    /// Condition report. Always a sensitive value.
    Condition,
    /// Written for the staff. Always a sensitive value.
    Internal,
    Other,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    #[serde(default)]
    pub kind: NoteKind,
    pub text: Text,
    /// The note's own heading in the source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// What a work shows or is about.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SubjectKind {
    Concept {
        concept: Concept,
    },
    /// A person shown. In a photograph, possibly a living one.
    Agent {
        agent: Agent,
    },
    Place {
        place: Place,
    },
    Period {
        date: DateSpan,
    },
    /// Another object or work shown: the painting in the photograph.
    Work {
        link: crate::Link,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Subject {
    #[serde(flatten)]
    pub kind: SubjectKind,
    /// True when the source says the work shows it, false when it is about it.
    #[serde(default)]
    pub depicted: bool,
}

impl Subject {
    pub fn concept(concept: Concept) -> Self {
        Self {
            kind: SubjectKind::Concept { concept },
            depicted: false,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    #[default]
    Image,
    Thumbnail,
    /// A IIIF Image API service (the base address, without parameters).
    IiifImage,
    /// A IIIF Presentation manifest.
    IiifManifest,
    Audio,
    Video,
    Document,
    /// The record's page in the institution's own catalogue.
    Page,
    /// A file beside the source (a photo folder): its path, never published.
    LocalFile,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Media {
    pub url: String,
    #[serde(default)]
    pub kind: MediaKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
}

/// What a rights statement covers. The three are never merged.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RightScope {
    /// The thing described.
    #[default]
    Work,
    /// The picture of it.
    Image,
    /// The record itself.
    Metadata,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Right {
    #[serde(default)]
    pub scope: RightScope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub statement: Option<Text>,
    /// A licence or RightsStatements.org address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uri: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holder: Option<Agent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credit: Option<Text>,
    /// The last day the use is allowed, if the source limits it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<crate::Point>,
}
