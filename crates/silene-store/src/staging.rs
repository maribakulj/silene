//! The file a reading is prepared in: `store.db.reading-koha.staged`.

use crate::{Result, db::beside};
use rusqlite::{Connection, OpenFlags};
use std::{
    collections::HashSet,
    io::ErrorKind,
    path::{Path, PathBuf},
};

/// The shape of the file; one of another shape is not resumed.
pub(crate) const VERSION: i64 = 3;
/// A stopped reading is worth resuming this long.
const KEPT_FOR: i64 = 7 * 86_400;

const START: &str = ".reading-";
/// Keeps the file of a source "a-wal" apart from SQLite's own companions.
const END: &str = ".staged";

pub(crate) fn path(store: &Path, source: &str) -> PathBuf {
    beside(store, &format!("{START}{source}{END}"))
}

pub(crate) fn open(path: &Path) -> Result<Connection> {
    let db = Connection::open(path)?;
    db.execute_batch(
        "PRAGMA journal_mode = WAL; PRAGMA synchronous = FULL; PRAGMA cache_size = -16384;",
    )?;
    Ok(db)
}

/// The token of the last checkpoint, when the reading can still be resumed.
pub(crate) fn token(path: &Path, now: i64) -> Option<String> {
    if !path.exists() {
        return None;
    }
    let db = Connection::open(path).ok()?;
    let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0)).ok()?;
    if version != VERSION {
        return None;
    }
    db.query_row(
        "SELECT token FROM about WHERE token IS NOT NULL AND at > ?1",
        [now - KEPT_FOR],
        |r| r.get(0),
    )
    .ok()
}

/// The pictures the last checkpoint counts on; none without a reading.
pub(crate) fn media(path: &Path) -> HashSet<String> {
    let read = || {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE).ok()?;
        let mut ids = db.prepare("SELECT id FROM media").ok()?;
        let ids = ids.query_map([], |r| r.get(0)).ok()?;
        ids.collect::<Result<_, _>>().ok()
    };
    read().unwrap_or_default()
}

fn remove_file(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

pub(crate) fn remove(path: &Path) -> Result<()> {
    for suffix in ["", "-wal", "-shm"] {
        remove_file(&beside(path, suffix))?;
    }
    Ok(())
}

/// Removes what stopped readings left beside the store, but those that can be
/// resumed.
pub(crate) fn clean(store: &Path, now: i64) -> Result<()> {
    let (Some(folder), Some(name)) = (store.parent(), store.file_name()) else {
        return Ok(());
    };
    let start = format!("{}{START}", name.to_string_lossy());
    let mut left = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if name.starts_with(&start) {
            left.push(name);
        }
    }
    // Looked at before anything is removed: SQLite's own files complete them.
    let kept: Vec<&String> = left
        .iter()
        .filter(|n| n.ends_with(END) && token(&folder.join(n), now).is_some())
        .collect();
    for name in left.iter().filter(|n| !kept.contains(n)) {
        remove_file(&folder.join(name))?;
    }
    Ok(())
}
