//! The formats Silene reads and writes. No network, no disk, no clock.
//!
//! A reader takes bytes and hands out [`SourceRecord`]s one by one, so a file
//! of any size is read in bounded memory. A writer takes `Published` records
//! and nothing else: what the policy withheld cannot reach it.

pub mod crm;
pub mod dc;
pub mod detect;
pub mod ead;
pub mod ids;
pub mod iiif;
pub mod joconde;
pub mod lang;
pub mod lido;
pub mod linked_art;
pub mod mapping;
pub mod marc;
mod mods;
pub mod names;
pub mod photo;
pub mod spreadsheet;
pub mod table;
mod text;
pub mod vocab;
pub mod xml;

pub use detect::{FileKind, detect};

use silene_model::SourceRecord;
use std::ops::ControlFlow;

/// Receives each record as it is read. `Break` stops the reading.
pub type Sink<'a> = &'a mut dyn FnMut(SourceRecord) -> ControlFlow<()>;

#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    /// The input is not what the reader reads. The text is shown to operators.
    #[error("not readable as {format}: {reason}")]
    Malformed {
        format: &'static str,
        reason: String,
    },
    /// Past a bound set against hostile or runaway input.
    #[error("too large: {0}")]
    TooLarge(&'static str),
    #[error("input error: {0}")]
    Io(#[from] std::io::Error),
}

/// What a reading gave, besides its records.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReadSummary {
    pub read: usize,
    /// Records left out because they could not be read: position and reason.
    pub failed: Vec<(usize, String)>,
}

/// What a writer needs to know of this Silene.
#[derive(Debug, Clone)]
pub struct Site {
    /// The public address, without a trailing slash.
    pub base_url: String,
    /// The institution's name.
    pub name: String,
}

impl Site {
    /// The public address of a record.
    pub fn record_url(&self, id: &str) -> String {
        format!("{}/records/{id}", self.base_url)
    }

    /// The public address of the IIIF manifest of its pictures.
    pub fn manifest_url(&self, id: &str) -> String {
        format!("{}/manifest", self.record_url(id))
    }
}
