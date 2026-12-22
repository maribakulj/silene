//! What Silene knows about a described thing.
//!
//! One [`Record`] describes one main entity (a book, a painting, an archival
//! unit, a photograph, an exhibition) and carries what it mentions: agents,
//! places, events, concepts. Nothing here reads a file, a network or a clock.
//!
//! Two rules hold everywhere:
//! - a value never says more than its source: doubt is a [`Certainty`], and a
//!   qualified attribution ("follower of") is never a maker;
//! - what a reader could not take over is reported ([`Unread`]), not dropped.

mod date;
mod parts;
mod record;

pub use date::{DateSpan, Point};
pub use parts::{
    Agent, AgentKind, Attribution, Certainty, Concept, Dimension, Event, EventKind, Identifier,
    IdentifierKind, Match, Media, MediaKind, Note, NoteKind, Participation, Place, Right,
    RightScope, Role, Subject, SubjectKind, Text, Title, TitleKind,
};
pub use record::{
    Archival, Cited, Domain, Edition, Kind, Link, Record, Relation, Sensitive, SensitiveKind,
    SourceRecord, Tie, Unread, Visibility,
};
