//! What happened, for whoever helps: one file a day, kept as long as chosen.
//!
//! No address of a visitor, no search, no path (it holds the person's name),
//! no code: a log can be sent to someone without reading it first.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use anyhow::Result;
use time::format_description::well_known::Rfc3339;
use time::{Date, Duration, OffsetDateTime};
use tracing::Level;
use tracing_appender::rolling::{RollingFileAppender, Rotation};

use crate::VERSION;
use crate::config::LogLevel;
use crate::instance::create_private_dir;

/// What is read back of one file.
const SHOWN: u64 = 200 * 1024;

fn folder(data: &Path) -> PathBuf {
    data.join("logs")
}

pub fn start(data: &Path, level: LogLevel) -> Result<()> {
    create_private_dir(&folder(data))?;
    let file = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("silene")
        .filename_suffix("log")
        .build(folder(data))?;
    let level = match level {
        LogLevel::Error => Level::ERROR,
        LogLevel::Warn => Level::WARN,
        LogLevel::Info => Level::INFO,
        LogLevel::Debug => Level::DEBUG,
    };
    tracing_subscriber::fmt()
        .with_writer(file)
        .with_ansi(false)
        .with_max_level(level)
        .init();
    // The message of a panic may quote data; its place never does.
    let print = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        let place = panic.location().map(ToString::to_string);
        tracing::error!(place, "panic");
        print(panic);
    }));
    tracing::info!(version = VERSION, os = std::env::consts::OS, "started");
    Ok(())
}

/// Oldest first: their names end with the date.
fn files(data: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder(data))? {
        let path = entry?.path();
        if date(&path).is_some() {
            found.push(path);
        }
    }
    found.sort();
    Ok(found)
}

/// Of `silene.2026-12-22.log`.
fn date(path: &Path) -> Option<Date> {
    let name = path.file_name()?.to_str()?;
    let day = name.strip_prefix("silene.")?.strip_suffix(".log")?;
    let midnight = OffsetDateTime::parse(&format!("{day}T00:00:00Z"), &Rfc3339);
    midnight.ok().map(OffsetDateTime::date)
}

/// Erases what is older than `days`, today included.
pub fn forget(data: &Path, days: u32) -> Result<()> {
    let kept = Duration::days(i64::from(days) - 1);
    let first = OffsetDateTime::now_utc().date().checked_sub(kept);
    for path in files(data)? {
        if date(&path)
            .zip(first)
            .is_some_and(|(day, first)| day < first)
        {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

/// The end of the most recent file.
pub fn last_lines(data: &Path) -> Result<String> {
    files(data)?
        .last()
        .map_or(Ok(String::new()), |path| end(path))
}

fn end(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(SHOWN)))?;
    let mut bytes = Vec::new();
    file.take(SHOWN).read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    Ok(match text.split_once('\n') {
        Some((_, whole)) if size > SHOWN => whole.to_owned(),
        _ => text,
    })
}

/// Newest first: when, in seconds since 1970, and what.
pub fn last_errors(data: &Path, most: usize) -> Result<Vec<(i64, String)>> {
    let mut found = Vec::new();
    for path in files(data)?.iter().rev() {
        let text = end(path)?;
        found.extend(text.lines().rev().filter_map(error));
        if found.len() >= most {
            break;
        }
    }
    found.truncate(most);
    Ok(found)
}

/// `2026-12-22T14:01:00.102076Z ERROR silene::online: what happened`.
fn error(line: &str) -> Option<(i64, String)> {
    let (when, rest) = line.split_once(' ')?;
    let (_, what) = rest.trim_start().strip_prefix("ERROR ")?.split_once(": ")?;
    let when = OffsetDateTime::parse(when, &Rfc3339).ok()?;
    Some((when.unix_timestamp(), what.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_are_read_back_and_old_files_go() {
        let data = tempfile::tempdir().unwrap();
        create_private_dir(&folder(data.path())).unwrap();
        let today = OffsetDateTime::now_utc().date();
        let write = |ago: i64, text: &str| {
            let name = format!("silene.{}.log", today - Duration::days(ago));
            fs::write(folder(data.path()).join(name), text).unwrap();
        };
        write(
            20,
            "2026-12-02T08:00:00.5Z ERROR silene::app: no backup today: full\n",
        );
        write(
            6,
            "2026-12-16T08:00:00Z ERROR silene::online: first code=\"a\"\n\
             2026-12-16T08:00:01Z  WARN silene::online: ERROR in a text\n\
             2026-12-16T08:00:02Z ERROR silene::online: second\n",
        );
        write(0, "");
        fs::write(folder(data.path()).join("notes.txt"), "mine").unwrap();
        let texts = |most| -> Vec<String> {
            let found = last_errors(data.path(), most).unwrap();
            found.into_iter().map(|(_, text)| text).collect()
        };
        assert_eq!(texts(2), ["second", "first code=\"a\""]);
        assert_eq!(texts(9).len(), 3);
        assert_eq!(last_errors(data.path(), 1).unwrap()[0].0, 1_797_408_002);

        forget(data.path(), 7).unwrap();
        assert_eq!(texts(9).len(), 2);
        forget(data.path(), 1).unwrap();
        assert_eq!(files(data.path()).unwrap().len(), 1);
        forget(data.path(), u32::MAX).unwrap();
        assert!(folder(data.path()).join("notes.txt").exists());
    }
}
