//! Files: one the operator chose, one at an address, or a folder where their
//! software drops its exports.
//!
//! Only what is truly inside the folder is read: a symbolic link is refused,
//! wherever it leads.

use crate::config::{Connection, Kind};
use crate::connector::{self, Connector, Item, Plan, Sink, Start};
use crate::failure::{Code, Failure};
use crate::http::{Client, failure_of_io};
use crate::profiles::Access;
use crate::rows::Mapper;
use serde::{Deserialize, Serialize};
use silene_formats::mapping::Mapping;
use silene_formats::table::{self, Row};
use silene_formats::{FileKind, ReadSummary, dc, detect, ead, lido, marc};
use silene_model::{Point, SourceRecord};
use std::io::{BufRead, BufReader, Cursor, Read};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_FILES: usize = 200_000;
const MAX_DEPTH: usize = 12;
const MAX_DOWNLOAD: u64 = 20 * 1024 * 1024 * 1024;
/// A table is held in memory; the other forms are read as they come.
const MAX_TABLE: u64 = 512 * 1024 * 1024;
/// What tells the form of a file.
const START: usize = 64 * 1024;
/// A file touched more recently is looked at twice before it is read.
const FRESH: Duration = Duration::from_secs(60);
const SECOND_LOOK: Duration = Duration::from_secs(2);

pub struct Files {
    connection: Connection,
    /// Only for a file at an address.
    client: Option<Client>,
    cancel: crate::http::Cancel,
    today: Option<Point>,
    table: table::Options,
    mapper: Mapper,
}

/// A file as it was found; the list of them says whether anything changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Seen {
    name: String,
    size: u64,
    /// In milliseconds.
    written: u64,
}

/// For the operator's eyes.
fn form_name(kind: FileKind) -> &'static str {
    match kind {
        FileKind::Lido => "LIDO",
        FileKind::Marc | FileKind::MarcXml => "MARC",
        FileKind::Ead => "EAD",
        FileKind::DublinCore => "Dublin Core",
        FileKind::Csv => "CSV",
        FileKind::Xlsx | FileKind::Xls => "Excel",
        FileKind::Ods => "OpenDocument",
        FileKind::Json => "JSON",
        FileKind::Xml => "XML",
        FileKind::Image | FileKind::Sidecar => "Photo",
        FileKind::Zip => "ZIP",
    }
}

impl Files {
    pub fn new(
        connection: &Connection,
        mapping: Option<&Mapping>,
        access: &Access<'_>,
    ) -> Result<Self, Failure> {
        let remote = connection.kind == Kind::File && connection.address.contains("://");
        Ok(Self {
            client: remote.then(|| access.client(connection)).transpose()?,
            connection: connection.clone(),
            cancel: access.cancel.clone(),
            today: access.today,
            table: connection.options.table.clone().unwrap_or_default(),
            mapper: Mapper::new(mapping),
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

    /// The form of the files: that of the most recent one Silene reads.
    pub fn form(&self) -> Result<&'static str, Failure> {
        let files = self.look()?;
        for (path, seen) in files.iter().rev() {
            let mut start = Vec::new();
            std::fs::File::open(path)
                .and_then(|f| f.take(START as u64).read_to_end(&mut start))
                .map_err(failure_of_io)?;
            if let Some(kind) = detect(&start, &seen.name) {
                return Ok(form_name(kind));
            }
        }
        let last = files.last().map(|(_, seen)| seen.name.clone());
        Err(match last {
            Some(name) => Failure::new(Code::UnknownFormat, name),
            None => Failure::new(Code::FileMissing, self.connection.address.clone()),
        })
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

    /// Reads one file, and says whether Silene knows its form.
    fn read_one(&self, from: impl Read, name: &str, sink: Sink<'_>) -> Result<bool, Failure> {
        let mut from = BufReader::with_capacity(START, from);
        let start = from.fill_buf().map_err(failure_of_io)?;
        let Some(kind) = detect(start, name) else {
            return Ok(false);
        };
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
            FileKind::Lido => lido::read(from, &mut give),
            FileKind::Marc | FileKind::MarcXml => {
                marc::read(from, &marc::Options::default(), &mut give)
            }
            FileKind::DublinCore => dc::read(from, &mut give),
            FileKind::Ead => {
                let options = ead::Options {
                    today: self.today,
                    fallback_id: Some(name.to_owned()),
                };
                ead::read(from, &options, &mut give)
            }
            FileKind::Csv
            | FileKind::Xlsx
            | FileKind::Xls
            | FileKind::Ods
            | FileKind::Json
            | FileKind::Xml => {
                // The columns are found by looking at the whole table first.
                let mut bytes = Vec::new();
                from.take(MAX_TABLE + 1)
                    .read_to_end(&mut bytes)
                    .map_err(failure_of_io)?;
                if bytes.len() as u64 > MAX_TABLE {
                    return Err(Failure::new(Code::TooLarge, name));
                }
                let mut table = Cursor::new(bytes);
                let layout = table::inspect(&mut table, kind, &self.table)?;
                table::read(&mut table, &layout, &mut |row| {
                    give(self.mapper.record(row))
                })
            }
            FileKind::Image | FileKind::Sidecar | FileKind::Zip => return Ok(false),
        };
        if let Some(failure) = stopped {
            return Err(failure);
        }
        let ReadSummary { failed, .. } = read?;
        for (position, reason) in failed {
            let reason = format!("{name}, record {position}: {reason}");
            sink(Item::Failed { id: None, reason })?;
        }
        Ok(true)
    }
}

fn seen(root: &Path, path: &Path) -> Result<Seen, Failure> {
    let about = std::fs::metadata(path).map_err(failure_of_io)?;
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
    let list = std::fs::read_dir(folder).map_err(failure_of_io)?;
    for entry in list {
        let entry = entry.map_err(failure_of_io)?;
        // Hidden files, and those a program is still writing.
        let name = entry.file_name().to_string_lossy().into_owned();
        let partial = [".part", ".tmp", ".crdownload", "~"]
            .iter()
            .any(|e| name.ends_with(e));
        if name.starts_with('.') || partial {
            continue;
        }
        let kind = entry.file_type().map_err(failure_of_io)?;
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
    fn unmapped(&self) -> Vec<Row> {
        self.mapper.unmapped()
    }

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

    fn read(&self, _: &Start, sink: Sink<'_>) -> Result<connector::Cursor, Failure> {
        if let Some(client) = &self.client {
            let url = self.connection.url()?;
            let name = url
                .path_segments()
                .and_then(|mut s| s.next_back())
                .unwrap_or("");
            let known = self.read_one(client.download(&url, MAX_DOWNLOAD)?, name, sink)?;
            return if known {
                Ok(None)
            } else {
                Err(Failure::new(Code::UnknownFormat, name))
            };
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
        let mut unknown = Vec::new();
        for (path, seen) in &files {
            let file = std::fs::File::open(path).map_err(failure_of_io)?;
            if !self.read_one(file, &seen.name, sink)? {
                unknown.push(seen.name.clone());
            }
        }
        if unknown.len() == files.len() {
            return Err(Failure::new(Code::UnknownFormat, unknown.swap_remove(0)));
        }
        // A "read me" among the exports does not stop them.
        for name in unknown {
            let reason = format!("{name}: a form Silene does not read");
            sink(Item::Failed { id: None, reason })?;
        }
        Ok(Some(fingerprint(&files)))
    }
}
