//! What every way of reading a source has in common.

use crate::failure::{Code, Failure};
use silene_model::SourceRecord;

/// What a reading hands out, in order.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Record(Box<SourceRecord>),
    /// The source says it is deleted, or no longer public.
    Gone(String),
    /// It is there and could not be read: its identifier if known, and why.
    Failed {
        id: Option<String>,
        reason: String,
    },
    /// Everything before it was handed out: a reading interrupted later can
    /// resume from here. Opaque.
    Checkpoint(String),
}

/// Receives the items. An error stops the reading, which returns it.
pub type Sink<'a> = &'a mut dyn FnMut(Item) -> Result<(), Failure>;

/// Where a reading starts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Start {
    /// The cursor of the last reading that succeeded: read only what changed
    /// since. `None` to read everything.
    pub since: Option<String>,
    /// The last checkpoint of this same reading, interrupted.
    pub resume: Option<String>,
}

/// How a reading ended, when it went to the end.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    /// To pass as [`Start::since`] next time. `None`: this source can only be
    /// read in full.
    pub cursor: Option<String>,
    /// How many records the source said it has, if it did.
    pub announced: Option<u64>,
    /// `since` was given and could not be honoured: everything was read.
    pub was_full: bool,
}

pub trait Connector {
    /// Hands out the records of the source.
    fn read(&self, start: &Start, sink: Sink<'_>) -> Result<Outcome, Failure>;

    /// The first `n` records, for a preview. The rest is not asked for.
    fn sample(&self, n: usize) -> Result<Vec<SourceRecord>, Failure> {
        let mut found = Vec::new();
        let mut failed = None;
        let result = self.read(&Start::default(), &mut |item| {
            match item {
                Item::Record(r) => found.push(*r),
                Item::Failed { reason, .. } if failed.is_none() => failed = Some(reason),
                _ => {}
            }
            if found.len() >= n {
                return Err(Code::Cancelled.into());
            }
            Ok(())
        });
        match result {
            Err(f) if found.len() < n => Err(f),
            Ok(_) if found.is_empty() && failed.is_some() => Err(Failure::new(
                Code::NotUnderstood,
                failed.unwrap_or_default(),
            )),
            _ => Ok(found),
        }
    }
}

/// Counts pages and watches for servers that never end.
pub(crate) struct Paging {
    pages: usize,
    started: std::time::Instant,
    empty: usize,
    seen: std::collections::HashSet<u64>,
}

const MAX_PAGES: usize = 200_000;
const MAX_TIME: std::time::Duration = std::time::Duration::from_secs(12 * 3600);
/// Some repositories filter after cutting the pages, and send empty ones.
const MAX_EMPTY: usize = 200;

impl Paging {
    pub fn new() -> Self {
        Self {
            pages: 0,
            started: std::time::Instant::now(),
            empty: 0,
            seen: Default::default(),
        }
    }

    /// Before each page. `key` is what asks for it: a token, a position.
    pub fn next(&mut self, key: &str) -> Result<(), Failure> {
        self.pages += 1;
        if self.pages > MAX_PAGES || self.started.elapsed() > MAX_TIME {
            return Err(Code::LimitReached.into());
        }
        self.once(("asked", key))
    }

    /// After each page, with the identifiers it holds. The same page twice,
    /// under another token, is a loop too.
    pub fn got(&mut self, ids: impl IntoIterator<Item = String>) -> Result<(), Failure> {
        let ids: Vec<String> = ids.into_iter().collect();
        if ids.is_empty() {
            self.empty += 1;
            if self.empty > MAX_EMPTY {
                return Err(Code::EndlessPaging.into());
            }
            return Ok(());
        }
        self.empty = 0;
        self.once(("held", &ids.join("\n")))
    }

    fn once(&mut self, what: (&str, &str)) -> Result<(), Failure> {
        use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
        let hash = BuildHasherDefault::<DefaultHasher>::default().hash_one(what);
        if self.seen.insert(hash) {
            return Ok(());
        }
        Err(Code::EndlessPaging.into())
    }
}
