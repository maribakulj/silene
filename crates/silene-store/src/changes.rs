//! One record, the change list, the parts of an archive.

use crate::{
    Among, Change, ChangePage, Error, Facet, Hit, Page, Result, Set, Store,
    index::{facet_code, index, name_of},
    parse_rfc3339, rfc3339,
    search::{Bits, records_with},
};
use rusqlite::{OptionalExtension, Row, Transaction, params, types::Type};
use silene_formats::names::public_id;
use silene_policy::{PublicRecord, Published};

const PUBLISHED: &str = "SELECT d.id, d.source, b.json, c.at, d.changed, d.doc FROM docs d
     JOIN bodies b USING (doc) JOIN commits c ON c.no = d.changed";

fn published(row: &Row) -> rusqlite::Result<Published> {
    let json = row.get_ref(2)?.as_str()?;
    Ok(Published {
        id: row.get(0)?,
        source: row.get(1)?,
        record: PublicRecord::from_store(json)
            .map_err(|e| rusqlite::Error::FromSqlConversionFailure(2, Type::Text, Box::new(e)))?,
        updated: rfc3339(row.get(3)?),
    })
}

fn deleted(row: &Row) -> rusqlite::Result<Change> {
    let collections = row.get_ref(2)?.as_str()?;
    Ok(Change::Deleted {
        id: row.get(0)?,
        source: row.get(1)?,
        collections: serde_json::from_str(collections)
            .map_err(|e| rusqlite::Error::FromSqlConversionFailure(2, Type::Text, Box::new(e)))?,
        at: rfc3339(row.get(3)?),
    })
}

pub(crate) fn by_number(tx: &Transaction, docs: &[i64]) -> Result<Vec<Published>> {
    let mut one = tx.prepare_cached(&format!("{PUBLISHED} WHERE d.doc = ?1"))?;
    docs.iter()
        .map(|doc| Ok(one.query_row([doc], published)?))
        .collect()
}

fn by_id(tx: &Transaction, id: &str) -> Result<Option<Published>> {
    Ok(tx
        .prepare_cached(&format!("{PUBLISHED} WHERE d.id = ?1"))?
        .query_row([id], published)
        .optional()?)
}

/// A place in the change list: after this line of this change.
#[derive(Clone)]
struct Place {
    commit: i64,
    /// Records come before the deletions of the same change.
    deletions: bool,
    doc: i64,
    id: String,
}

impl Place {
    fn write(&self) -> String {
        let Self {
            commit,
            deletions,
            doc,
            id,
        } = self;
        if *deletions {
            format!("{commit}.d.{id}")
        } else {
            format!("{commit}.r.{doc}")
        }
    }

    fn read(text: &str) -> Option<Self> {
        let mut parts = text.splitn(3, '.');
        let commit: i64 = parts.next()?.parse().ok()?;
        let (kind, last) = (parts.next()?, parts.next()?);
        let (deletions, doc, id) = match kind {
            "r" => (false, last.parse().ok()?, String::new()),
            "d" => (true, 0, last.to_owned()),
            _ => return None,
        };
        (commit >= 0 && doc >= 0).then_some(Self {
            commit,
            deletions,
            doc,
            id,
        })
    }
}

impl Store {
    pub fn get(&self, id: &str) -> Result<Option<Published>> {
        self.read(|tx| by_id(tx, id))
    }

    /// The record, or the trace of one that was public and no longer is.
    pub fn change(&self, id: &str) -> Result<Option<Change>> {
        self.read(|tx| {
            if let Some(found) = by_id(tx, id)? {
                return Ok(Some(Change::Present(Box::new(found))));
            }
            let gone = tx
                .prepare_cached(
                    "SELECT t.id, t.source, t.collections, c.at FROM tombstones t
                     JOIN commits c ON c.no = t.changed WHERE t.id = ?1",
                )?
                .query_row([id], deleted)
                .optional()?;
            // The same for any name in a closed source: whether there was such
            // a record is not said.
            match id.split_once('_') {
                Some((source, _)) if gone.is_none() => open(tx, source)?,
                _ => {}
            }
            Ok(gone)
        })
    }

    /// For each of a source's own identifiers that is published: its public
    /// identifier and its title, in the order asked.
    pub fn resolve(&self, source: &str, ids: &[&str]) -> Result<Vec<Option<(String, String)>>> {
        self.read(|tx| {
            ids.iter()
                .map(|id| {
                    let found = by_id(tx, &public_id(source, id))?;
                    Ok(found.map(|p| {
                        let title = p
                            .record
                            .title()
                            .map_or_else(|| p.id.clone(), |t| t.value.clone());
                        (p.id, title)
                    }))
                })
                .collect()
        })
    }

    /// The direct parts of a record, in the order of the source.
    pub fn children(&self, id: &str, offset: u32, limit: u32) -> Result<Page> {
        self.read(|tx| {
            let docs: Vec<i64> = tx
                .prepare_cached(
                    "SELECT doc FROM docs WHERE parent = ?1 ORDER BY doc LIMIT ?3 OFFSET ?2",
                )?
                .query_map(params![id, offset, limit.min(100)], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            Ok(Page {
                total: tx
                    .prepare_cached("SELECT count(*) FROM docs WHERE parent = ?1")?
                    .query_row([id], |r| r.get(0))?,
                hits: hits(by_number(tx, &docs)?),
                ..Page::default()
            })
        })
    }

    /// The date of the oldest line of the change list.
    pub fn earliest_change(&self) -> Result<Option<String>> {
        self.read(|tx| {
            let first: Option<i64> = tx.query_row(
                "SELECT min(at) FROM commits WHERE no IN
                 ((SELECT min(changed) FROM docs), (SELECT min(changed) FROM tombstones))",
                [],
                |r| r.get(0),
            )?;
            Ok(first.map(rfc3339))
        })
    }

    /// What changed between two dates (RFC 3339 in UTC, both included), the
    /// oldest first: each record once, at its last change, and what is gone.
    /// `resume` is the [`ChangePage::next`] of the page before, with the same
    /// dates and records. Give `until`, even "now", to keep a long list closed to
    /// the changes made while it is read.
    ///
    /// The records of a closed source are left out without a word, for nobody
    /// knows that they are deleted: asked alone, or when nothing else is left,
    /// it is [`Error::SourceClosed`].
    pub fn changes(
        &self,
        from: Option<&str>,
        until: Option<&str>,
        among: &Among,
        resume: Option<&str>,
        limit: u32,
    ) -> Result<ChangePage> {
        let date = |text: Option<&str>, default: i64| match text {
            None => Ok(default),
            Some(t) => parse_rfc3339(t).ok_or_else(|| Error::BadRequest(format!("date {t:?}"))),
        };
        let (from, until) = (date(from, i64::MIN)?, date(until, i64::MAX)?);
        let start = match resume {
            None => None,
            Some(r) => Some(Place::read(r).ok_or_else(|| Error::BadRequest("resume".to_owned()))?),
        };
        let limit = limit.clamp(1, 500) as usize;
        self.read(|tx| {
            match among.set {
                Some(Set::Source(source)) => open(tx, source)?,
                Some(Set::Collection(_)) => {}
                None => {
                    let nothing_else: bool = tx.query_row(
                        "SELECT EXISTS (SELECT 1 FROM sources WHERE closed > 0)
                         AND NOT EXISTS (SELECT 1 FROM docs)",
                        [],
                        |r| r.get(0),
                    )?;
                    if nothing_else {
                        return Err(Error::SourceClosed);
                    }
                }
            }
            let (first, last): (Option<i64>, Option<i64>) = tx.query_row(
                "SELECT min(no), max(no) FROM commits WHERE at BETWEEN ?1 AND ?2",
                [from, until],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            let (Some(first), Some(last)) = (first, last) else {
                return Ok(ChangePage::default());
            };
            let start = start.filter(|s| s.commit >= first).unwrap_or(Place {
                commit: first,
                deletions: false,
                doc: 0,
                id: String::new(),
            });
            // One more than asked, to know whether there is a rest.
            let docs = changed_docs(tx, &start, last, among, limit + 1)?;
            let gone = gone(tx, &start, last, among.set, limit + 1)?;
            let mut lines: Vec<Place> = docs;
            lines.extend(gone);
            lines.sort_by(|a, b| {
                (a.commit, a.deletions, a.doc, &a.id).cmp(&(b.commit, b.deletions, b.doc, &b.id))
            });
            if let (None, true, Some(Set::Collection(slug))) = (resume, lines.is_empty(), among.set)
                && put_away(tx, slug)?
            {
                return Err(Error::SourceClosed);
            }
            let next = (lines.len() > limit).then(|| lines[limit - 1].write());
            lines.truncate(limit);
            let mut tombstone = tx.prepare_cached(
                "SELECT t.id, t.source, t.collections, c.at FROM tombstones t
                 JOIN commits c ON c.no = t.changed WHERE t.id = ?1",
            )?;
            let changes = lines
                .iter()
                .map(|line| {
                    if line.deletions {
                        return Ok(tombstone.query_row([&line.id], deleted)?);
                    }
                    let mut one = by_number(tx, &[line.doc])?;
                    one.pop()
                        .map(|p| Change::Present(Box::new(p)))
                        .ok_or(Error::Sqlite(rusqlite::Error::QueryReturnedNoRows))
                })
                .collect::<Result<_>>()?;
            Ok(ChangePage { changes, next })
        })
    }

    /// The collections of a source are no longer published: what is deleted
    /// stays deleted, without the names of those it was in.
    pub fn forget_collections(&self, source: &str) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "UPDATE tombstones SET collections = '[]'
                 WHERE source = ?1 AND collections <> '[]'",
                [source],
            )?;
            tx.execute(
                "UPDATE away SET collections = '[]' WHERE source = ?1",
                [source],
            )?;
            Ok(())
        })
    }

    /// The collections a record belongs to, by slug: its sets.
    pub fn collections_of(item: &Published) -> Vec<String> {
        let code = facet_code(Facet::Collection);
        index(&item.source, &item.record)
            .terms
            .into_iter()
            .filter(|t| t.kind == code)
            .map(|t| t.key)
            .collect()
    }
}

/// Fails when the source is closed.
fn open(tx: &Transaction, source: &str) -> Result<()> {
    let closed = "SELECT 1 FROM sources WHERE key = ?1 AND closed IS NOT NULL";
    if tx.prepare_cached(closed)?.exists([source])? {
        return Err(Error::SourceClosed);
    }
    Ok(())
}

/// Whether a closed source has records in this collection.
fn put_away(tx: &Transaction, slug: &str) -> Result<bool> {
    let inside = "SELECT 1 FROM away, json_each(away.collections) WHERE json_each.value = ?1";
    Ok(tx.prepare_cached(inside)?.exists([slug])?)
}

fn changed_docs(
    tx: &Transaction,
    start: &Place,
    last: i64,
    among: &Among,
    limit: usize,
) -> Result<Vec<Place>> {
    let in_set: Option<Bits> = match among.set {
        None => None,
        Some(Set::Source(key)) => Some(records_with(tx, Facet::Source, std::slice::from_ref(key))?),
        Some(Set::Collection(slug)) => Some(records_with(
            tx,
            Facet::Collection,
            std::slice::from_ref(slug),
        )?),
    };
    let of_kind = match among.kinds {
        [] => None,
        kinds => {
            let kinds: Vec<String> = kinds.iter().map(name_of).collect();
            Some(records_with(tx, Facet::Kind, &kinds)?)
        }
    };
    let allowed = |doc| in_set.iter().chain(&of_kind).all(|bits| bits.has(doc));
    // The deletions of the first change are all that is left of it.
    let (commit, doc) = if start.deletions {
        (start.commit.saturating_add(1), 0)
    } else {
        (start.commit, start.doc)
    };
    let mut query = tx.prepare_cached(
        "SELECT changed, doc FROM docs INDEXED BY docs_changed
         WHERE (changed, doc) > (?1, ?2) AND changed <= ?3 AND (NOT ?4 OR parent IS NULL)
         ORDER BY changed, doc",
    )?;
    let mut rows = query.query(params![commit, doc, last, among.tops])?;
    let mut out = Vec::new();
    while out.len() < limit
        && let Some(row) = rows.next()?
    {
        let doc: i64 = row.get(1)?;
        if allowed(doc) {
            out.push(Place {
                commit: row.get(0)?,
                deletions: false,
                doc,
                id: String::new(),
            });
        }
    }
    Ok(out)
}

fn gone(
    tx: &Transaction,
    start: &Place,
    last: i64,
    set: Option<&Set>,
    limit: usize,
) -> Result<Vec<Place>> {
    let (source, collection) = match set {
        None => (None, None),
        Some(Set::Source(key)) => (Some(key), None),
        Some(Set::Collection(slug)) => (None, Some(slug)),
    };
    Ok(tx
        .prepare_cached(
            "SELECT changed, id FROM tombstones t
             WHERE (changed, id) > (?1, ?2) AND changed <= ?3
               AND (?4 IS NULL OR source = ?4)
               AND (?5 IS NULL OR EXISTS
                    (SELECT 1 FROM json_each(t.collections) j WHERE j.value = ?5))
             ORDER BY changed, id LIMIT ?6",
        )?
        .query_map(
            params![start.commit, start.id, last, source, collection, limit],
            |r| {
                Ok(Place {
                    commit: r.get(0)?,
                    deletions: true,
                    doc: 0,
                    id: r.get(1)?,
                })
            },
        )?
        .collect::<Result<_, _>>()?)
}

pub(crate) fn hits(items: Vec<Published>) -> Vec<Hit> {
    items
        .into_iter()
        .map(|item| Hit {
            item,
            snippet: None,
        })
        .collect()
}
