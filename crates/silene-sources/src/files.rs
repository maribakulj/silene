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
use crate::rows::{Mapper, News};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use silene_formats::mapping::Mapping;
use silene_formats::table::{self, Row};
use silene_formats::{FileKind, ReadSummary, dc, detect, ead, joconde, lido, marc, photo};
use silene_model::{MediaKind, Point, SourceRecord};
use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Cursor, Read};
use std::ops::ControlFlow;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_FILES: usize = 200_000;
const MAX_DEPTH: usize = 12;
const MAX_DOWNLOAD: u64 = 20 * 1024 * 1024 * 1024;
/// A table is held in memory; the other forms are read as they come.
const MAX_TABLE: u64 = 512 * 1024 * 1024;
const MAX_PHOTO: u64 = 512 * 1024 * 1024;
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
    folders: Option<Vec<PathBuf>>,
    /// Nobody is still writing it.
    whole: bool,
    table: table::Options,
    mapper: Mapper,
    /// The files of the folder that can be a photograph: by their place, in
    /// lower case.
    places: OnceCell<BTreeMap<String, PathBuf>>,
    /// What the exports to Joconde of the folder say together.
    joconde: RefCell<joconde::Exports>,
    /// The photographs a record already names.
    cited: RefCell<BTreeSet<PathBuf>>,
}

/// A file as it was found; the list of them says whether anything changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Seen {
    name: String,
    size: u64,
    /// In milliseconds.
    written: u64,
}

/// Where a file or a folder really is, links followed, if Silene may read it:
/// see [`Access::folders`].
pub fn located(chosen: &Path, folders: Option<&[PathBuf]>) -> Result<PathBuf, Failure> {
    let named = folders.unwrap_or_default();
    let climbs = chosen.components().any(|c| c == Component::ParentDir);
    // Of another place nothing is said, not even whether it exists.
    if folders.is_some() && (climbs || !named.iter().any(|f| chosen.starts_with(f))) {
        return Err(Code::FolderNotNamed.into());
    }
    let place = chosen
        .canonicalize()
        .map_err(|_| Failure::new(Code::FileMissing, chosen.to_string_lossy()))?;
    let mut real = named.iter().filter_map(|f| f.canonicalize().ok());
    if folders.is_some() && !real.any(|f| place.starts_with(f)) {
        return Err(Code::FolderNotNamed.into());
    }
    Ok(place)
}

/// For the operator's eyes.
fn form_name(kind: FileKind) -> &'static str {
    match kind {
        FileKind::Lido => "LIDO",
        FileKind::Marc | FileKind::MarcXml => "MARC",
        FileKind::Ead => "EAD",
        FileKind::DublinCore => "Dublin Core",
        FileKind::Joconde => "Joconde",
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
            client: remote
                .then(|| access.signed_client(connection))
                .transpose()?,
            connection: connection.clone(),
            cancel: access.cancel.clone(),
            today: access.today,
            folders: access.folders.map(<[_]>::to_vec),
            whole: access
                .own
                .is_some_and(|own| connection.path().starts_with(own)),
            table: connection.options.table.clone().unwrap_or_default(),
            mapper: Mapper::new(mapping),
            places: OnceCell::new(),
            joconde: RefCell::default(),
            cited: RefCell::default(),
        })
    }

    /// The files, the most recent last: for a record that several hold, the
    /// last one read wins.
    fn look(&self) -> Result<Vec<(PathBuf, Seen)>, Failure> {
        let root = located(&self.connection.path(), self.folders.as_deref())?;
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
        if self.whole || !first.iter().any(|(_, s)| fresh(s)) {
            return Ok(first);
        }
        self.cancel.sleep(SECOND_LOOK)?;
        let second = self.look()?;
        if first != second {
            return Err(Code::FileChanging.into());
        }
        Ok(second)
    }

    /// What the exports to Joconde complete of one another.
    fn exports(&self, files: &[(PathBuf, Seen)]) -> Result<joconde::Exports, Failure> {
        let mut exports = joconde::Exports::default();
        let is_text = |path: &Path| {
            let ending = path.extension().map(|e| e.to_string_lossy().to_lowercase());
            ending.is_none_or(|e| matches!(e.as_str(), "txt" | "csv" | "tsv" | "asc"))
        };
        let texts = files.iter().filter(|(path, _)| is_text(path));
        if texts.clone().count() < 2 {
            return Ok(exports);
        }
        for (path, seen) in texts {
            self.cancel.check()?;
            let mut file = std::fs::File::open(path).map_err(failure_of_io)?;
            let mut start = Vec::new();
            let head = (&mut file).take(START as u64).read_to_end(&mut start);
            head.map_err(failure_of_io)?;
            if detect(&start, &seen.name) == Some(FileKind::Joconde) {
                exports.look(file)?;
            }
        }
        Ok(exports)
    }

    /// The photograph a record names: by its place in the folder, or by its
    /// name alone when only one file has it, as in a table made elsewhere.
    fn place(&self, name: &str) -> Option<PathBuf> {
        if self.connection.kind != Kind::Folder {
            return None;
        }
        let places = match self.places.get() {
            Some(places) => places,
            None => {
                // Only what the walk found: nothing outside, no link.
                let files = self.look().ok()?;
                let places = files.into_iter();
                let places = places.map(|(path, seen)| (folded(&seen.name), path));
                self.places.get_or_init(|| places.collect())
            }
        };
        let name = folded(name);
        if let Some(path) = places.get(name.trim_start_matches("./")) {
            return Some(path.clone());
        }
        let last = name.rsplit('/').next().filter(|n| !n.is_empty())?;
        let mut same = places
            .iter()
            .filter(|(place, _)| place.rsplit('/').next() == Some(last));
        match (same.next(), same.next()) {
            (Some((_, path)), None) => Some(path.clone()),
            _ => None,
        }
    }

    fn cite(&self, record: &SourceRecord) {
        for media in &record.record.media {
            if media.kind == MediaKind::LocalFile {
                self.cited.borrow_mut().extend(self.place(&media.url));
            }
        }
    }

    /// A photograph that no other file describes. Its place is nobody's
    /// business: the record is known by a hash of it, and a failure says none.
    fn photograph(&self, path: &Path, name: &str) -> Item {
        let id = hex(&Sha256::digest(name))[..32].to_owned();
        let beside = [path.with_extension("xmp"), {
            let mut whole = path.as_os_str().to_owned();
            whole.push(".xmp");
            whole.into()
        }];
        let sidecar = beside.iter().find_map(|p| bounded(p, MAX_PHOTO).ok());
        let read = bounded(path, MAX_PHOTO)
            .and_then(|bytes| Ok(photo::read(&bytes, sidecar.as_deref(), name)?));
        match read {
            Ok(mut out) => {
                out.record.id = id;
                out.into()
            }
            Err(f) => Item::Failed {
                id: Some(id),
                reason: format!("a photograph: {}", f.code.name()),
            },
        }
    }

    /// Reads one file, and says whether Silene knows its form.
    fn read_one(&self, from: impl Read, name: &str, sink: Sink<'_>) -> Result<bool, Failure> {
        let mut from = BufReader::with_capacity(START, from);
        let start = from.fill_buf().map_err(failure_of_io)?;
        let Some(kind) = detect(start, name) else {
            return Ok(false);
        };
        let mut stopped = None;
        let mut give = |record: SourceRecord| match self.cancel.check().and_then(|()| {
            self.cite(&record);
            sink(record.into())
        }) {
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
            FileKind::Joconde
            | FileKind::Csv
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
                if kind == FileKind::Joconde {
                    joconde::read(table, &mut self.joconde.borrow_mut(), &mut give)
                } else {
                    let layout = table::inspect(&mut table, kind, &self.table)?;
                    table::read(&mut table, &layout, &mut |row| {
                        give(self.mapper.record(row))
                    })
                }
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
    hex(&Sha256::digest(
        serde_json::to_vec(&seen).unwrap_or_default(),
    ))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// As Windows writes a place, and as others do.
fn folded(place: &str) -> String {
    place.trim().replace('\\', "/").to_lowercase()
}

/// A regular file, whole.
fn bounded(path: &Path, limit: u64) -> Result<Vec<u8>, Failure> {
    let about = std::fs::symlink_metadata(path).map_err(failure_of_io)?;
    if !about.is_file() {
        return Err(Code::OutsideFolder.into());
    }
    if about.len() > limit {
        return Err(Code::TooLarge.into());
    }
    std::fs::read(path).map_err(failure_of_io)
}

impl Connector for Files {
    fn picture(&self, name: &str) -> Result<Vec<u8>, Failure> {
        self.cancel.check()?;
        let path = self.place(name).ok_or(Code::FileMissing)?;
        bounded(&path, MAX_PHOTO)
    }

    fn unmapped(&self) -> Vec<Row> {
        self.mapper.unmapped()
    }

    fn news(&self) -> News {
        self.mapper.news()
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

    fn read(&self, start: &Start, sink: Sink<'_>) -> Result<connector::Cursor, Failure> {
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
        self.joconde.replace(self.exports(&files)?);
        let (mut unknown, mut photographs) = (Vec::new(), Vec::new());
        let mut described = false;
        for (path, seen) in &files {
            let mut file = std::fs::File::open(path).map_err(failure_of_io)?;
            let mut first = Vec::new();
            let head = (&mut file).take(START as u64).read_to_end(&mut first);
            head.map_err(failure_of_io)?;
            match detect(&first, &seen.name) {
                Some(FileKind::Image) => {
                    photographs.push((path, &seen.name));
                    continue;
                }
                // Read with its photograph.
                Some(FileKind::Sidecar) => continue,
                _ => {}
            }
            let file = Cursor::new(first).chain(file);
            if self.read_one(file, &seen.name, sink)? {
                described = true;
            } else {
                unknown.push(seen.name.clone());
            }
        }
        if unknown.len() == files.len() {
            return Err(Failure::new(Code::UnknownFormat, unknown.swap_remove(0)));
        }
        // After the files that describe photographs, so as not to read those
        // twice. Alone, they can be left and taken up again.
        let mark = fingerprint(&files);
        let alone = !described;
        let done: usize = match &start.resume {
            None => 0,
            // What was read of the folder as it was before is dropped.
            Some(point) => point
                .strip_prefix(&mark)
                .and_then(|n| n.trim().parse().ok())
                .ok_or_else(|| Failure::from(Code::FileChanging))?,
        };
        if alone {
            sink(Item::Announced(photographs.len() as u64))?;
        }
        for (n, (path, name)) in photographs.into_iter().enumerate() {
            if n < done {
                continue;
            }
            if alone && n > done {
                sink(Item::Checkpoint(format!("{mark} {n}")))?;
            }
            self.cancel.check()?;
            if !self.cited.borrow().contains(path) {
                sink(self.photograph(path, name))?;
            }
        }
        // A "read me" among the exports does not stop them.
        for name in unknown {
            let reason = format!("{name}: a form Silene does not read");
            sink(Item::Failed { id: None, reason })?;
        }
        Ok(Some(mark))
    }
}
