//! Reading a source: prepared beside the store, applied in one transaction.

use crate::{
    Error, Facet, Mode, Result, SourceState, Store,
    db::{lock, meta, private_file, source_state},
    index::{self, ENTITIES, facet_code, index, pack},
    media,
    names::is_source_key,
    staging,
    text::fold,
};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use sha2::{Digest, Sha256};
use silene_formats::names::public_id;
use silene_model::{Record, Text, Title};
use silene_policy::{PublicRecord, Withheld};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::PathBuf,
};

/// From this many removals, the word index is cleaned at the end, at once,
/// instead of record by record.
const BULK: u64 = 2_000;

/// Below this, a source that loses most of its records is only small.
const SHRINK_FROM: u64 = 10;

const SAME: i64 = 0;
const PUT: i64 = 1;
pub(crate) const GONE: i64 = 2;

/// One reading of one source. Dropped without [`Reading::commit`], it leaves
/// what is published untouched, and nothing of itself.
///
/// A long one can survive a stopped program: what was staged before the last
/// [`Reading::checkpoint`] is found again by [`Store::resume`].
pub struct Reading {
    pub(crate) store: Store,
    pub(crate) source: String,
    mode: Mode,
    policy_revision: u32,
    path: PathBuf,
    /// Gone once the reading is ready to be applied.
    pub(crate) staged: Option<Connection>,
    /// Whether the last checkpoint covers everything staged.
    pub(crate) covered: bool,
    /// The pictures this reading made or found.
    pub(crate) media: HashSet<String>,
    kept: bool,
    done: bool,
}

impl Store {
    /// Starts reading `source`. One reading at a time for each source.
    pub fn begin(&self, source: &str, mode: Mode, policy_revision: u32) -> Result<Reading> {
        let mut reading = self.reading(source, mode, policy_revision)?;
        let state = self.source_state(source)?;
        let older_rules = |s: &SourceState| s.policy_revision != policy_revision;
        let too_little = |s: &SourceState| older_rules(s) || s.closed.is_some();
        if mode == Mode::Incremental && state.as_ref().is_some_and(too_little) {
            return Err(Error::FullNeeded);
        }
        self.discard(source)?;
        drop(private_file(&reading.path)?);
        let staged = staging::open(&reading.path)?;
        staged.pragma_update(None, "user_version", staging::VERSION)?;
        staged.execute_batch(
            "BEGIN;
             CREATE TABLE items (
                 seq INTEGER PRIMARY KEY, id TEXT NOT NULL UNIQUE, state INTEGER NOT NULL, json TEXT
             );
             CREATE TABLE media (id TEXT PRIMARY KEY) WITHOUT ROWID;
             CREATE TABLE about (mode TEXT, policy INTEGER, base TEXT, token TEXT, at INTEGER);",
        )?;
        staged.execute(
            "INSERT INTO about (mode, policy, base) VALUES (?1, ?2, ?3)",
            params![format!("{mode:?}"), policy_revision, base(state)],
        )?;
        reading.staged = Some(staged);
        Ok(reading)
    }

    /// The reading of `source` that a stopped program or [`Reading::keep`]
    /// left, as it was at its last checkpoint, with that checkpoint's token.
    /// `None` when there is none, or when it was made in another mode, under
    /// other rules, or against another state of the source: it is then deleted.
    pub fn resume(
        &self,
        source: &str,
        mode: Mode,
        policy_revision: u32,
    ) -> Result<Option<(Reading, String)>> {
        let mut reading = self.reading(source, mode, policy_revision)?;
        let Some(token) = staging::token(&reading.path, self.now()) else {
            self.discard(source)?;
            return Ok(None);
        };
        let staged = staging::open(&reading.path)?;
        let state = self.source_state(source)?;
        let fits: bool = staged.query_row(
            "SELECT mode = ?1 AND policy = ?2 AND base = ?3 FROM about",
            params![format!("{mode:?}"), policy_revision, base(state)],
            |r| r.get(0),
        )?;
        if !fits {
            drop(staged);
            self.discard(source)?;
            return Ok(None);
        }
        staged.execute_batch("BEGIN")?;
        reading.media = staging::media(&reading.path);
        reading.staged = Some(staged);
        reading.covered = true;
        Ok(Some((reading, token)))
    }

    /// Takes the source; dropping the reading frees it.
    fn reading(&self, source: &str, mode: Mode, policy_revision: u32) -> Result<Reading> {
        if !is_source_key(source) {
            return Err(Error::BadRequest(format!("source key {source:?}")));
        }
        self.reserve(source)?;
        Ok(Reading {
            store: self.clone(),
            source: source.to_owned(),
            mode,
            policy_revision,
            path: staging::path(&self.0.path, source),
            staged: None,
            covered: false,
            media: HashSet::new(),
            kept: false,
            done: false,
        })
    }

    fn reserve(&self, source: &str) -> Result<()> {
        if lock(&self.0.busy).insert(source.to_owned()) {
            Ok(())
        } else {
            Err(Error::Busy)
        }
    }

    /// Removes what a kept reading of the source left.
    fn discard(&self, source: &str) -> Result<()> {
        let path = staging::path(&self.0.path, source);
        let pictures = staging::media(&path);
        staging::remove(&path)?;
        self.sweep(source, &pictures)
    }

    fn release(&self, source: &str) {
        lock(&self.0.busy).remove(source);
    }

    /// Withdraws a source and everything it published. What the public had
    /// seen leaves a tombstone.
    pub fn forget_source(&self, source: &str) -> Result<()> {
        self.reserve(source)?;
        let out = self.discard(source).and_then(|()| {
            let uncited = self.write(|tx| {
                let docs = numbers(tx, "SELECT doc FROM docs WHERE source = ?1", source)?;
                let mut writer = Writer::new(tx, source, docs.len() as u64)?;
                for doc in docs {
                    writer.remove(doc, Leaves::Trace)?;
                }
                writer.tell_away()?;
                tx.execute("DELETE FROM sources WHERE key = ?1", [source])?;
                writer.finish(self.now())
            })?;
            Self::settle(&self.writer());
            self.withdrawn();
            self.sweep(source, &uncited)
        });
        self.release(source);
        out
    }

    /// Takes a source out of what is public until its next reading, which has
    /// to be a full one: it could not be read for so long that nobody knows
    /// what it hides by now. Its records are not told as deleted. When it opens
    /// again they are all dated anew, for those who listed the changes in the
    /// meantime, and those that are gone are told.
    pub fn close_source(&self, source: &str) -> Result<()> {
        self.reserve(source)?;
        let out = self.discard(source).and_then(|()| {
            let uncited = self.write(|tx| {
                let docs = numbers(tx, "SELECT doc FROM docs WHERE source = ?1", source)?;
                let mut writer = Writer::new(tx, source, docs.len() as u64)?;
                for doc in docs {
                    writer.remove(doc, Leaves::Away)?;
                }
                tx.execute(
                    "UPDATE sources SET closed = records, records = 0, cursor = NULL
                     WHERE key = ?1 AND closed IS NULL",
                    [source],
                )?;
                writer.finish(self.now())
            })?;
            Self::settle(&self.writer());
            self.withdrawn();
            self.sweep(source, &uncited)
        });
        self.release(source);
        out
    }
}

fn configure_words(tx: &Transaction, option: &str) -> Result<()> {
    for table in ["words", "term_words"] {
        tx.execute_batch(&format!(
            "INSERT INTO {table} ({table}, rank) VALUES ({option})"
        ))?;
    }
    Ok(())
}

fn numbers(tx: &Transaction, sql: &str, source: &str) -> Result<Vec<i64>> {
    Ok(tx
        .prepare(sql)?
        .query_map([source], |r| r.get(0))?
        .collect::<Result<_, _>>()?)
}

/// The record without what it calls the others: this alone is written, even
/// while a reading is prepared.
fn unnamed(record: PublicRecord) -> PublicRecord {
    record.linked(|_| Some(None), &mut Withheld::new())
}

/// The record as the last reading gave it, from what is kept of it.
pub(crate) fn given(body: &str, held: Option<&str>) -> Result<PublicRecord> {
    Ok(match held {
        Some(held) => PublicRecord::from_store(held)?,
        None => unnamed(PublicRecord::from_store(body)?),
    })
}

impl Reading {
    /// Adds a record, or replaces it. The last one given for an identifier wins.
    /// `true`: the public does not have it yet.
    pub fn put(&mut self, record: &PublicRecord) -> Result<bool> {
        let id = public_id(&self.source, &record.id);
        let record = unnamed(record.clone());
        let json = serde_json::to_string(&record)?;
        let kept: Option<(String, Option<String>)> = self.store.read(|tx| {
            Ok(tx
                .prepare_cached(
                    "SELECT b.json, h.json FROM docs d
                     JOIN bodies b USING (doc) LEFT JOIN held h USING (doc) WHERE d.id = ?1",
                )?
                .query_row([&id], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?)
        })?;
        let new = kept.is_none();
        let same = match kept {
            None => false,
            // Read again only when the names of links make the difference.
            Some((body, held)) => {
                held.as_ref().unwrap_or(&body) == &json
                    || held.is_none()
                        && record.links().any(|l| l.record_id.is_some())
                        && given(&body, None)? == record
            }
        };
        match same {
            true => self.stage(&id, SAME, None)?,
            false => self.stage(&id, PUT, Some(&json))?,
        }
        Ok(new)
    }

    /// Takes a record out, by the source's own identifier.
    pub fn delete(&mut self, record_id: &str) -> Result<()> {
        self.stage(&public_id(&self.source, record_id), GONE, None)
    }

    fn stage(&mut self, id: &str, state: i64, json: Option<&str>) -> Result<()> {
        let staged = self.staged.as_ref().ok_or_else(closed)?;
        staged
            .prepare_cached("INSERT OR REPLACE INTO items (id, state, json) VALUES (?1, ?2, ?3)")?
            .execute(params![id, state, json])?;
        self.covered = false;
        Ok(())
    }

    /// How many records this reading was told of, each counted once.
    pub fn told(&self) -> Result<u64> {
        let staged = self.staged.as_ref().ok_or_else(closed)?;
        Ok(staged.query_row("SELECT count(*) FROM items", [], |r| r.get(0))?)
    }

    /// Makes what is staged durable, together with `token`: where the caller
    /// goes on from. A program stopped later resumes here; what it staged
    /// since is discarded.
    pub fn checkpoint(&mut self, token: &str) -> Result<()> {
        let staged = self.staged.as_ref().ok_or_else(closed)?;
        staged.execute(
            "UPDATE about SET token = ?1, at = ?2",
            params![token, self.store.now()],
        )?;
        staged.execute_batch("COMMIT; BEGIN")?;
        self.covered = true;
        Ok(())
    }

    /// Leaves the reading as it was at its last checkpoint, for a later
    /// [`Store::resume`]: after a failure that will pass. Without a checkpoint
    /// nothing is left.
    pub fn keep(mut self) {
        self.kept = true;
    }

    /// Replaces what the public sees, all at once. After [`Error::Shrunk`] the
    /// reading is still there: it can be applied with `allow_shrink`, or
    /// dropped; after a checkpoint made just before, also kept. `cursor` is
    /// kept as given, for the next incremental reading.
    pub fn commit(&mut self, cursor: Option<String>, allow_shrink: bool) -> Result<SourceState> {
        if self.done {
            return Err(closed());
        }
        if let Some(staged) = self.staged.take() {
            if !self.covered {
                // What follows the checkpoint can no longer be told apart.
                staged.execute("UPDATE about SET token = NULL", [])?;
            }
            staged.execute_batch("COMMIT")?;
        }
        let path = self
            .path
            .to_str()
            .ok_or_else(|| Error::BadRequest("the data folder's name is not Unicode".to_owned()))?;
        let mut db = self.store.writer();
        db.execute("ATTACH DATABASE ?1 AS staged", [path])?;
        let applied: Result<_> = (|| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let applied = self.apply(&tx, cursor, allow_shrink)?;
            tx.commit()?;
            if applied.2 {
                self.store.withdrawn();
            }
            Ok(applied)
        })();
        db.execute_batch("DETACH DATABASE staged")?;
        Store::settle(&db);
        drop(db);
        let (state, uncited, _) = applied?;
        self.done = true;
        let mut pictures = std::mem::take(&mut self.media);
        pictures.extend(uncited);
        // The reading is applied, whatever becomes of files nobody sees: they
        // are looked at again at the next opening.
        let _ = self.store.sweep(&self.source, &pictures);
        Ok(state)
    }

    fn apply(
        &self,
        tx: &Transaction,
        cursor: Option<String>,
        allow_shrink: bool,
    ) -> Result<(SourceState, HashSet<String>, bool)> {
        crate::hidden::leave_out(tx)?;
        let source = self.source.as_str();
        let count = |sql: &str| -> Result<u64> { Ok(tx.query_row(sql, [], |r| r.get(0))?) };
        let state = source_state(tx, source)?.unwrap_or_default();
        let (old, closed_with) = (state.records, state.closed);
        let gone = numbers(
            tx,
            match self.mode {
                Mode::Full => {
                    "SELECT doc FROM docs d WHERE source = ?1 AND NOT EXISTS
                     (SELECT 1 FROM staged.items i WHERE i.id = d.id AND i.state <> 2)"
                }
                Mode::Incremental => {
                    "SELECT d.doc FROM staged.items i JOIN docs d ON d.id = i.id
                     WHERE i.state = 2 AND d.source = ?1"
                }
            },
            source,
        )?;
        let added = count(
            "SELECT count(*) FROM staged.items i WHERE state = 1
             AND NOT EXISTS (SELECT 1 FROM main.docs d WHERE d.id = i.id)",
        )?;
        let new = old + added - gone.len() as u64;
        let had = closed_with.unwrap_or(old);
        let lost_most = had >= SHRINK_FROM && new * 2 < had;
        if (lost_most || (new == 0 && had > 0)) && !allow_shrink {
            return Err(Error::Shrunk { old: had, new });
        }

        let replaced = count("SELECT count(*) FROM staged.items WHERE state = 1")? - added;
        let mut writer = Writer::new(tx, source, replaced + gone.len() as u64)?;
        writer.staged = true;
        let withdrawn = !gone.is_empty();
        for doc in gone {
            writer.remove(doc, Leaves::Trace)?;
        }
        writer.reopening = closed_with.is_some();
        let mut items =
            tx.prepare("SELECT id, json FROM staged.items WHERE state = 1 ORDER BY seq")?;
        let mut items = items.query([])?;
        while let Some(item) = items.next()? {
            let id: String = item.get(0)?;
            let json: String = item.get(1)?;
            writer.put(&id, &PublicRecord::from_store(&json)?)?;
        }
        if closed_with.is_some() {
            writer.tell_away()?;
        }
        let now = self.store.now();
        let uncited = writer.finish(now)?;
        tx.execute(
            "INSERT OR REPLACE INTO sources (key, records, last_success, cursor, policy_revision)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![source, new, now, cursor, self.policy_revision],
        )?;
        let state = source_state(tx, source)?.ok_or_else(closed)?;
        Ok((state, uncited, withdrawn))
    }
}

impl Drop for Reading {
    fn drop(&mut self) {
        // Closing takes back what follows the last checkpoint.
        self.staged = None;
        let left =
            self.kept && !self.done && staging::token(&self.path, self.store.now()).is_some();
        let mut pictures = std::mem::take(&mut self.media);
        if left {
            for id in staging::media(&self.path) {
                pictures.remove(&id);
            }
        }
        // Nothing public depends on it: the next opening does it if this fails.
        let _ = self.store.sweep(&self.source, &pictures);
        if !left {
            // If a file stays, the next opening removes it.
            let _ = staging::remove(&self.path);
        }
        self.store.release(&self.source);
    }
}

/// The state of the source a reading is compared with. If it is another one
/// later (a restored backup), "unchanged" no longer means anything.
fn base(state: Option<SourceState>) -> String {
    state
        .map(|s| format!("{} {}", s.last_success.unwrap_or_default(), s.records))
        .unwrap_or_default()
}

pub(crate) fn closed() -> Error {
    Error::BadRequest("this reading is over".to_owned())
}

/// What a record leaves behind where it stood.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Leaves {
    /// It is written again at once.
    Nothing,
    /// A tombstone, if the public had seen it.
    Trace,
    /// Its name in `away`, if the public had seen it.
    Away,
}

/// Keeps every table in step inside one transaction.
pub(crate) struct Writer<'a> {
    tx: &'a Transaction<'a>,
    source: &'a str,
    /// The change being made, numbered at the first difference.
    commit: Option<i64>,
    serving: bool,
    bulk: bool,
    terms: HashMap<(u8, String), Term>,
    /// New (term, record) pairs, written in order: much faster than as they come.
    pairs: Vec<(u32, i64)>,
    /// Pictures some record no longer cites.
    uncited: HashSet<String>,
    /// The records something was taken from below.
    lighter: HashSet<String>,
    /// Whether what a reading staged is about to be published too.
    staged: bool,
    /// Whether the source was closed until this change.
    reopening: bool,
    /// The records that appeared, are gone, or have another title.
    moved: HashSet<String>,
    /// What [`Writer::named`] answered lately.
    names: HashMap<String, Option<Option<Text>>>,
}

#[derive(Default)]
struct Term {
    number: u32,
    count: i64,
    /// What it is, the text, and how many more records use it.
    spellings: HashMap<(u8, String), i64>,
}

/// What a row of `spellings` is: a way to write the term, an address its
/// sources give, or one the institution validated.
pub(crate) const LABEL: u8 = 0;
pub(crate) const GIVEN: u8 = 1;
pub(crate) const VALIDATED: u8 = 2;

/// How `links` writes a public identifier.
fn target(id: &str) -> i64 {
    let digest = Sha256::digest(id.as_bytes());
    let mut first = [0; 8];
    first.copy_from_slice(&digest[..8]);
    i64::from_be_bytes(first)
}

/// Pairs held in memory before they are written.
const PAIRS: usize = 1_000_000;
/// And names of linked records.
const NAMES: usize = 50_000;

impl<'a> Writer<'a> {
    pub(crate) fn new(tx: &'a Transaction<'a>, source: &'a str, removals: u64) -> Result<Self> {
        let bulk = removals > BULK;
        if bulk {
            configure_words(tx, "'secure-delete', 0")?;
        }
        Ok(Self {
            bulk,
            tx,
            source,
            commit: None,
            serving: meta(tx, "serving")? == Some(1),
            terms: HashMap::new(),
            pairs: Vec::new(),
            uncited: HashSet::new(),
            lighter: HashSet::new(),
            staged: false,
            reopening: false,
            moved: HashSet::new(),
            names: HashMap::new(),
        })
    }

    fn commit(&mut self) -> Result<i64> {
        if let Some(no) = self.commit {
            return Ok(no);
        }
        self.tx.execute("INSERT INTO commits (at) VALUES (0)", [])?;
        Ok(*self.commit.insert(self.tx.last_insert_rowid()))
    }

    /// The title a record has once this change is made; nothing if it is not
    /// published.
    fn named(&mut self, id: String) -> Result<Option<Option<Text>>> {
        if let Some(known) = self.names.get(&id) {
            return Ok(known.clone());
        }
        let staged = "SELECT json_extract(json, '$.titles') FROM staged.items
                      WHERE id = ?1 AND state = 1";
        let standing = "SELECT json_extract(b.json, '$.titles') FROM docs JOIN bodies b USING (doc)
                        WHERE id = ?1";
        let mut titles: Option<Option<String>> = None;
        for sql in self.staged.then_some(staged).into_iter().chain([standing]) {
            if titles.is_none() {
                let mut find = self.tx.prepare_cached(sql)?;
                titles = find.query_row([&id], |r| r.get(0)).optional()?;
            }
        }
        let name = match titles {
            None => None,
            Some(None) => Some(None),
            Some(Some(titles)) => {
                let titles: Vec<Title> = serde_json::from_str(&titles)?;
                let record = Record {
                    titles,
                    ..Record::default()
                };
                Some(record.title().cloned())
            }
        };
        if self.names.len() >= NAMES {
            self.names.clear();
        }
        self.names.insert(id, name.clone());
        Ok(name)
    }

    /// The record as the public sees it, its links named, and whether some
    /// lead to what is not published and were left out.
    fn shown(&mut self, full: &PublicRecord) -> Result<(PublicRecord, bool)> {
        let mut names = HashMap::new();
        for id in full.links().filter_map(|l| l.record_id.as_deref()) {
            if !names.contains_key(id) {
                names.insert(id, self.named(public_id(self.source, id))?);
            }
        }
        let mut withheld = Withheld::new();
        let named = |id: &str| names.get(id).cloned().flatten();
        let record = full.clone().linked(named, &mut withheld);
        Ok((record, !withheld.is_empty()))
    }

    /// `full` is the record as [`given`]: with links the public may not see.
    pub(crate) fn put(&mut self, id: &str, full: &PublicRecord) -> Result<()> {
        let changed = self.commit()?;
        let (record, held) = self.shown(full)?;
        let above = index::above(self.source, full);
        let of = index(self.source, &record);
        let before: Option<(i64, bool)> = self
            .tx
            .prepare_cached("SELECT doc, served FROM docs WHERE id = ?1")?
            .query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        let title = match before {
            Some((doc, _)) => Some(self.remove(doc, Leaves::Nothing)?),
            None => None,
        };
        if title.is_none_or(|before| before.as_ref() != record.title()) {
            self.moved.insert(id.to_owned());
        }
        let seen = before.is_some_and(|b| b.1) || self.reopening && self.was_away(id)?;
        // A record keeps its number: the parts of an archive keep their order.
        self.tx
            .prepare_cached(
                "INSERT INTO docs (doc, id, source, changed, served, title_key, first_year,
                 last_year, above) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?
            .execute(params![
                before.map(|b| b.0),
                id,
                self.source,
                changed,
                self.serving || seen,
                of.title_key,
                of.years.map(|y| y.0),
                of.years.map(|y| y.1),
                (!above.is_empty()).then(|| above.join("\n")),
            ])?;
        let doc = self.tx.last_insert_rowid();
        self.tx
            .prepare_cached("INSERT INTO bodies (doc, json) VALUES (?1, ?2)")?
            .execute(params![doc, serde_json::to_string(&record)?])?;
        if held {
            self.tx
                .prepare_cached("INSERT INTO held (doc, json) VALUES (?1, ?2)")?
                .execute(params![doc, serde_json::to_string(full)?])?;
        }
        for target in self.targets(full) {
            self.tx
                .prepare_cached("INSERT INTO links (target, doc) VALUES (?1, ?2)")?
                .execute(params![target, doc])?;
        }
        for picture in media::cited(&record) {
            self.tx
                .prepare_cached("INSERT INTO media (id, doc) VALUES (?1, ?2)")?
                .execute(params![picture, doc])?;
        }
        self.tx
            .prepare_cached(
                "INSERT INTO words (rowid, title, body, title_one, body_one)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?
            .execute(params![doc, of.title, of.text, of.title_one, of.text_one])?;
        self.tx
            .prepare_cached("DELETE FROM tombstones WHERE id = ?1")?
            .execute([id])?;
        let numbers = self.count(of.terms, 1)?;
        self.pairs.extend(numbers.iter().map(|(_, n)| (*n, doc)));
        let facets = pack(numbers.into_iter().filter(|(k, _)| *k < ENTITIES).collect());
        self.tx
            .prepare_cached("INSERT INTO doc_facets (doc, terms) VALUES (?1, ?2)")?
            .execute(params![doc, facets])?;
        if self.pairs.len() >= PAIRS {
            self.flush()?;
        }
        Ok(())
    }

    fn targets(&self, full: &PublicRecord) -> BTreeSet<i64> {
        let ids = full.links().filter_map(|l| l.record_id.as_deref());
        ids.map(|id| target(&public_id(self.source, id))).collect()
    }

    fn was_away(&self, id: &str) -> Result<bool> {
        let mut find = self
            .tx
            .prepare_cached("SELECT 1 FROM away WHERE source = ?1 AND id = ?2")?;
        Ok(find.exists([self.source, id])?)
    }

    /// Tells as deleted the records put away that are not published again.
    fn tell_away(&mut self) -> Result<()> {
        let no = self.commit()?;
        self.tx.execute(
            "INSERT OR REPLACE INTO tombstones (id, source, collections, changed)
             SELECT id, source, collections, ?2 FROM away
             WHERE source = ?1 AND id NOT IN (SELECT id FROM docs)",
            params![self.source, no],
        )?;
        self.tx
            .execute("DELETE FROM away WHERE source = ?1", [self.source])?;
        Ok(())
    }

    /// Tells as deleted this record alone, if it was put away.
    pub(crate) fn tell_one_away(&mut self, id: &str) -> Result<()> {
        let key = [self.source, id];
        let away = "SELECT 1 FROM away WHERE source = ?1 AND id = ?2";
        if !self.tx.prepare_cached(away)?.exists(key)? {
            return Ok(());
        }
        let no = self.commit()?;
        self.tx.execute(
            "INSERT OR REPLACE INTO tombstones (id, source, collections, changed)
             SELECT id, source, collections, ?3 FROM away WHERE source = ?1 AND id = ?2",
            params![self.source, id, no],
        )?;
        self.tx
            .execute("DELETE FROM away WHERE source = ?1 AND id = ?2", key)?;
        Ok(())
    }

    /// Takes a record out of every table, and gives the title it had.
    pub(crate) fn remove(&mut self, doc: i64, leaves: Leaves) -> Result<Option<Text>> {
        let changed = self.commit()?;
        type Row = (String, bool, String, Option<String>, Option<String>);
        let (id, served, json, full, parent): Row = self
            .tx
            .prepare_cached(
                "SELECT d.id, d.served, b.json, h.json, d.parent FROM docs d
                 JOIN bodies b USING (doc) LEFT JOIN held h USING (doc) WHERE d.doc = ?1",
            )?
            .query_row([doc], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?;
        self.lighter.extend(parent);
        let record = PublicRecord::from_store(&json)?;
        let targets = match full {
            Some(full) => self.targets(&PublicRecord::from_store(&full)?),
            None => self.targets(&record),
        };
        for target in targets {
            self.tx
                .prepare_cached("DELETE FROM links WHERE target = ?1 AND doc = ?2")?
                .execute(params![target, doc])?;
        }
        if leaves != Leaves::Nothing {
            self.moved.insert(id.clone());
        }
        let of = index(self.source, &record);
        if leaves != Leaves::Nothing && served {
            let collection = facet_code(Facet::Collection);
            let collections: Vec<&str> = of
                .terms
                .iter()
                .filter(|t| t.kind == collection)
                .map(|t| t.key.as_str())
                .collect();
            let collections = serde_json::to_string(&collections)?;
            if leaves == Leaves::Away {
                self.tx
                    .prepare_cached(
                        "INSERT OR REPLACE INTO away (source, id, collections) VALUES (?1, ?2, ?3)",
                    )?
                    .execute([self.source, &id, &collections])?;
            } else {
                self.tx
                    .prepare_cached(
                        "INSERT OR REPLACE INTO tombstones (id, source, collections, changed)
                         VALUES (?1, ?2, ?3, ?4)",
                    )?
                    .execute(params![id, self.source, collections, changed])?;
            }
        }
        for (_, term) in self.count(of.terms, -1)? {
            self.tx
                .prepare_cached("DELETE FROM doc_terms WHERE term = ?1 AND doc = ?2")?
                .execute(params![term, doc])?;
        }
        for picture in media::cited(&record) {
            self.tx
                .prepare_cached("DELETE FROM media WHERE id = ?1 AND doc = ?2")?
                .execute(params![picture, doc])?;
            self.uncited.insert(picture.to_owned());
        }
        for table in ["docs", "bodies", "held", "doc_facets"] {
            self.tx
                .prepare_cached(&format!("DELETE FROM {table} WHERE doc = ?1"))?
                .execute([doc])?;
        }
        self.tx
            .prepare_cached(
                "INSERT INTO words (words, rowid, title, body, title_one, body_one)
                 VALUES ('delete', ?1, ?2, ?3, ?4, ?5)",
            )?
            .execute(params![doc, of.title, of.text, of.title_one, of.text_one])?;
        Ok(record.title().cloned())
    }

    /// Adds `by` to each term of a record, and gives their numbers.
    fn count(&mut self, terms: BTreeSet<index::Term>, by: i64) -> Result<Vec<(u8, u32)>> {
        let mut numbers: Vec<(u8, u32)> = Vec::with_capacity(terms.len());
        for t in terms {
            let key = (t.kind, t.key);
            if !self.terms.contains_key(&key) {
                let number = self.number(key.0, &key.1, &t.label)?;
                let term = Term {
                    number,
                    ..Term::default()
                };
                self.terms.insert(key.clone(), term);
            }
            let Some(term) = self.terms.get_mut(&key) else {
                continue;
            };
            // Two spellings of one term in a record count for one record.
            if !numbers.contains(&(t.kind, term.number)) {
                numbers.push((t.kind, term.number));
                term.count += by;
            }
            *term.spellings.entry((LABEL, t.label)).or_default() += by;
            for (of, iris) in [(GIVEN, t.iris), (VALIDATED, t.validated)] {
                for iri in iris {
                    *term.spellings.entry((of, iri)).or_default() += by;
                }
            }
        }
        Ok(numbers)
    }

    fn number(&self, kind: u8, key: &str, label: &str) -> Result<u32> {
        let found = self
            .tx
            .prepare_cached("SELECT term FROM terms WHERE kind = ?1 AND key = ?2")?
            .query_row(params![kind, key], |r| r.get(0))
            .optional()?;
        if let Some(number) = found {
            return Ok(number);
        }
        self.tx
            .prepare_cached("INSERT INTO terms (kind, key, label, count) VALUES (?1, ?2, ?3, 0)")?
            .execute(params![kind, key, label])?;
        let number = self.tx.last_insert_rowid();
        if kind < ENTITIES {
            self.tx
                .prepare_cached("INSERT INTO term_words (rowid, label) VALUES (?1, ?2)")?
                .execute(params![number, fold(label)])?;
        }
        u32::try_from(number).map_err(|_| Error::BadRequest("too many distinct values".to_owned()))
    }

    /// Writes the pairs and counts held in memory.
    fn flush(&mut self) -> Result<()> {
        let tx = self.tx;
        self.pairs.sort_unstable();
        for (term, doc) in self.pairs.drain(..) {
            tx.prepare_cached("INSERT INTO doc_terms (term, doc) VALUES (?1, ?2)")?
                .execute(params![term, doc])?;
        }
        for ((kind, _), term) in self.terms.drain() {
            for ((of, text), by) in term.spellings {
                if by != 0 {
                    tx.prepare_cached(
                        "INSERT INTO spellings (term, iri, text, count) VALUES (?1, ?2, ?3, ?4)
                         ON CONFLICT DO UPDATE SET count = count + excluded.count",
                    )?
                    .execute(params![term.number, of, text, by])?;
                }
            }
            tx.prepare_cached("DELETE FROM spellings WHERE term = ?1 AND count <= 0")?
                .execute([term.number])?;
            tx.prepare_cached(
                "UPDATE terms SET count = count + ?2, label = coalesce(
                     (SELECT text FROM spellings WHERE term = ?1 AND iri = 0
                      ORDER BY count DESC, text LIMIT 1), label)
                 WHERE term = ?1",
            )?
            .execute(params![term.number, term.count])?;
            let unused: Option<String> = tx
                .prepare_cached("DELETE FROM terms WHERE term = ?1 AND count <= 0 RETURNING label")?
                .query_row([term.number], |r| r.get(0))
                .optional()?;
            // Every spelling of a term folds to the same words.
            if let Some(label) = unused.filter(|_| kind < ENTITIES) {
                tx.prepare_cached(
                    "INSERT INTO term_words (term_words, rowid, label) VALUES ('delete', ?1, ?2)",
                )?
                .execute(params![term.number, fold(&label)])?;
            }
        }
        Ok(())
    }

    /// Writes again the records whose links open, close or change their name
    /// with this change.
    fn relink(&mut self, no: i64) -> Result<()> {
        let tx = self.tx;
        // Those of this change were written with what it publishes in mind.
        let mut naming = tx.prepare(
            "SELECT l.doc FROM links l JOIN docs d USING (doc)
             WHERE l.target = ?1 AND d.changed <> ?2 AND d.source = ?3",
        )?;
        let mut docs: BTreeSet<i64> = BTreeSet::new();
        for id in std::mem::take(&mut self.moved) {
            let found = naming.query_map(params![target(&id), no, self.source], |r| r.get(0))?;
            for doc in found {
                docs.insert(doc?);
            }
        }
        if docs.len() as u64 > BULK && !self.bulk {
            configure_words(tx, "'secure-delete', 0")?;
            self.bulk = true;
        }
        let mut one = tx.prepare(
            "SELECT d.id, b.json, h.json FROM docs d
             JOIN bodies b USING (doc) LEFT JOIN held h USING (doc) WHERE d.doc = ?1",
        )?;
        for doc in docs {
            let (id, before, held): (String, String, Option<String>) =
                one.query_row([doc], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            let full = given(&before, held.as_deref())?;
            if serde_json::to_string(&self.shown(&full)?.0)? != before {
                self.put(&id, &full)?;
            }
        }
        Ok(())
    }

    /// Puts every record under the nearest level that is published, and marks
    /// as changed the top of each tree where anything changed: its finding aid
    /// did.
    fn family(&mut self, no: i64) -> Result<()> {
        let tx = self.tx;
        let mut touched = std::mem::take(&mut self.lighter);
        let mut known = tx.prepare("SELECT 1 FROM docs WHERE id = ?1")?;
        let mut moved: Vec<(i64, Option<String>)> = Vec::new();
        let mut all = tx.prepare(
            "SELECT doc, above, parent, changed, id FROM docs WHERE source = ?1 AND above IS NOT NULL",
        )?;
        let mut rows = all.query([self.source])?;
        while let Some(row) = rows.next()? {
            let above: String = row.get(1)?;
            let before: Option<String> = row.get(2)?;
            let mut parent = None;
            for id in above.split('\n') {
                if known.exists([id])? {
                    parent = Some(id.to_owned());
                    break;
                }
            }
            let differs = parent != before;
            if differs || row.get::<_, i64>(3)? == no {
                // Under nothing now, it is the top of its own tree.
                touched.insert(match &parent {
                    Some(parent) => parent.clone(),
                    None => row.get(4)?,
                });
            }
            if differs {
                touched.extend(before);
                moved.push((row.get(0)?, parent));
            }
        }
        let mut set = tx.prepare("UPDATE docs SET parent = ?2 WHERE doc = ?1")?;
        for (doc, parent) in moved {
            set.execute(params![doc, parent])?;
        }
        let mut one = tx.prepare("SELECT parent FROM docs WHERE id = ?1")?;
        let mut mark = tx.prepare("UPDATE docs SET changed = ?2 WHERE id = ?1")?;
        let mut seen = HashSet::new();
        for start in touched {
            let mut at = Some(start);
            while let Some(id) = at.take_if(|id| !seen.contains(id)) {
                match one.query_row([&id], |r| r.get(0)).optional()? {
                    Some(None) => drop(mark.execute(params![id, no])?),
                    Some(parent) => at = parent,
                    None => {}
                }
                seen.insert(id);
            }
        }
        Ok(())
    }

    /// Dates the change, and gives the pictures that may no longer be cited.
    /// The date is the second that follows: whoever listed the changes before
    /// this one, up to their own present, has not passed it.
    pub(crate) fn finish(mut self, now: i64) -> Result<HashSet<String>> {
        if let Some(no) = self.commit {
            self.relink(no)?;
        }
        self.flush()?;
        if self.bulk {
            for table in ["words", "term_words"] {
                let sql = format!("INSERT INTO {table} ({table}) VALUES ('optimize')");
                self.tx.execute(&sql, [])?;
            }
            configure_words(self.tx, "'secure-delete', 1")?;
        }
        if let Some(no) = self.commit {
            self.family(no)?;
            self.tx.execute(
                "UPDATE commits SET at = max(?2, (SELECT max(at) FROM commits)) WHERE no = ?1",
                [no, now + 1],
            )?;
        }
        Ok(self.uncited)
    }
}
