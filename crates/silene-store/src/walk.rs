//! Reading very many records, in small questions: whoever takes them slowly
//! holds nothing of the store meanwhile.

use crate::{Facet, Result, Store, changes::by_number, index::facet_code};
use rusqlite::params;
use silene_policy::Published;
use std::vec::IntoIter;

const BATCH: u32 = 200;

enum Of {
    All,
    Collection(String),
    Parent(String),
}

/// Records in the order they came. One that changes meanwhile is given once,
/// as it was or as it is; it ends after an error.
pub struct Records {
    store: Store,
    of: Of,
    /// The number of the last one read.
    after: i64,
    read: IntoIter<Published>,
    over: bool,
}

impl Records {
    fn new(store: &Store, of: Of) -> Self {
        Self {
            store: store.clone(),
            of,
            after: 0,
            read: Vec::new().into_iter(),
            over: false,
        }
    }

    fn more(&mut self) -> Result<()> {
        let (sql, key) = match &self.of {
            Of::All => (
                "SELECT doc FROM docs WHERE ?1 = '' AND doc > ?2 ORDER BY doc LIMIT ?3".to_owned(),
                "",
            ),
            Of::Collection(slug) => (
                format!(
                    "SELECT doc FROM doc_terms WHERE term =
                     (SELECT term FROM terms WHERE kind = {} AND key = ?1)
                     AND doc > ?2 ORDER BY doc LIMIT ?3",
                    facet_code(Facet::Collection)
                ),
                slug.as_str(),
            ),
            Of::Parent(id) => (
                "SELECT doc FROM docs WHERE parent = ?1 AND doc > ?2 ORDER BY doc LIMIT ?3"
                    .to_owned(),
                id.as_str(),
            ),
        };
        let after = self.after;
        let (docs, read) = self.store.read(|tx| {
            let docs: Vec<i64> = tx
                .prepare_cached(&sql)?
                .query_map(params![key, after, BATCH], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            let read = by_number(tx, &docs)?;
            Ok((docs, read))
        })?;
        self.after = docs.last().copied().unwrap_or(after);
        self.over = docs.len() < BATCH as usize;
        self.read = read.into_iter();
        Ok(())
    }
}

impl Iterator for Records {
    type Item = Result<Published>;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(next) = self.read.next() {
            return Some(Ok(next));
        }
        if self.over {
            return None;
        }
        if let Err(error) = self.more() {
            self.over = true;
            return Some(Err(error));
        }
        self.read.next().map(Ok)
    }
}

/// A record and all that stands below it, each before what it holds, with its
/// depth.
pub struct Tree {
    store: Store,
    top: Option<Published>,
    open: Vec<Records>,
}

impl Iterator for Tree {
    type Item = Result<(usize, Published)>;

    fn next(&mut self) -> Option<Self::Item> {
        let found = match self.top.take() {
            Some(top) => top,
            None => loop {
                match self.open.last_mut()?.next() {
                    None => drop(self.open.pop()),
                    // A tree that changes while it is read must not turn round.
                    Some(Ok(item)) if self.holds(&item.id) => {}
                    Some(Ok(item)) => break item,
                    Some(Err(error)) => {
                        self.open.clear();
                        return Some(Err(error));
                    }
                }
            },
        };
        let depth = self.open.len();
        let below = Of::Parent(found.id.clone());
        self.open.push(Records::new(&self.store, below));
        Some(Ok((depth, found)))
    }
}

impl Tree {
    fn holds(&self, id: &str) -> bool {
        let is = |r: &Records| matches!(&r.of, Of::Parent(parent) if parent == id);
        self.open.iter().any(is)
    }
}

impl Store {
    pub fn records(&self) -> Records {
        Records::new(self, Of::All)
    }

    /// The records of a collection, by its slug.
    pub fn records_in(&self, collection: &str) -> Records {
        Records::new(self, Of::Collection(collection.to_owned()))
    }

    pub fn tree(&self, top: Published) -> Tree {
        Tree {
            store: self.clone(),
            top: Some(top),
            open: Vec::new(),
        }
    }
}
