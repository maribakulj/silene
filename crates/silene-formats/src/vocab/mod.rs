//! The meaning of coded values and catalogue words, and their alignment to the
//! Getty's Art & Architecture Thesaurus (AAT). Everything works offline, from
//! the tables of `data/vocab`.

mod aat;
mod ids;
mod terms;

pub use aat::{Aligned, Facet, align, parts, stated};
pub use ids::{iri, normalise};
pub(crate) use terms::{exact, find, fold, meaning, prefix};
