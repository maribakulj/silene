use crate::{
    Agent, Concept, DateSpan, Dimension, Event, EventKind, Identifier, Media, Note, Participation,
    Place, Right, Role, Subject, SubjectKind, Text, Title, TitleKind,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The trade a record comes from: it chooses labels, risks and exports.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Domain {
    Library,
    Archive,
    Museum,
    Gallery,
    Photo,
    #[default]
    General,
}

/// The main entity a record describes.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Made by people: E22 only when the source attests the making.
    HumanMadeObject,
    /// A specimen, a stone. It has no maker.
    NaturalObject,
    /// An object, the source not saying more.
    #[default]
    Object,
    /// An edition of a text, a score, a map.
    Publication,
    ArchivalUnit,
    /// A photograph or digital image described for itself.
    Image,
    Audiovisual,
    Exhibition,
    /// A collection, a series, a reportage.
    Set,
}

/// A named link to another record of the same source, or to an address.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<Text>,
    /// The other record's own identifier in the same source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uri: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "relation", rename_all = "snake_case")]
pub enum Relation {
    /// The direct parent: the series of a file, the album of a photo.
    PartOf {
        link: Link,
    },
    HasPart {
        link: Link,
    },
    /// The original this one reproduces.
    Reproduces {
        link: Link,
    },
    /// Shown in an exhibition, or a work the exhibition shows.
    ShownIn {
        link: Link,
    },
    Shows {
        link: Link,
    },
    Related {
        link: Link,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<Text>,
    },
}

impl Relation {
    pub fn link(&self) -> &Link {
        match self {
            Self::PartOf { link }
            | Self::HasPart { link }
            | Self::Reproduces { link }
            | Self::ShownIn { link }
            | Self::Shows { link }
            | Self::Related { link, .. } => link,
        }
    }

    pub fn link_mut(&mut self) -> &mut Link {
        match self {
            Self::PartOf { link }
            | Self::HasPart { link }
            | Self::Reproduces { link }
            | Self::ShownIn { link }
            | Self::Shows { link }
            | Self::Related { link, .. } => link,
        }
    }
}

/// What only a publication has.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edition {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub statement: Option<Text>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub series: Vec<Text>,
}

/// What only an archival unit has.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Archival {
    /// "fonds", "series", "file", "item" or the source's word.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<Text>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arrangement: Vec<Text>,
    /// Conditions of access and use, as text.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub access: Vec<Text>,
    /// The levels above, from the top, when the source gives them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ancestors: Vec<Link>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SensitiveKind {
    Insurance,
    Price,
    /// Where it is kept when not on show.
    Storage,
    LoanTerms,
    Contact,
    /// Patron data. No reader should ever produce it; the policy refuses it.
    Patron,
    Other,
}

/// A value read only to be shown to the operator as withheld. No exporter,
/// no store and no log ever receives it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sensitive {
    pub kind: SensitiveKind,
    pub path: String,
}

impl std::fmt::Debug for Sensitive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Sensitive({:?} at {})", self.kind, self.path)
    }
}

/// One described thing. Readers fill it; only the publication policy turns it
/// into something an exporter accepts.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Record {
    /// Stable and unique within its source.
    pub id: String,
    pub domain: Domain,
    pub kind: Kind,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub types: Vec<Concept>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub titles: Vec<Title>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub identifiers: Vec<Identifier>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Note>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<Event>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub materials: Vec<Concept>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub techniques: Vec<Concept>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub dimensions: Vec<Dimension>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub subjects: Vec<Subject>,
    /// BCP 47 codes of the thing described, not of the record.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub languages: Vec<String>,
    /// The institution that holds it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub holder: Option<Agent>,
    /// The collections, by the name visitors know.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub collections: Vec<Concept>,
    /// Where the public can see it ("Room 12"). Storage is [`Sensitive`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_display: Option<Text>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub relations: Vec<Relation>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub media: Vec<Media>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rights: Vec<Right>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edition: Option<Edition>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archival: Option<Archival>,
    /// The institution's own fields that no part of the model holds, by name.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, Vec<Text>>,
    /// Last change in the source, as it gives it (ISO 8601).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modified: Option<String>,
}

impl Record {
    /// Every link to another record: levels above, relations, works shown.
    pub fn links(&self) -> impl Iterator<Item = &Link> {
        let subjects = self.subjects.iter().filter_map(|s| match &s.kind {
            SubjectKind::Work { link } => Some(link),
            _ => None,
        });
        self.archival
            .iter()
            .flat_map(|a| &a.ancestors)
            .chain(self.relations.iter().map(Relation::link))
            .chain(subjects)
    }

    /// The title to show: the preferred one, else the first.
    pub fn title(&self) -> Option<&Text> {
        self.titles
            .iter()
            .find(|t| t.kind == TitleKind::Preferred)
            .or(self.titles.first())
            .map(|t| &t.text)
    }

    pub fn events_of(&self, kind: EventKind) -> impl Iterator<Item = &Event> {
        self.events.iter().filter(move |e| e.kind == kind)
    }

    /// The agents the source plainly names as authors.
    pub fn makers(&self) -> impl Iterator<Item = &Participation> {
        self.events
            .iter()
            .flat_map(|e| &e.participations)
            .filter(|p| p.is_maker())
    }

    /// The event of `kind`, created if there is none: for flat sources.
    pub fn event_mut(&mut self, kind: EventKind) -> &mut Event {
        let at = self
            .events
            .iter()
            .position(|e| e.kind == kind)
            .unwrap_or_else(|| {
                self.events.push(Event::new(kind));
                self.events.len() - 1
            });
        &mut self.events[at]
    }
}

/// What of a record an authority may know, and where it stands.
#[derive(Debug)]
pub enum Cited<'a> {
    Agent {
        agent: &'a mut Agent,
        /// `None`: shown by the work, or the holder.
        role: Option<Role>,
        /// What they took part in, and when.
        event: Option<(EventKind, Option<&'a DateSpan>)>,
    },
    Place(&'a mut Place),
    Type(&'a mut Concept),
    Material(&'a mut Concept),
    Technique(&'a mut Concept),
    Subject(&'a mut Concept),
}

impl Record {
    /// Visits every agent, place and term an authority may know.
    pub fn cited(&mut self, visit: &mut dyn FnMut(Cited<'_>)) {
        self.types.iter_mut().for_each(|c| visit(Cited::Type(c)));
        for e in &mut self.events {
            let event = Some((e.kind, e.date.as_ref()));
            for p in &mut e.participations {
                visit(Cited::Agent {
                    agent: &mut p.agent,
                    role: Some(p.role),
                    event,
                });
            }
            e.places.iter_mut().for_each(|p| visit(Cited::Place(p)));
            let (materials, techniques) = (&mut e.materials, &mut e.techniques);
            materials.iter_mut().for_each(|c| visit(Cited::Material(c)));
            techniques
                .iter_mut()
                .for_each(|c| visit(Cited::Technique(c)));
        }
        let (materials, techniques) = (&mut self.materials, &mut self.techniques);
        materials.iter_mut().for_each(|c| visit(Cited::Material(c)));
        techniques
            .iter_mut()
            .for_each(|c| visit(Cited::Technique(c)));
        for s in &mut self.subjects {
            match &mut s.kind {
                SubjectKind::Concept { concept } => visit(Cited::Subject(concept)),
                SubjectKind::Place { place } => visit(Cited::Place(place)),
                SubjectKind::Agent { agent } => visit(Cited::Agent {
                    agent,
                    role: None,
                    event: None,
                }),
                SubjectKind::Period { .. } | SubjectKind::Work { .. } => {}
            }
        }
        if let Some(agent) = &mut self.holder {
            visit(Cited::Agent {
                agent,
                role: None,
                event: None,
            });
        }
    }
}

/// Whether the source lets the public see the record.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    /// The interface read only serves what the public may see.
    Public,
    /// Hidden, deleted, not communicable: never published.
    Hidden(String),
    /// Nothing says so either way: an operator has to answer for the source.
    #[default]
    Unknown,
}

/// A value of the source no part of the record holds.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Unread {
    /// Where it stands ("eventWrap/event/culture", "column Remarks").
    pub path: String,
    pub reason: String,
}

/// A person whose part in the thing is a word of the institution's own.
/// Nothing public receives it until someone says what the word means: it may
/// be a donor's.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Tie {
    pub word: String,
    pub agent: Agent,
}

impl std::fmt::Debug for Tie {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Tie({})", self.word)
    }
}

/// What a reader makes of one record of a source, before any policy.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SourceRecord {
    pub record: Record,
    pub visibility: Visibility,
    pub sensitive: Vec<Sensitive>,
    #[serde(default)]
    pub ties: Vec<Tie>,
    pub unread: Vec<Unread>,
}

impl SourceRecord {
    pub fn new(record: Record, visibility: Visibility) -> Self {
        Self {
            record,
            visibility,
            ..Self::default()
        }
    }

    pub fn withhold(&mut self, kind: SensitiveKind, path: impl Into<String>) {
        self.sensitive.push(Sensitive {
            kind,
            path: path.into(),
        });
    }

    pub fn not_read(&mut self, path: impl Into<String>, reason: impl Into<String>) {
        self.unread.push(Unread {
            path: path.into(),
            reason: reason.into(),
        });
    }
}
