//! What links the catalogue to the authorities needs of the store: the terms
//! the published records cite, the records behind one, and a way to correct
//! them where they stand, without their source.

use crate::{
    EntityKind, Error, Facet, Result, Store,
    index::{entity_code, facet_code},
    reading::{Writer, given},
};
use rusqlite::{OptionalExtension, Transaction, params};
use silene_policy::{PublicRecord, Published};
use std::collections::BTreeMap;

/// The two lists of terms: by public identifier, or by folded label.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TermKind {
    Entity(EntityKind),
    Facet(Facet),
}

/// A term, as the published records cite it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Term {
    pub key: String,
    /// As most records write it.
    pub label: String,
    pub count: u64,
    /// The addresses its sources give, and in how many records.
    pub iris: Vec<(String, u64)>,
}

/// Which records [`Store::revise`] looks at.
#[derive(Debug, Clone, Copy)]
pub enum Scope<'a> {
    Source(&'a str),
    Citing(&'a [(TermKind, String)]),
}

fn code(kind: TermKind) -> u8 {
    match kind {
        TermKind::Entity(kind) => entity_code(kind),
        TermKind::Facet(facet) => facet_code(facet),
    }
}

fn number(tx: &Transaction, kind: TermKind, key: &str) -> Result<Option<i64>> {
    Ok(tx
        .prepare_cached("SELECT term FROM terms WHERE kind = ?1 AND key = ?2")?
        .query_row(params![code(kind), key], |r| r.get(0))
        .optional()?)
}

impl Store {
    /// Terms of one list, the most cited first.
    pub fn terms(&self, kind: TermKind, offset: u64, limit: u64) -> Result<Vec<Term>> {
        self.read(|tx| {
            let rows: Vec<(i64, Term)> = tx
                .prepare_cached(
                    "SELECT term, key, label, count FROM terms WHERE kind = ?1
                     ORDER BY count DESC, label LIMIT ?3 OFFSET ?2",
                )?
                .query_map(params![code(kind), offset, limit], |r| {
                    let term = Term {
                        key: r.get(1)?,
                        label: r.get(2)?,
                        count: r.get(3)?,
                        iris: Vec::new(),
                    };
                    Ok((r.get(0)?, term))
                })?
                .collect::<Result<_, _>>()?;
            rows.into_iter()
                .map(|(number, term)| with_iris(tx, number, term))
                .collect()
        })
    }

    /// `None` when no published record cites it.
    pub fn term(&self, kind: TermKind, key: &str) -> Result<Option<Term>> {
        self.read(|tx| {
            let Some(number) = number(tx, kind, key)? else {
                return Ok(None);
            };
            let term = tx
                .prepare_cached("SELECT label, count FROM terms WHERE term = ?1")?
                .query_row([number], |r| {
                    Ok(Term {
                        key: key.to_owned(),
                        label: r.get(0)?,
                        count: r.get(1)?,
                        iris: Vec::new(),
                    })
                })?;
            with_iris(tx, number, term).map(Some)
        })
    }

    /// Some of the records that cite a term, in no order that matters.
    pub fn records_of(&self, kind: TermKind, key: &str, limit: u32) -> Result<Vec<Published>> {
        let ids: Vec<String> = self.read(|tx| {
            let Some(number) = number(tx, kind, key)? else {
                return Ok(Vec::new());
            };
            Ok(tx
                .prepare_cached(
                    "SELECT d.id FROM doc_terms t JOIN docs d USING (doc)
                     WHERE t.term = ?1 LIMIT ?2",
                )?
                .query_map(params![number, limit], |r| r.get(0))?
                .collect::<Result<_, _>>()?)
        })?;
        let found: Result<Vec<_>> = ids.iter().map(|id| self.get(id)).collect();
        Ok(found?.into_iter().flatten().collect())
    }

    /// Corrects published records where they stand, all at once, and gives how
    /// many changed. For what is added to them after the policy.
    pub fn revise(
        &self,
        scope: Scope<'_>,
        change: &dyn Fn(PublicRecord) -> PublicRecord,
    ) -> Result<u64> {
        let changed = self.write(|tx| {
            let mut docs: BTreeMap<String, Vec<i64>> = BTreeMap::new();
            match scope {
                Scope::Source(source) => {
                    let all = tx
                        .prepare("SELECT doc FROM docs WHERE source = ?1 ORDER BY doc")?
                        .query_map([source], |r| r.get(0))?
                        .collect::<Result<_, _>>()?;
                    docs.insert(source.to_owned(), all);
                }
                Scope::Citing(terms) => {
                    for (kind, key) in terms {
                        let Some(number) = number(tx, *kind, key)? else {
                            continue;
                        };
                        let mut citing = tx.prepare_cached(
                            "SELECT d.source, d.doc FROM doc_terms t JOIN docs d USING (doc)
                             WHERE t.term = ?1",
                        )?;
                        let mut rows = citing.query([number])?;
                        while let Some(row) = rows.next()? {
                            docs.entry(row.get(0)?).or_default().push(row.get(1)?);
                        }
                    }
                }
            }
            let mut changed = 0;
            for (source, mut docs) in docs {
                docs.sort_unstable();
                docs.dedup();
                let mut writer = Writer::new(tx, &source, docs.len() as u64)?;
                for doc in docs {
                    let (id, body, held): (String, String, Option<String>) = tx
                        .prepare_cached(
                            "SELECT d.id, b.json, h.json FROM docs d
                             JOIN bodies b USING (doc) LEFT JOIN held h USING (doc)
                             WHERE d.doc = ?1",
                        )?
                        .query_row([doc], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
                    let before = given(&body, held.as_deref())?;
                    let after = change(before.clone());
                    if after != before {
                        writer.put(&id, &after)?;
                        changed += 1;
                    }
                }
                writer.finish(self.now())?;
            }
            Ok(changed)
        })?;
        Self::settle(&self.writer());
        Ok(changed)
    }
}

fn with_iris(tx: &Transaction, number: i64, mut term: Term) -> Result<Term> {
    term.iris = tx
        .prepare_cached(
            "SELECT text, count FROM spellings WHERE term = ?1 AND iri = 1
             ORDER BY count DESC, text LIMIT 50",
        )?
        .query_map([number], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    Ok::<_, Error>(term)
}
