//! Finding, counting, suggesting.
//!
//! A search first gathers the numbers of the matching records in a bitmap.
//! The total, the page and every facet are then read from the same set.

use crate::{
    Collection, Entity, EntityKind, Error, Facet, FacetValue, Hit, Page, Query, Result, Sort,
    Store, Suggestion,
    changes::{by_number, hits},
    index::{entity_code, facet_code, facet_key, passages, unpack},
    text::{match_expression, passage, prefix_expression},
};
use rusqlite::{OptionalExtension, Transaction, params};
use std::collections::{BTreeMap, HashMap};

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

    fn count(&self) -> u64 {
        self.0.iter().map(|w| u64::from(w.count_ones())).sum()
    }

    fn iter(&self) -> impl Iterator<Item = i64> + '_ {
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
    /// How well each record answers the words, best (lowest) first.
    scores: Option<Vec<(f64, i64)>>,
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

fn find(tx: &Transaction, query: &Query) -> Result<Found> {
    let mut parts = Vec::new();
    let mut wordless = false;
    for (text, column) in [(&query.text, ""), (&query.title, "title : ")] {
        if let Some(text) = text.as_ref().filter(|t| !t.trim().is_empty()) {
            match match_expression(text) {
                Some(e) => parts.push(format!("{column}({e})")),
                // Punctuation only: nothing can match it.
                None => wordless = true,
            }
        }
    }
    let mut scores = None;
    let mut base = None;
    if wordless {
        base = Some(Bits::default());
    } else if !parts.is_empty() {
        let expression = parts.join(" AND ");
        if query.sort == Sort::Relevance {
            let mut ranked = Vec::new();
            let mut bits = Bits::default();
            // A word of the title weighs three of the rest.
            let mut rows = tx.prepare_cached(
                "SELECT rowid, bm25(words, 3.0, 1.0) FROM words WHERE words MATCH ?1",
            )?;
            let mut rows = rows.query([&expression])?;
            while let Some(row) = rows.next()? {
                let doc = row.get(0)?;
                bits.set(doc);
                ranked.push((row.get::<_, f64>(1)?, doc));
            }
            scores = Some(ranked);
            base = Some(bits);
        } else {
            base = Some(gather(
                tx,
                "SELECT rowid FROM words WHERE words MATCH ?1",
                [&expression],
            )?);
        }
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
        scores,
    })
}

/// The numbers of the page asked for.
fn page(tx: &Transaction, query: &Query, found: &Found, set: Option<&Bits>) -> Result<Vec<i64>> {
    let (offset, limit) = (query.offset as usize, query.limit as usize);
    if let Some(scores) = &found.scores {
        let mut kept: Vec<(f64, i64)> = scores
            .iter()
            .filter(|(_, doc)| set.is_none_or(|s| s.has(*doc)))
            .copied()
            .collect();
        let order = |a: &(f64, i64), b: &(f64, i64)| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1));
        let end = (offset + limit).min(kept.len());
        if end < kept.len() {
            kept.select_nth_unstable_by(end, order);
            kept.truncate(end);
        }
        kept.sort_unstable_by(order);
        return Ok(kept.into_iter().skip(offset).map(|(_, doc)| doc).collect());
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

/// How many records of `set` have each value of `facets`.
fn count(
    tx: &Transaction,
    facets: &[Facet],
    set: Option<&Bits>,
    size: u32,
    out: &mut BTreeMap<Facet, Vec<FacetValue>>,
) -> Result<()> {
    if facets.is_empty() {
        return Ok(());
    }
    let Some(set) = set else {
        // Everything: the terms already carry their counts.
        for facet in facets {
            let values = tx
                .prepare_cached(
                    "SELECT key, label, count FROM terms WHERE kind = ?1
                     ORDER BY count DESC, label LIMIT ?2",
                )?
                .query_map(params![facet_code(*facet), size], |r| {
                    Ok(facet_value(*facet, r.get(0)?, r.get(1)?, r.get(2)?))
                })?
                .collect::<Result<_, _>>()?;
            out.insert(*facet, values);
        }
        return Ok(());
    };
    let mut counts: [Option<HashMap<u32, u64>>; Facet::ALL.len()] = Default::default();
    for facet in facets {
        counts[usize::from(facet_code(*facet))] = Some(HashMap::new());
    }
    let mut tally = |packed: &[u8]| {
        unpack(packed, |facet, term| {
            if let Some(Some(c)) = counts.get_mut(usize::from(facet)) {
                *c.entry(term).or_default() += 1;
            }
        });
    };
    let found = set.count();
    let all: u64 = tx.query_row("SELECT coalesce(sum(records), 0) FROM sources", [], |r| {
        r.get(0)
    })?;
    if found * 8 > all {
        let mut scan = tx.prepare_cached("SELECT doc, terms FROM doc_facets")?;
        let mut rows = scan.query([])?;
        while let Some(row) = rows.next()? {
            if set.has(row.get(0)?) {
                tally(row.get_ref(1)?.as_blob().unwrap_or_default());
            }
        }
    } else {
        let mut one = tx.prepare_cached("SELECT terms FROM doc_facets WHERE doc = ?1")?;
        for doc in set.iter() {
            one.query_row([doc], |r| {
                tally(r.get_ref(0)?.as_blob().unwrap_or_default());
                Ok(())
            })?;
        }
    }
    let mut name = tx.prepare_cached("SELECT key, label FROM terms WHERE term = ?1")?;
    for facet in facets {
        let counted = counts[usize::from(facet_code(*facet))]
            .take()
            .unwrap_or_default();
        let mut ranked: Vec<(u64, u32)> = counted.into_iter().map(|(t, n)| (n, t)).collect();
        // Every value as frequent as the last one kept is named, so that the
        // choice between equals is by label and not by chance.
        let size = size as usize;
        ranked.sort_unstable_by(|a, b| b.cmp(a));
        if let Some(least) = size.checked_sub(1).and_then(|i| ranked.get(i)).map(|r| r.0) {
            let end = ranked.partition_point(|r| r.0 >= least);
            ranked.truncate(end.min(size + 1000));
        }
        let mut values = ranked
            .into_iter()
            .map(|(n, term)| {
                Ok(name.query_row([term], |r| Ok(facet_value(*facet, r.get(0)?, r.get(1)?, n)))?)
            })
            .collect::<Result<Vec<_>>>()?;
        values.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.label.cmp(&b.label)));
        values.truncate(size);
        out.insert(*facet, values);
    }
    Ok(())
}

/// A collection is asked for by slug, everything else as it is written.
fn facet_value(facet: Facet, key: String, label: String, count: u64) -> FacetValue {
    FacetValue {
        value: if facet == Facet::Collection {
            key
        } else {
            label.clone()
        },
        label,
        count,
    }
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
            let found = find(tx, query)?;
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
            count(
                tx,
                &together,
                set.as_ref(),
                query.facet_size,
                &mut out.facets,
            )?;
            for facet in alone {
                let set = found.set(Some(facet));
                count(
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

    /// Values starting with the words typed, the last one unfinished; the most
    /// frequent first.
    pub fn suggest(&self, typed: &str, limit: u32) -> Result<Vec<Suggestion>> {
        let Some(expression) = prefix_expression(typed) else {
            return Ok(Vec::new());
        };
        self.read(|tx| {
            // Not the closed lists (source, kind…): nobody types those.
            let mut query = tx.prepare_cached(
                "SELECT t.kind, t.key, t.label, t.count FROM term_words w
                 JOIN terms t ON t.term = w.rowid
                 WHERE term_words MATCH ?1 ORDER BY t.count DESC, t.label",
            )?;
            let mut rows = query.query([expression])?;
            let mut out = Vec::new();
            while out.len() < limit.min(MAX_LIMIT) as usize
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
                out.push(Suggestion {
                    facet,
                    value: facet_value(facet, row.get(1)?, row.get(2)?, row.get(3)?),
                });
            }
            Ok(out)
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
            let mut read = |iri: bool| -> Result<Vec<String>> {
                Ok(texts
                    .query_map(params![term, iri], |r| r.get(0))?
                    .collect::<Result<_, _>>()?)
            };
            Ok(Some(Entity {
                id: id.to_owned(),
                kind,
                labels: read(false)?,
                iris: read(true)?,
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
                scores: None,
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

fn entity_kind(id: &str) -> Option<EntityKind> {
    let (name, _) = id.split_once('-')?;
    [EntityKind::Agent, EntityKind::Place, EntityKind::Concept]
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
