//! Counting the values of the records found.

use crate::{
    Facet, FacetValue, Result, Store,
    db::lock,
    index::{facet_code, unpack},
    search::Bits,
};
use rusqlite::{Transaction, params};
use std::{collections::BTreeMap, sync::Arc};

/// Up to here the values are read record by record when they are not in memory.
const FEW: u64 = 5_000;

/// The packed values of every record, one after the other: a search that
/// finds half the catalogue counts them without a read. It holds for one
/// state of the store and is made again after a change.
pub(crate) struct Values {
    change: i64,
    /// Where those of each record number start; one more closes the list.
    starts: Vec<u32>,
    packed: Vec<u8>,
}

impl Values {
    fn read(tx: &Transaction, change: i64) -> Result<Self> {
        let mut out = Self {
            change,
            starts: vec![0],
            packed: Vec::new(),
        };
        let mut scan = tx.prepare("SELECT doc, terms FROM doc_facets ORDER BY doc")?;
        let mut rows = scan.query([])?;
        while let Some(row) = rows.next()? {
            // The numbers of records that are gone stay empty.
            out.starts.resize(row.get::<_, usize>(0)? + 1, out.end());
            out.packed
                .extend_from_slice(row.get_ref(1)?.as_blob().unwrap_or_default());
            out.starts.push(out.end());
        }
        Ok(out)
    }

    fn end(&self) -> u32 {
        u32::try_from(self.packed.len()).unwrap_or(u32::MAX)
    }

    fn of(&self, doc: i64) -> &[u8] {
        let doc = usize::try_from(doc).unwrap_or(usize::MAX - 1);
        match (self.starts.get(doc), self.starts.get(doc + 1)) {
            (Some(a), Some(b)) => self
                .packed
                .get(*a as usize..*b as usize)
                .unwrap_or_default(),
            _ => &[],
        }
    }
}

/// The number of the last change of what is public.
pub(crate) fn last_change(tx: &Transaction) -> Result<i64> {
    Ok(tx
        .prepare_cached("SELECT coalesce(max(no), 0) FROM commits")?
        .query_row([], |r| r.get(0))?)
}

impl Store {
    /// `None` when `found` records are quicker read one by one.
    fn values(&self, tx: &Transaction, found: u64) -> Result<Option<Arc<Values>>> {
        let change = last_change(tx)?;
        // Whoever comes while the values are read waits for them.
        let mut held = lock(&self.0.values);
        if let Some(values) = held.as_ref().filter(|v| v.change == change) {
            return Ok(Some(values.clone()));
        }
        if found <= FEW {
            return Ok(None);
        }
        let values = Arc::new(Values::read(tx, change)?);
        // A question that started before a change does not replace what follows.
        if held.as_ref().is_none_or(|v| v.change < change) {
            *held = Some(values.clone());
        }
        Ok(Some(values))
    }

    /// How many records of `set` have each value of `facets`.
    pub(crate) fn count(
        &self,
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
            return all(tx, facets, size, out);
        };
        // By number of the value; and for each facet, the values met.
        let mut counts: Vec<u32> = Vec::new();
        let mut met: [Vec<u32>; Facet::ALL.len()] = Default::default();
        let mut wanted = [false; Facet::ALL.len()];
        for facet in facets {
            wanted[usize::from(facet_code(*facet))] = true;
        }
        let mut tally = |packed: &[u8]| {
            unpack(packed, |facet, term| {
                let facet = usize::from(facet);
                if !wanted.get(facet).is_some_and(|w| *w) {
                    return;
                }
                let term = term as usize;
                if term >= counts.len() {
                    counts.resize(term + 1, 0);
                }
                if counts[term] == 0 {
                    met[facet].push(term as u32);
                }
                counts[term] += 1;
            });
        };
        if let Some(values) = self.values(tx, set.count())? {
            set.iter().for_each(|doc| tally(values.of(doc)));
        } else {
            let mut one = tx.prepare_cached("SELECT terms FROM doc_facets WHERE doc = ?1")?;
            for doc in set.iter() {
                one.query_row([doc], |r| {
                    tally(r.get_ref(0)?.as_blob().unwrap_or_default());
                    Ok(())
                })?;
            }
        }
        for facet in facets {
            let met = &met[usize::from(facet_code(*facet))];
            let ranked = met.iter().map(|t| (counts[*t as usize], *t)).collect();
            out.insert(*facet, named(tx, *facet, ranked, size as usize)?);
        }
        Ok(())
    }
}

/// Everything: the terms already carry their counts.
fn all(
    tx: &Transaction,
    facets: &[Facet],
    size: u32,
    out: &mut BTreeMap<Facet, Vec<FacetValue>>,
) -> Result<()> {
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
    Ok(())
}

/// The `size` most frequent values, with their names.
fn named(
    tx: &Transaction,
    facet: Facet,
    mut ranked: Vec<(u32, u32)>,
    size: usize,
) -> Result<Vec<FacetValue>> {
    // Every value as frequent as the last one kept is named, so that the
    // choice between equals is by label and not by chance.
    ranked.sort_unstable_by(|a, b| b.cmp(a));
    if let Some(least) = size.checked_sub(1).and_then(|i| ranked.get(i)).map(|r| r.0) {
        let end = ranked.partition_point(|r| r.0 >= least);
        ranked.truncate(end.min(size + 1000));
    }
    let mut name = tx.prepare_cached("SELECT key, label FROM terms WHERE term = ?1")?;
    let mut values = ranked
        .into_iter()
        .map(|(n, term)| {
            Ok(name.query_row([term], |r| {
                Ok(facet_value(facet, r.get(0)?, r.get(1)?, n.into()))
            })?)
        })
        .collect::<Result<Vec<_>>>()?;
    values.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.label.cmp(&b.label)));
    values.truncate(size);
    Ok(values)
}

/// A collection is asked for by slug, everything else as it is written.
pub(crate) fn facet_value(facet: Facet, key: String, label: String, count: u64) -> FacetValue {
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
