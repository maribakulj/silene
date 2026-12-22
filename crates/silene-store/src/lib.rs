//! Silene's own copy of what is published.
//!
//! One SQLite file. A full reading builds a new generation beside the one
//! being served and replaces it in one transaction: a reading that fails
//! changes nothing for the public. Only public records are ever written.

mod types;

pub use types::{
    Change, ChangePage, Collection, Error, Facet, FacetValue, Hit, Mode, Page, Query, Sort,
    SourceState,
};
