//! Finding, counting, suggesting.
//!
//! A search first gathers the numbers of the matching records in a bitmap.
//! The total, the page and every facet are then read from the same set.

use crate::{
    Collection, Entity, EntityKind, Error, Facet, Hit, Page, Query, Result, Sort, Store,
    Suggestion,
    changes::{by_number, hits},
    db::lock,
    facets::{facet_value, last_change},
    index::{entity_code, facet_code, facet_key, passages},
    reading::{GIVEN, LABEL, VALIDATED},
    text::{Wanted, fold, passage, prefix_expression, wanted},
};
use rusqlite::{OptionalExtension, Transaction, params};
use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
};

/// How far into a result a visitor can go. Harvesting is for the rest.
pub const MAX_DEPTH: u32 = 10_000;
const MAX_LIMIT: u32 = 100;

/// A set of record numbers.
#[derive(Clone, Default)]
pub(crate) struct Bits(Vec<u64>);

impl Bits {
    pub fn set(&mut self, doc: i64) {
        let doc = usize::try_from(doc).unwrap_or(0);
        let word = doc / 64;
        if word >= self.0.len() {
            self.0.resize(word + 1, 0);
        }
        self.0[word] |= 1 << (doc % 64);
    }

    pub fn has(&self, doc: i64) -> bool {
        let doc = usize::try_from(doc).unwrap_or(0);
        self.0
            .get(doc / 64)
            .is_some_and(|w| w >> (doc % 64) & 1 == 1)
    }

    fn and(&mut self, other: &Bits) {
        self.0.truncate(other.0.len());
        for (a, b) in self.0.iter_mut().zip(&other.0) {
            *a &= b;
        }
    }

    pub fn count(&self) -> u64 {
        self.0.iter().map(|w| u64::from(w.count_ones())).sum()
    }

    pub fn iter(&self) -> impl Iterator<Item = i64> + '_ {
        self.0.iter().enumerate().flat_map(|(i, word)| {
            let mut left = *word;
            std::iter::from_fn(move || {
                let bit = (left != 0).then(|| left.trailing_zeros())?;
                left &= left - 1;
                Some((i as i64) * 64 + i64::from(bit))
            })
        })
    }
}

fn gather(tx: &Transaction, sql: &str, params: impl rusqlite::Params) -> Result<Bits> {
    let mut query = tx.prepare_cached(sql)?;
    let mut rows = query.query(params)?;
    let mut out = Bits::default();
    while let Some(row) = rows.next()? {
        out.set(row.get(0)?);
    }
    Ok(out)
}

/// The records that have any of `values` in `facet`.
pub(crate) fn records_with(tx: &Transaction, facet: Facet, values: &[String]) -> Result<Bits> {
    let mut query = tx.prepare_cached(
        "SELECT p.doc FROM terms t JOIN doc_terms p USING (term) WHERE t.kind = ?1 AND t.key = ?2",
    )?;
    let mut out = Bits::default();
    for value in values {
        let mut rows = query.query(params![facet_code(facet), facet_key(facet, value)])?;
        while let Some(row) = rows.next()? {
            out.set(row.get(0)?);
        }
    }
    Ok(out)
}

/// What a search narrows on; `None` for "every record".
struct Found {
    /// By words and years.
    base: Option<Bits>,
    /// By facet, in the order asked.
    filters: Vec<(Facet, Bits)>,
    ranked: Option<Arc<Ranked>>,
}

/// The records that have the words asked, best answers first: those that have
/// them as typed, then those that have their singular or their plural.
pub(crate) struct Ranked {
    change: i64,
    expression: String,
    all: Bits,
    order: Vec<u32>,
}

/// Answers worth keeping, for the next page and the next visitor: ranking a
/// word half the catalogue has takes most of the time of a search.
const KEPT_FROM: usize = 2_000;
const KEPT: usize = 32;

fn rank(tx: &Transaction, change: i64, wanted: Wanted) -> Result<Ranked> {
    // A word of the title weighs three of the rest.
    let mut query = tx.prepare_cached(
        "SELECT rowid, bm25(words, 3.0, 1.0, 3.0, 1.0) FROM words WHERE words MATCH ?1",
    )?;
    let mut out = Ranked {
        change,
        all: Bits::default(),
        order: Vec::new(),
        expression: wanted.either,
    };
    let others = format!("({}) NOT ({})", out.expression, wanted.exact);
    for expression in [&wanted.exact, &others] {
        let mut scores: Vec<(f64, u32)> = Vec::new();
        let mut rows = query.query([expression])?;
        while let Some(row) = rows.next()? {
            scores.push((row.get(1)?, row.get(0)?));
        }
        scores.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        for (_, doc) in scores {
            out.all.set(doc.into());
            out.order.push(doc);
        }
    }
    Ok(out)
}

impl Found {
    /// The records left by everything but the filters on `except`.
    fn set(&self, except: Option<Facet>) -> Option<Bits> {
        self.filters
            .iter()
            .filter(|(f, _)| Some(*f) != except)
            .map(|(_, bits)| bits)
            .fold(self.base.clone(), |acc, bits| match acc {
                None => Some(bits.clone()),
                Some(mut acc) => {
                    acc.and(bits);
                    Some(acc)
                }
            })
    }
}

impl Store {
    fn ranked(&self, tx: &Transaction, wanted: Wanted) -> Result<Arc<Ranked>> {
        let change = last_change(tx)?;
        let known = lock(&self.0.ranked)
            .iter()
            .find(|r| r.change == change && r.expression == wanted.either)
            .cloned();
        if let Some(known) = known {
            return Ok(known);
        }
        let ranked = Arc::new(rank(tx, change, wanted)?);
        if ranked.order.len() >= KEPT_FROM {
            let mut kept = lock(&self.0.ranked);
            kept.retain(|r| r.change >= change);
            kept.truncate(KEPT - 1);
            kept.push_front(ranked.clone());
        }
        Ok(ranked)
    }

    fn find(&self, tx: &Transaction, query: &Query) -> Result<Found> {
        let mut parts = Vec::new();
        let mut wordless = false;
        for (text, title_only) in [(&query.text, false), (&query.title, true)] {
            if let Some(text) = text.as_ref().filter(|t| !t.trim().is_empty()) {
                match wanted(text, title_only) {
                    Some(w) => parts.push(w),
                    // Punctuation only: nothing can match it.
                    None => wordless = true,
                }
            }
        }
        let asked = parts.into_iter().reduce(|a, b| Wanted {
            exact: format!("{} AND {}", a.exact, b.exact),
            either: format!("{} AND {}", a.either, b.either),
        });
        let mut ranked = None;
        let mut base = None;
        if wordless {
            base = Some(Bits::default());
        } else if let Some(asked) = asked {
            base = Some(if query.sort == Sort::Relevance {
                ranked.insert(self.ranked(tx, asked)?).all.clone()
            } else {
                gather(
                    tx,
                    "SELECT rowid FROM words WHERE words MATCH ?1",
                    [&asked.either],
                )?
            });
        }
        if query.from_year.is_some() || query.to_year.is_some() {
            let years = gather(
                tx,
                "SELECT doc FROM docs INDEXED BY docs_first
             WHERE first_year <= ?2 AND last_year >= ?1",
                [
                    query.from_year.unwrap_or(i32::MIN),
                    query.to_year.unwrap_or(i32::MAX),
                ],
            )?;
            base = Some(match base {
                None => years,
                Some(mut words) => {
                    words.and(&years);
                    words
                }
            });
        }
        let filters = query
            .filters
            .iter()
            .map(|(facet, values)| Ok((*facet, records_with(tx, *facet, values)?)))
            .collect::<Result<_>>()?;
        Ok(Found {
            base,
            filters,
            ranked,
        })
    }
}

/// The numbers of the page asked for.
fn page(tx: &Transaction, query: &Query, found: &Found, set: Option<&Bits>) -> Result<Vec<i64>> {
    let (offset, limit) = (query.offset as usize, query.limit as usize);
    if let Some(ranked) = &found.ranked {
        return Ok(ranked
            .order
            .iter()
            .map(|doc| i64::from(*doc))
            .filter(|doc| set.is_none_or(|s| s.has(*doc)))
            .skip(offset)
            .take(limit)
            .collect());
    }
    // An index holds the order: it is walked until the page is full. What has
    // no title or no date comes last.
    let (index, column, down) = match query.sort {
        Sort::Relevance | Sort::Title => ("docs_title", "title_key", ""),
        Sort::Oldest => ("docs_first", "first_year", ""),
        Sort::Newest => ("docs_last", "last_year", "DESC"),
        Sort::RecentlyUpdated => ("docs_changed", "changed", "DESC"),
    };
    let mut out = Vec::with_capacity(limit);
    let mut skip = offset;
    for null in ["NOT NULL", "NULL"] {
        let mut walk = tx.prepare_cached(&format!(
            "SELECT doc FROM docs INDEXED BY {index} WHERE {column} IS {null}
             ORDER BY {column} {down}, doc {down}"
        ))?;
        let mut rows = walk.query([])?;
        while out.len() < limit
            && let Some(row) = rows.next()?
        {
            let doc = row.get(0)?;
            if set.is_none_or(|s| s.has(doc)) {
                if skip == 0 {
                    out.push(doc);
                } else {
                    skip -= 1;
                }
            }
        }
    }
    Ok(out)
}

impl Store {
    pub fn search(&self, query: &Query) -> Result<Page> {
        let bad = |what: &str| Err(Error::BadRequest(what.to_owned()));
        if query.limit > MAX_LIMIT || query.facet_size > MAX_LIMIT {
            return bad("limit");
        }
        if query.offset.saturating_add(query.limit) > MAX_DEPTH {
            return bad("offset");
        }
        self.read(|tx| {
            let found = self.find(tx, query)?;
            let set = found.set(None);
            let total = match &set {
                Some(set) => set.count(),
                None => tx.query_row("SELECT coalesce(sum(records), 0) FROM sources", [], |r| {
                    r.get(0)
                })?,
            };
            let docs = page(tx, query, &found, set.as_ref())?;
            let mut out = Page {
                total,
                hits: hits(by_number(tx, &docs)?),
                facets: BTreeMap::new(),
            };
            let (alone, together): (Vec<Facet>, Vec<Facet>) = query
                .facets
                .iter()
                .partition(|f| query.filters.iter().any(|(g, _)| g == *f));
            self.count(
                tx,
                &together,
                set.as_ref(),
                query.facet_size,
                &mut out.facets,
            )?;
            for facet in alone {
                let set = found.set(Some(facet));
                self.count(
                    tx,
                    &[facet],
                    set.as_ref(),
                    query.facet_size,
                    &mut out.facets,
                )?;
            }
            if let Some(text) = &query.text {
                for hit in &mut out.hits {
                    hit.snippet = snippet(hit, text);
                }
            }
            Ok(out)
        })
    }

    /// What the visitor may be typing, the last word unfinished: values, the
    /// most frequent first, and titles, those that start so first. Neither
    /// takes more than half the places the other could fill.
    pub fn suggest(&self, typed: &str, limit: u32) -> Result<Vec<Suggestion>> {
        let Some(expression) = prefix_expression(typed) else {
            return Ok(Vec::new());
        };
        let limit = limit.min(MAX_LIMIT) as usize;
        self.read(|tx| {
            let mut values = values(tx, &expression, limit)?;
            let titles = titles(tx, typed, &expression, limit)?;
            values.truncate(limit.saturating_sub(titles.len()).max(limit.div_ceil(2)));
            values.extend(titles);
            values.truncate(limit);
            Ok(values)
        })
    }

    pub fn collections(&self) -> Result<Vec<Collection>> {
        self.read(|tx| {
            Ok(tx
                .prepare_cached("SELECT key, label, count FROM terms WHERE kind = ?1 ORDER BY key")?
                .query_map([facet_code(Facet::Collection)], |r| {
                    Ok(Collection {
                        slug: r.get(0)?,
                        label: r.get(1)?,
                        count: r.get(2)?,
                    })
                })?
                .collect::<Result<_, _>>()?)
        })
    }

    /// The sources that publish something: key and number of records.
    pub fn sources(&self) -> Result<Vec<(String, u64)>> {
        self.read(|tx| {
            Ok(tx
                .prepare_cached("SELECT key, records FROM sources WHERE records > 0 ORDER BY key")?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<_, _>>()?)
        })
    }

    /// `None` when no published record cites it.
    pub fn entity(&self, id: &str) -> Result<Option<Entity>> {
        let Some(kind) = entity_kind(id) else {
            return Ok(None);
        };
        self.read(|tx| {
            let Some((term, count)) = tx
                .prepare_cached("SELECT term, count FROM terms WHERE kind = ?1 AND key = ?2")?
                .query_row(params![entity_code(kind), id], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get(1)?))
                })
                .optional()?
            else {
                return Ok(None);
            };
            let mut texts = tx.prepare_cached(
                "SELECT text FROM spellings WHERE term = ?1 AND iri = ?2
                 ORDER BY count DESC, text LIMIT 50",
            )?;
            let mut read = |of: u8| -> Result<Vec<String>> {
                Ok(texts
                    .query_map(params![term, of], |r| r.get(0))?
                    .collect::<Result<_, _>>()?)
            };
            Ok(Some(Entity {
                id: id.to_owned(),
                kind,
                labels: read(LABEL)?,
                iris: read(GIVEN)?,
                validated: read(VALIDATED)?,
                count,
            }))
        })
    }

    /// The published records that cite an entity, by title.
    pub fn citing(&self, id: &str, offset: u32, limit: u32) -> Result<Page> {
        let Some(kind) = entity_kind(id) else {
            return Ok(Page::default());
        };
        if offset.saturating_add(limit) > MAX_DEPTH {
            return Err(Error::BadRequest("offset".to_owned()));
        }
        self.read(|tx| {
            let set = gather(
                tx,
                "SELECT p.doc FROM terms t JOIN doc_terms p USING (term)
                 WHERE t.kind = ?1 AND t.key = ?2",
                params![entity_code(kind), id],
            )?;
            let query = Query {
                offset,
                limit: limit.min(MAX_LIMIT),
                sort: Sort::Title,
                ..Query::default()
            };
            let found = Found {
                base: None,
                filters: Vec::new(),
                ranked: None,
            };
            let docs = page(tx, &query, &found, Some(&set))?;
            Ok(Page {
                total: set.count(),
                hits: hits(by_number(tx, &docs)?),
                ..Page::default()
            })
        })
    }
}

fn values(tx: &Transaction, expression: &str, limit: usize) -> Result<Vec<Suggestion>> {
    // Not the closed lists (source, kind…): nobody types those.
    let mut query = tx.prepare_cached(
        "SELECT t.kind, t.key, t.label, t.count FROM term_words w
         JOIN terms t ON t.term = w.rowid
         WHERE term_words MATCH ?1 ORDER BY t.count DESC, t.label",
    )?;
    let mut rows = query.query([expression])?;
    let mut out = Vec::new();
    while out.len() < limit
        && let Some(row) = rows.next()?
    {
        let kind: usize = row.get(0)?;
        let Some(facet) = Facet::ALL.get(kind).copied() else {
            continue;
        };
        if matches!(
            facet,
            Facet::Source | Facet::Domain | Facet::Kind | Facet::Language | Facet::HasImage
        ) {
            continue;
        }
        out.push(Suggestion::Value {
            facet,
            value: facet_value(facet, row.get(1)?, row.get(2)?, row.get(3)?),
        });
    }
    Ok(out)
}

fn titles(
    tx: &Transaction,
    typed: &str,
    expression: &str,
    limit: usize,
) -> Result<Vec<Suggestion>> {
    let start = fold(typed);
    let mut docs: Vec<i64> = tx
        .prepare_cached(
            "SELECT min(doc) FROM docs INDEXED BY docs_title
             WHERE title_key >= ?1 AND title_key < ?1 || char(0x10FFFF)
             GROUP BY title_key ORDER BY title_key LIMIT ?2",
        )?
        .query_map(params![start, limit], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    if docs.len() < limit {
        let more = tx
            .prepare_cached("SELECT rowid FROM words WHERE words MATCH ?1 LIMIT ?2")?
            .query_map(params![format!("title : ({expression})"), limit * 2], |r| {
                r.get(0)
            })?
            .collect::<Result<Vec<i64>, _>>()?;
        docs.extend(more);
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in by_number(tx, &docs)? {
        let Some(title) = item.record.title().map(|t| t.value.clone()) else {
            continue;
        };
        if out.len() < limit && seen.insert(fold(&title)) {
            out.push(Suggestion::Record { id: item.id, title });
        }
    }
    Ok(out)
}

fn entity_kind(id: &str) -> Option<EntityKind> {
    let (name, _) = id.split_once('-')?;
    use EntityKind::{Agent, Concept, Event, Place, Set};
    [Agent, Place, Concept, Event, Set]
        .into_iter()
        .find(|k| k.name() == name)
}

/// The first passage that holds the visitor's words, when the title does not
/// already show them all.
fn snippet(hit: &Hit, typed: &str) -> Option<(String, Vec<(usize, usize)>)> {
    passages(&hit.item.record)
        .find_map(|text| passage(text, typed))
        .map(|(text, marks)| (text, marks.into_iter().map(|m| (m.start, m.end)).collect()))
}
