//! The file: opening it, its schema, its connections, its backup.

use crate::{
    Clock, Error, Result, SourceState, facets::Values, rfc3339, search::Ranked, staging,
    system_clock,
};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    collections::{HashSet, VecDeque},
    fs::{File, TryLockError},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// Reads answered at once; the others wait their turn.
const READERS: usize = 8;
/// No question takes longer; a caller gets [`Error::TooSlow`].
const READ_TIME: Duration = Duration::from_secs(10);

/// Applied in order, each in one transaction; the position is the version.
const MIGRATIONS: &[&str] = &[
    include_str!("schema.sql"),
    include_str!("closed.sql"),
    include_str!("hidden.sql"),
    include_str!("hidden_met.sql"),
];

/// Silene's store. Cheap to clone: every clone is the same store.
#[derive(Clone)]
pub struct Store(pub(crate) Arc<Inner>);

pub(crate) struct Inner {
    pub path: PathBuf,
    pub clock: Clock,
    writer: Mutex<Connection>,
    readers: Mutex<Readers>,
    returned: Condvar,
    /// What answers the next question faster (facets.rs, search.rs).
    pub values: Mutex<Option<Arc<Values>>>,
    pub ranked: Mutex<VecDeque<Arc<Ranked>>>,
    /// The sources being read now.
    pub busy: Mutex<HashSet<String>>,
    /// Rises when a record leaves the public.
    pub withdrawals: AtomicU64,
    /// Held as long as the store is open: one Silene at a time.
    _lock: Lock,
}

struct Lock(File);

impl Drop for Lock {
    /// Closing is not enough: a program being started may hold a copy.
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

#[derive(Default)]
struct Readers {
    idle: Vec<Connection>,
    open: usize,
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `store.db` → `store.db.lock`.
pub(crate) fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::open_with_clock(path, system_clock())
    }

    /// Whether a store of this computer, in this program or another, still
    /// holds the file. It can be neither moved nor erased until then.
    pub fn is_open(path: impl AsRef<Path>) -> bool {
        let lock_file = File::open(beside(path.as_ref(), ".lock"));
        lock_file.is_ok_and(|file| matches!(file.try_lock(), Err(TryLockError::WouldBlock)))
    }

    /// Whether opening this file would change its form. An older Silene could
    /// then no longer read it.
    pub fn is_older(path: impl AsRef<Path>) -> Result<bool> {
        if !path.as_ref().exists() {
            return Ok(false);
        }
        // Not only to read: a crash may have left a journal to take up.
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        db.busy_timeout(Duration::from_secs(10))?;
        let found: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        Ok((1..MIGRATIONS.len() as i64).contains(&found))
    }

    pub fn open_with_clock(path: impl AsRef<Path>, clock: Clock) -> Result<Self> {
        let path = std::path::absolute(path)?;
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let lock_file = private_file(&beside(&path, ".lock"))?;
        lock_file.try_lock().map_err(|e| match e {
            TryLockError::WouldBlock => Error::InUse,
            TryLockError::Error(e) => Error::Io(e),
        })?;
        drop(private_file(&path)?);
        staging::clean(&path, clock())?;

        let mut db = Connection::open(&path)?;
        db.busy_timeout(Duration::from_secs(10))?;
        // What is withdrawn is overwritten, not only unlinked.
        db.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = FULL; PRAGMA secure_delete = ON;
             PRAGMA cache_size = -65536; PRAGMA temp_store = MEMORY;",
        )?;
        migrate(&mut db)?;
        let store = Self(Arc::new(Inner {
            path,
            clock,
            writer: Mutex::new(db),
            readers: Mutex::default(),
            values: Mutex::default(),
            ranked: Mutex::default(),
            returned: Condvar::new(),
            busy: Mutex::default(),
            withdrawals: AtomicU64::new(0),
            _lock: Lock(lock_file),
        }));
        store.clean_media()?;
        Ok(store)
    }

    pub fn now(&self) -> i64 {
        (self.0.clock)()
    }

    pub(crate) fn writer(&self) -> MutexGuard<'_, Connection> {
        lock(&self.0.writer)
    }

    /// Runs `work` in one write transaction.
    pub(crate) fn write<T>(&self, work: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let mut db = self.writer();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let out = work(&tx)?;
        tx.commit()?;
        Ok(out)
    }

    /// Empties the journal, which still holds what was replaced. A reader in
    /// the way only delays it to the next time.
    pub(crate) fn settle(db: &Connection) {
        let _ = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    }

    /// Runs `work` on one state of the store: what is committed meanwhile is
    /// not seen, so a page, its total and its facets always agree.
    pub(crate) fn read<T>(&self, work: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let mut reader = self.reader()?;
        let started = Instant::now();
        let db = reader.db()?;
        db.progress_handler(20_000, Some(move || started.elapsed() > READ_TIME))?;
        let out = db
            .transaction()
            .map_err(Error::from)
            .and_then(|tx| work(&tx));
        match out {
            Err(Error::Sqlite(e))
                if e.sqlite_error_code() == Some(rusqlite::ErrorCode::OperationInterrupted) =>
            {
                Err(Error::TooSlow)
            }
            other => other,
        }
    }

    fn reader(&self) -> Result<Reader<'_>> {
        let mut readers = lock(&self.0.readers);
        loop {
            if let Some(db) = readers.idle.pop() {
                return Ok(Reader {
                    inner: &self.0,
                    db: Some(db),
                });
            }
            if readers.open < READERS {
                readers.open += 1;
                break;
            }
            readers = self
                .0
                .returned
                .wait(readers)
                .unwrap_or_else(PoisonError::into_inner);
        }
        drop(readers);
        // From here the place is taken: `Reader` gives it back if opening fails.
        let mut reader = Reader {
            inner: &self.0,
            db: None,
        };
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let db = Connection::open_with_flags(&self.0.path, flags)?;
        db.busy_timeout(Duration::from_secs(5))?;
        db.execute_batch(
            "PRAGMA cache_size = -16384; PRAGMA temp_store = MEMORY; PRAGMA query_only = ON;
             PRAGMA mmap_size = 1073741824;",
        )?;
        reader.db = Some(db);
        Ok(reader)
    }

    /// A copy taken while Silene runs. It appears at `path` only once whole.
    pub fn backup_to(&self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        let part = beside(path, ".part");
        let _ = std::fs::remove_file(&part);
        drop(private_file(&part)?);
        let copied = (|| {
            let from = Connection::open_with_flags(
                &self.0.path,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;
            // One read transaction: a commit during the copy does not restart it.
            from.execute_batch("BEGIN; SELECT count(*) FROM sources;")?;
            let mut to = Connection::open(&part)?;
            rusqlite::backup::Backup::new(&from, &mut to)?.run_to_completion(
                4096,
                Duration::ZERO,
                None,
            )?;
            // A copy is one file, whatever is done with it.
            to.execute_batch("PRAGMA journal_mode = DELETE;")?;
            Ok::<_, Error>(())
        })();
        if let Err(e) = copied {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
        std::fs::rename(&part, path)?;
        Ok(())
    }

    /// What is wrong with the file, in SQLite's words; empty when it is sound.
    pub fn integrity_check(&self) -> Result<Vec<String>> {
        let db = self.writer();
        let mut check = db.prepare("PRAGMA integrity_check(20)")?;
        let mut found: Vec<String> = check
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        found.retain(|line| line != "ok");
        for table in ["words", "term_words"] {
            let sql = format!("INSERT INTO {table}({table}) VALUES ('integrity-check')");
            if let Err(e) = db.execute(&sql, []) {
                found.push(format!("{table}: {e}"));
            }
        }
        Ok(found)
    }

    /// A value another module keeps here: `space` is the module's own.
    pub fn state_get<T: DeserializeOwned>(&self, space: &str, key: &str) -> Result<Option<T>> {
        let text: Option<String> = self.read(|tx| {
            Ok(tx
                .prepare_cached("SELECT value FROM state WHERE space = ?1 AND key = ?2")?
                .query_row([space, key], |r| r.get(0))
                .optional()?)
        })?;
        Ok(text.map(|t| serde_json::from_str(&t)).transpose()?)
    }

    pub fn state_set<T: Serialize>(&self, space: &str, key: &str, value: &T) -> Result<()> {
        let text = serde_json::to_string(value)?;
        self.write(|tx| {
            tx.execute(
                "INSERT INTO state (space, key, value) VALUES (?1, ?2, ?3)
                 ON CONFLICT (space, key) DO UPDATE SET value = excluded.value",
                [space, key, &text],
            )?;
            Ok(())
        })
    }

    pub fn state_delete(&self, space: &str, key: &str) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "DELETE FROM state WHERE space = ?1 AND key = ?2",
                [space, key],
            )?;
            Ok(())
        })
    }

    /// Everything of one space, by key.
    pub fn state_list<T: DeserializeOwned>(&self, space: &str) -> Result<Vec<(String, T)>> {
        let rows: Vec<(String, String)> = self.read(|tx| {
            Ok(tx
                .prepare_cached("SELECT key, value FROM state WHERE space = ?1 ORDER BY key")?
                .query_map([space], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<_, _>>()?)
        })?;
        rows.into_iter()
            .map(|(k, v)| Ok((k, serde_json::from_str(&v)?)))
            .collect()
    }

    /// `None` when the source was never read, or was forgotten.
    pub fn source_state(&self, key: &str) -> Result<Option<SourceState>> {
        self.read(|tx| source_state(tx, key))
    }

    /// Every source ever read and not forgotten, closed ones included.
    pub fn source_states(&self) -> Result<Vec<(String, SourceState)>> {
        self.read(|tx| {
            let keys: Vec<String> = tx
                .prepare_cached("SELECT key FROM sources ORDER BY key")?
                .query_map([], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            let state = |key: String| Ok(source_state(tx, &key)?.map(|state| (key, state)));
            keys.into_iter()
                .filter_map(|key| state(key).transpose())
                .collect()
        })
    }

    /// Whether the public can reach what is stored. While it cannot, nothing
    /// is "served", and what is removed leaves no trace.
    pub fn set_serving(&self, serving: bool) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "INSERT INTO meta (key, value) VALUES ('serving', ?1)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                [i64::from(serving)],
            )?;
            if serving {
                tx.execute("UPDATE docs SET served = 1 WHERE served = 0", [])?;
            }
            Ok(())
        })
    }

    /// Rises each time a record is withdrawn: what was read before then may
    /// still hold it.
    pub fn withdrawals(&self) -> u64 {
        self.0.withdrawals.load(Ordering::SeqCst)
    }

    pub(crate) fn withdrawn(&self) {
        self.0.withdrawals.fetch_add(1, Ordering::SeqCst);
    }

    /// How many records of a source name others that are not published: those
    /// links stay here.
    pub fn with_held_links(&self, source: &str) -> Result<u64> {
        self.read(|tx| {
            Ok(tx.query_row(
                "SELECT count(*) FROM held JOIN docs USING (doc) WHERE source = ?1",
                [source],
                |r| r.get(0),
            )?)
        })
    }

    pub fn serving(&self) -> Result<bool> {
        self.read(|tx| meta(tx, "serving").map(|v| v == Some(1)))
    }
}

pub(crate) fn meta(tx: &Transaction, key: &str) -> Result<Option<i64>> {
    Ok(tx
        .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
        .optional()?)
}

pub(crate) fn source_state(tx: &Transaction, key: &str) -> Result<Option<SourceState>> {
    Ok(tx
        .query_row(
            "SELECT records, last_success, cursor, policy_revision, closed
             FROM sources WHERE key = ?1",
            [key],
            |r| {
                Ok(SourceState {
                    records: r.get(0)?,
                    last_success: r.get::<_, Option<i64>>(1)?.map(rfc3339),
                    cursor: r.get(2)?,
                    policy_revision: r.get(3)?,
                    closed: r.get(4)?,
                })
            },
        )
        .optional()?)
}

/// A connection that goes back to the pool, or frees its place.
struct Reader<'a> {
    inner: &'a Inner,
    db: Option<Connection>,
}

impl Reader<'_> {
    fn db(&mut self) -> Result<&mut Connection> {
        self.db.as_mut().ok_or(Error::InUse)
    }
}

impl Drop for Reader<'_> {
    fn drop(&mut self) {
        let mut readers = lock(&self.inner.readers);
        match self.db.take() {
            Some(db) if db.is_autocommit() => readers.idle.push(db),
            _ => readers.open -= 1,
        }
        self.inner.returned.notify_one();
    }
}

/// Opens or creates a file only its owner can read, where the system knows
/// owners. SQLite gives its companion files the same rights.
pub(crate) fn private_file(path: &Path) -> Result<File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    Ok(options.open(path)?)
}

fn migrate(db: &mut Connection) -> Result<()> {
    let found: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let known = MIGRATIONS.len() as i64;
    if found > known {
        return Err(Error::TooNew { found, known });
    }
    for (version, script) in (1i64..).zip(MIGRATIONS).skip(found.max(0) as usize) {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(script)?;
        tx.pragma_update(None, "user_version", version)?;
        tx.commit()?;
    }
    Ok(())
}
