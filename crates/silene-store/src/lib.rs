//! Silene's own copy of what is published.
//!
//! One SQLite file. A reading is prepared in a file of its own, beside the
//! one being served, then applied in one transaction: a reading that fails
//! changes nothing for the public. Only public records are ever written.
//!
//! Calls block: an asynchronous caller goes through `spawn_blocking`.

mod changes;
mod db;
mod facets;
mod hidden;
mod index;
mod linking;
mod media;
mod names;
mod plural;
mod reading;
mod search;
mod staging;
mod text;
mod time;
mod types;
mod walk;

pub use db::Store;
pub use hidden::{Hidden, MAX_HIDDEN, hidden_in};
pub use linking::{Scope, Term, TermKind};
pub use media::Picture;
pub use names::{collection_slug, is_source_key};
pub use reading::Reading;
pub use search::MAX_DEPTH;
pub use silene_formats::names::{EntityKind, public_id};
pub use text::fold;
pub use time::{Clock, parse_rfc3339, rfc3339, system_clock};
pub use types::{
    Among, Change, ChangePage, Collection, Entity, Error, Facet, FacetValue, Hit, Mode, Page,
    Query, Set, Sort, SourceState, Suggestion,
};
pub use walk::{Records, Tree};

pub type Result<T, E = Error> = std::result::Result<T, E>;
