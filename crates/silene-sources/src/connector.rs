//! What every way of reading a source has in common.

use crate::failure::{Code, Failure};
use serde::Serialize;
use silene_formats::table::Row;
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
    /// How many records the source says there are to read.
    Announced(u64),
    /// Everything before it was handed out: a reading interrupted later can
    /// resume from here. Opaque.
    Checkpoint(String),
}

impl From<SourceRecord> for Item {
    fn from(record: SourceRecord) -> Self {
        Self::Record(Box::new(record))
    }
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

/// What a reading that went to its end returns, to pass as [`Start::since`]
/// next time. `None`: the source cannot tell what changes.
pub type Cursor = Option<String>;

/// How the next reading will go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plan {
    Full,
    /// Only what changed since the last one.
    Changes,
    /// The source is exactly as it was.
    Nothing,
}

/// A set, album or collection a person can choose to read alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Collection {
    /// For [`crate::config::Options::sets`].
    pub key: String,
    pub label: String,
    pub count: Option<u64>,
}

pub trait Connector {
    /// What can be read alone, when the source divides itself.
    fn collections(&self) -> Result<Vec<Collection>, Failure> {
        Ok(Vec::new())
    }

    /// The name the source gives itself.
    fn institution(&self) -> Result<Option<String>, Failure> {
        Ok(None)
    }

    /// What a reading can be, given the cursor of the last one. Most sources
    /// can tell what changed.
    fn plan(&self, since: Option<&str>) -> Result<Plan, Failure> {
        Ok(if since.is_some() {
            Plan::Changes
        } else {
            Plan::Full
        })
    }

    /// The first rows met without a mapping: what to propose one from. Such
    /// records hold nothing to publish.
    fn unmapped(&self) -> Vec<Row> {
        Vec::new()
    }

    /// The bytes of a [`silene_model::MediaKind::LocalFile`] a record names.
    fn picture(&self, _name: &str) -> Result<Vec<u8>, Failure> {
        Err(Code::OutsideFolder.into())
    }

    /// Hands out the records of the source.
    fn read(&self, start: &Start, sink: Sink<'_>) -> Result<Cursor, Failure>;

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
