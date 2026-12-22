//! Records hidden one by one, by a person's decision, whatever their source
//! says of them.

use crate::{
    Error, Result, Store, public_id,
    reading::{GONE, Leaves, Writer},
    rfc3339,
};
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// For one source. Beyond, a rule on a field says it better, and a source asked
/// at each visit would refuse the question.
pub const MAX_HIDDEN: usize = 1000;

/// For the administration alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hidden {
    /// The public identifier.
    pub id: String,
    pub source: String,
    /// The source's own identifier.
    pub record: String,
    /// RFC 3339, UTC.
    pub since: String,
    pub reason: Option<String>,
    /// The source held it when it was last read. When it does not any more,
    /// its number may have changed.
    #[serde(default = "yes")]
    pub met: bool,
}

/// A list written before this was known: rather one question too many.
fn yes() -> bool {
    true
}

impl Store {
    /// Takes one record out of what is public, and keeps it out of every later
    /// reading, those under way included. It may be one the store does not
    /// hold. Waits for a reading being applied. Hidden already, it only takes
    /// the reason, if one is given.
    pub fn hide(&self, source: &str, record: &str, reason: Option<&str>) -> Result<()> {
        if !crate::is_source_key(source) || record.trim().is_empty() {
            return Err(Error::BadRequest("a record to hide".to_owned()));
        }
        let id = public_id(source, record);
        let uncited = self.write(|tx| {
            let (count, known): (usize, bool) = tx.query_row(
                "SELECT count(*), coalesce(max(id = ?2), 0) FROM hidden WHERE source = ?1",
                [source, &id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            if count >= MAX_HIDDEN && !known {
                return Err(Error::TooManyHidden);
            }
            let doc: Option<i64> = tx
                .query_row("SELECT doc FROM docs WHERE id = ?1", [&id], |r| r.get(0))
                .optional()?;
            // A closed source may have held it: nobody knows.
            tx.execute(
                "INSERT INTO hidden (id, source, record, since, reason, met)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6 OR EXISTS
                     (SELECT 1 FROM sources WHERE key = ?2 AND closed IS NOT NULL))
                 ON CONFLICT (id) DO UPDATE SET reason = coalesce(excluded.reason, reason),
                     met = max(met, excluded.met)",
                params![id, source, record, self.now(), reason, doc.is_some()],
            )?;
            let mut writer = Writer::new(tx, source, 1)?;
            if let Some(doc) = doc {
                writer.remove(doc, Leaves::Trace)?;
                tx.execute(
                    "UPDATE sources SET records = records - 1 WHERE key = ?1",
                    [source],
                )?;
            }
            writer.tell_one_away(&id)?;
            writer.finish(self.now())
        })?;
        Self::settle(&self.writer());
        self.withdrawn();
        self.sweep(source, &uncited)
    }

    /// Lets a record be public again. Nothing of it was kept: the next reading,
    /// which is a full one, brings it back if the source still has it.
    pub fn show(&self, id: &str) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "UPDATE sources SET cursor = NULL
                 WHERE key = (SELECT source FROM hidden WHERE id = ?1)",
                [id],
            )?;
            tx.execute("DELETE FROM hidden WHERE id = ?1", [id])?;
            Ok(())
        })
    }

    /// The last ones first.
    pub fn hidden(&self) -> Result<Vec<Hidden>> {
        self.read(|tx| {
            Ok(tx
                .prepare_cached(
                    "SELECT id, source, record, since, reason, met FROM hidden
                     ORDER BY since DESC, id",
                )?
                .query_map([], |r| {
                    Ok(Hidden {
                        id: r.get(0)?,
                        source: r.get(1)?,
                        record: r.get(2)?,
                        since: rfc3339(r.get(3)?),
                        reason: r.get(4)?,
                        met: r.get(5)?,
                    })
                })?
                .collect::<Result<_, _>>()?)
        })
    }

    /// Writes whether a source holds these of the records hidden from it, by
    /// its own identifiers. The others keep what was known.
    pub fn set_met(&self, source: &str, records: &BTreeSet<String>, met: bool) -> Result<()> {
        self.write(|tx| {
            for record in records {
                tx.execute(
                    "UPDATE hidden SET met = ?3 WHERE source = ?1 AND record = ?2",
                    params![source, record, met],
                )?;
            }
            Ok(())
        })
    }

    /// Those of a source, by its own identifiers: for its policy.
    pub fn hidden_of(&self, source: &str) -> Result<BTreeSet<String>> {
        self.read(|tx| {
            Ok(tx
                .prepare_cached("SELECT record FROM hidden WHERE source = ?1")?
                .query_map([source], |r| r.get(0))?
                .collect::<Result<_, _>>()?)
        })
    }
}

/// Drops from what a reading staged the records hidden since.
pub(crate) fn leave_out(tx: &Transaction) -> Result<()> {
    tx.execute(
        "UPDATE main.hidden SET met = 1
         WHERE id IN (SELECT id FROM staged.items WHERE state != ?1)",
        [GONE],
    )?;
    tx.execute(
        "DELETE FROM staged.items WHERE id IN (SELECT id FROM main.hidden)",
        [],
    )?;
    Ok(())
}
