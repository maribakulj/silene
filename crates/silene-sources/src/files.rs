//! Files: one the operator chose, one at an address, or a folder where their
//! software drops its exports.
//!
//! Only what is truly inside the folder is read: a symbolic link is refused,
//! wherever it leads.

use crate::config::{Connection, Kind};
use crate::connector::{Connector, Cursor, Item, Plan, Sink, Start};
use crate::failure::{Code, Failure};
use crate::http::Client;
use crate::profiles::Access;
use serde::{Deserialize, Serialize};
use silene_formats::{ReadSummary, dc, ead, lido, marc};
use silene_model::{Point, SourceRecord};
use std::io::{BufRead, BufReader, Read};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_FILES: usize = 200_000;
const MAX_DEPTH: usize = 12;
const MAX_DOWNLOAD: u64 = 20 * 1024 * 1024 * 1024;
/// A file touched more recently is looked at twice before it is read.
const FRESH: Duration = Duration::from_secs(60);
const SECOND_LOOK: Duration = Duration::from_secs(2);

pub struct Files {
    connection: Connection,
    /// Only for a file at an address.
    client: Option<Client>,
    cancel: crate::http::Cancel,
    today: Option<Point>,
}

/// A file as it was found; the list of them says whether anything changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Seen {
    name: String,
    size: u64,
    /// In milliseconds.
    written: u64,
}

/// What a file holds, seen from its beginning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Content {
    Lido,
    Marc,
    Ead,
    DublinCore,
}

impl Content {
    fn name(self) -> &'static str {
        match self {
            Self::Lido => "LIDO",
            Self::Marc => "MARC",
            Self::Ead => "EAD",
            Self::DublinCore => "Dublin Core",
        }
    }
}

fn content(start: &[u8]) -> Option<Content> {
    let digits = |r: std::ops::Range<usize>| {
        start
            .get(r)
            .is_some_and(|s| s.iter().all(u8::is_ascii_digit))
    };
    // The leader of an ISO 2709 record: its length, then where data starts.
    if digits(0..5) && digits(12..17) {
        return Some(Content::Marc);
    }
    // UTF-16 becomes readable enough for names in ASCII.
    let text: String = start
        .iter()
        .filter(|b| **b != 0)
        .map(|b| char::from(*b))
        .collect();
    if !text
        .trim_start_matches(['ï', '»', '¿', 'ÿ', 'þ', ' ', '\r', '\n', '\t'])
        .starts_with('<')
    {
        return None;
    }
    let has = |marks: &[&str]| marks.iter().any(|m| text.contains(m));
    Some(if has(&["lido-schema.org", "<lido"]) {
        Content::Lido
    } else if has(&["MARC21/slim", "marcxchange", "MarcXchange", "<leader>"]) {
        Content::Marc
    } else if has(&[
        "1-931666-22-9",
        "archivists.org/ns/ead",
        "<ead",
        "<!DOCTYPE ead",
    ]) {
        Content::Ead
    } else if has(&["purl.org/dc/", "loc.gov/mods", "<dc>", "<dc:"]) {
        Content::DublinCore
    } else {
        return None;
    })
}

impl Files {
    pub fn new(connection: &Connection, access: &Access<'_>) -> Result<Self, Failure> {
        let remote = connection.kind == Kind::File && connection.address.contains("://");
        Ok(Self {
            client: remote.then(|| access.client(connection)).transpose()?,
            connection: connection.clone(),
            cancel: access.cancel.clone(),
            today: access.today,
        })
    }

    /// The files, the most recent last: for a record that several hold, the
    /// last one read wins.
    fn look(&self) -> Result<Vec<(PathBuf, Seen)>, Failure> {
        let chosen = self.connection.path();
        let missing = |_| Failure::new(Code::FileMissing, self.connection.address.clone());
        let root = chosen.canonicalize().map_err(missing)?;
        let mut found = Vec::new();
        if self.connection.kind == Kind::File {
            found.push((root.clone(), seen(&root, &root)?));
        } else {
            walk(&root, &root, 0, &mut found)?;
        }
        found.sort_by(|(_, a), (_, b)| (a.written, &a.name).cmp(&(b.written, &b.name)));
        if self.connection.options.newest_only {
            found.drain(..found.len().saturating_sub(1));
        }
        Ok(found)
    }

    /// The form of the most recent file.
    pub fn form(&self) -> Result<&'static str, Failure> {
        let files = self.look()?;
        let (path, seen) = files
            .last()
            .ok_or_else(|| Failure::new(Code::FileMissing, self.connection.address.clone()))?;
        let mut start = Vec::new();
        std::fs::File::open(path)
            .and_then(|f| f.take(64 * 1024).read_to_end(&mut start))
            .map_err(crate::http::failure_of_io)?;
        content(&start)
            .map(Content::name)
            .ok_or_else(|| Failure::new(Code::UnknownFormat, seen.name.clone()))
    }

    /// The files once nobody is writing them.
    fn settled(&self) -> Result<Vec<(PathBuf, Seen)>, Failure> {
        let first = self.look()?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let fresh = |s: &Seen| now.saturating_sub(Duration::from_millis(s.written)) < FRESH;
        if !first.iter().any(|(_, s)| fresh(s)) {
            return Ok(first);
        }
        self.cancel.sleep(SECOND_LOOK)?;
        let second = self.look()?;
        if first != second {
            return Err(Code::FileChanging.into());
        }
        Ok(second)
    }

    fn read_one(&self, from: impl Read, name: &str, sink: Sink<'_>) -> Result<(), Failure> {
        let mut from = BufReader::with_capacity(64 * 1024, from);
        let kind = content(from.fill_buf().map_err(crate::http::failure_of_io)?)
            .ok_or_else(|| Failure::new(Code::UnknownFormat, name))?;
        let mut stopped = None;
        let mut give =
            |record: SourceRecord| match self.cancel.check().and_then(|()| sink(record.into())) {
                Ok(()) => ControlFlow::Continue(()),
                Err(f) => {
                    stopped = Some(f);
                    ControlFlow::Break(())
                }
            };
        let read = match kind {
            Content::Lido => lido::read(from, &mut give),
            Content::Marc => marc::read(from, &marc::Options::default(), &mut give),
            Content::DublinCore => dc::read(from, &mut give),
            Content::Ead => {
                let options = ead::Options {
                    today: self.today,
                    fallback_id: Some(name.to_owned()),
                };
                ead::read(from, &options, &mut give)
            }
        };
        if let Some(failure) = stopped {
            return Err(failure);
        }
        let ReadSummary { failed, .. } = read?;
        for (position, reason) in failed {
            let reason = format!("{name}, record {position}: {reason}");
            sink(Item::Failed { id: None, reason })?;
        }
        Ok(())
    }
}

fn seen(root: &Path, path: &Path) -> Result<Seen, Failure> {
    let about = std::fs::metadata(path).map_err(crate::http::failure_of_io)?;
    let written = about.modified().ok();
    let written = written.and_then(|t| t.duration_since(UNIX_EPOCH).ok());
    let within = path.strip_prefix(root).unwrap_or(path);
    let name = if within.as_os_str().is_empty() {
        path.file_name().map(PathBuf::from).unwrap_or_default()
    } else {
        within.to_owned()
    };
    Ok(Seen {
        name: name.to_string_lossy().into_owned(),
        size: about.len(),
        written: written.map_or(0, |t| u64::try_from(t.as_millis()).unwrap_or(u64::MAX)),
    })
}

fn walk(
    root: &Path,
    folder: &Path,
    depth: usize,
    found: &mut Vec<(PathBuf, Seen)>,
) -> Result<(), Failure> {
    if depth > MAX_DEPTH {
        return Err(Failure::new(Code::LimitReached, "folders too deep"));
    }
    let list = std::fs::read_dir(folder).map_err(crate::http::failure_of_io)?;
    for entry in list {
        let entry = entry.map_err(crate::http::failure_of_io)?;
        // Hidden files, and those a program is still writing.
        let name = entry.file_name().to_string_lossy().into_owned();
        let partial = [".part", ".tmp", ".crdownload", "~"]
            .iter()
            .any(|e| name.ends_with(e));
        if name.starts_with('.') || partial {
            continue;
        }
        let kind = entry.file_type().map_err(crate::http::failure_of_io)?;
        let path = entry.path();
        if kind.is_symlink() {
            return Err(Failure::new(Code::OutsideFolder, name));
        } else if kind.is_dir() {
            walk(root, &path, depth + 1, found)?;
        } else if kind.is_file() {
            if found.len() >= MAX_FILES {
                return Err(Failure::new(Code::LimitReached, "too many files"));
            }
            found.push((path.clone(), seen(root, &path)?));
        }
    }
    Ok(())
}

fn fingerprint(files: &[(PathBuf, Seen)]) -> String {
    let seen: Vec<&Seen> = files.iter().map(|(_, s)| s).collect();
    // One line of a folder of 100 000 files must not weigh on each reading.
    use sha2::Digest;
    let text = serde_json::to_vec(&seen).unwrap_or_default();
    let hash = sha2::Sha256::digest(text);
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

impl Connector for Files {
    fn plan(&self, since: Option<&str>) -> Result<Plan, Failure> {
        if self.client.is_some() {
            return Ok(Plan::Full);
        }
        // A file may have lost records: it is read whole, or not at all.
        let same = since.is_some_and(|since| {
            let now = self.look().map(|files| fingerprint(&files));
            now.is_ok_and(|now| now == since)
        });
        Ok(if same { Plan::Nothing } else { Plan::Full })
    }

    fn read(&self, _: &Start, sink: Sink<'_>) -> Result<Cursor, Failure> {
        if let Some(client) = &self.client {
            let url = self.connection.url()?;
            let name = url
                .path_segments()
                .and_then(|mut s| s.next_back())
                .unwrap_or("");
            self.read_one(client.download(&url, MAX_DOWNLOAD)?, name, sink)?;
            return Ok(None);
        }
        let files = self.settled()?;
        if files.is_empty() {
            // An empty folder is an export that did not happen, not a
            // catalogue without a record.
            return Err(Failure::new(
                Code::FileMissing,
                self.connection.address.clone(),
            ));
        }
        for (path, seen) in &files {
            let file = std::fs::File::open(path).map_err(crate::http::failure_of_io)?;
            self.read_one(file, &seen.name, sink)?;
        }
        Ok(Some(fingerprint(&files)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_say_what_they_hold() {
        for (start, expected) in [
            ("00714cam a2200205 a 4500", Some(Content::Marc)),
            (
                "<?xml version=\"1.0\"?><lido:lidoWrap xmlns:lido=\"http://www.lido-schema.org\">",
                Some(Content::Lido),
            ),
            (
                "\u{feff}<collection xmlns=\"http://www.loc.gov/MARC21/slim\">",
                Some(Content::Marc),
            ),
            ("<!DOCTYPE ead SYSTEM \"ead.dtd\"><ead>", Some(Content::Ead)),
            (
                "<rdf:RDF xmlns:dc=\"http://purl.org/dc/elements/1.1/\">",
                Some(Content::DublinCore),
            ),
            ("<html><body>", None),
            ("%PDF-1.7", None),
            ("", None),
        ] {
            assert_eq!(content(start.as_bytes()), expected, "{start}");
        }
        let wide: Vec<u8> = "<ead>".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(
            content(&[&[0xFF, 0xFE], &*wide].concat()),
            Some(Content::Ead)
        );
    }
}
