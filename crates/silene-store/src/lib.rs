//! Silene's own copy of what is published.
//!
//! One SQLite file. A reading is prepared in a file of its own, beside the
//! one being served, then applied in one transaction: a reading that fails
//! changes nothing for the public. Only public records are ever written.
//!
//! Calls block: an asynchronous caller goes through `spawn_blocking`.

mod changes;
mod db;
mod index;
mod linking;
mod media;
mod names;
mod reading;
mod search;
mod staging;
mod text;
mod time;
mod types;

pub use db::Store;
pub use linking::{Scope, Term, TermKind};
pub use media::Picture;
pub use names::{EntityKind, collection_slug, entity_id, is_source_key, public_id};
pub use reading::Reading;
pub use search::MAX_DEPTH;
pub use text::fold;
pub use time::{Clock, parse_rfc3339, rfc3339, system_clock};
pub use types::{
    Change, ChangePage, Collection, Entity, Error, Facet, FacetValue, Hit, Mode, Page, Query, Set,
    Sort, SourceState, Suggestion,
};

pub type Result<T, E = Error> = std::result::Result<T, E>;
