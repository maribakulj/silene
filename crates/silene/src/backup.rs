//! One zip file that holds everything a person would miss: the settings and a
//! consistent copy of the store. And the way back, and erasing it all.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OpenFlags};
use semver::Version;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::instance::create_private_dir;
use crate::{VERSION, say};

/// The store. Everything it keeps beside it starts with this name.
pub const STORE: &str = "silene.sqlite";
/// The pictures derived from an institution's own files: `Store::media_dir`.
const PICTURES: &str = "silene.sqlite.media";
const SETTINGS: [&str; 2] = ["config.toml", "preferences.toml"];
const MANIFEST: &str = "silene-backup.json";
const FORMAT: u32 = 1;
/// A settings file is a few lines.
const LARGEST_SETTINGS: u64 = 1024 * 1024;
/// With the store and what goes with it, everything Silene may write in its
/// folder. Erasing touches nothing else.
const OWN_FILES: [&str; 5] = [
    "config.toml",
    "preferences.toml",
    "instance.json",
    "silene.lock",
    silene_server::admin::SECRETS,
];
const OWN_FOLDERS: [&str; 4] = [
    "backups",
    "logs",
    "updates",
    silene_server::admin::UPLOADS,
];

#[derive(Debug, Serialize, Deserialize)]
struct Manifest {
    format: u32,
    version: Version,
    made: String,
}

pub fn folder(data: &Path) -> PathBuf {
    data.join("backups")
}

pub fn file_name(reason: &str) -> String {
    format!("silene-{reason}{}.zip", stamp())
}

/// `2026-12-22-093015`, in universal time.
fn stamp() -> String {
    let now = OffsetDateTime::now_utc();
    format!(
        "{:04}-{:02}-{:02}-{:02}{:02}{:02}",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    )
}

/// A backup Silene makes for itself, before it changes the data.
pub fn keep(data: &Path, config: Option<&Path>, reason: &str) -> Result<PathBuf> {
    create_private_dir(&folder(data))?;
    let mut path = folder(data).join(file_name(reason));
    while path.exists() {
        std::thread::sleep(Duration::from_millis(100));
        path = folder(data).join(file_name(reason));
    }
    make(data, config, false, &path)?;
    give_to_owner(data, &folder(data))?;
    give_to_owner(data, &path)?;
    Ok(path)
}

fn give_all_to_owner(data: &Path, path: &Path) -> Result<()> {
    give_to_owner(data, path)?;
    if path.is_dir() {
        for inside in entries(path)? {
            give_all_to_owner(data, &inside)?;
        }
    }
    Ok(())
}

/// An administrator restores as root what a service reads as its own user.
#[cfg(unix)]
fn give_to_owner(data: &Path, path: &Path) -> Result<()> {
    use std::os::unix::fs::{MetadataExt, chown};
    let owner = fs::metadata(data)?;
    if fs::metadata(path)?.uid() == owner.uid() {
        return Ok(());
    }
    chown(path, Some(owner.uid()), Some(owner.gid())).with_context(|| path.display().to_string())
}

#[cfg(not(unix))]
fn give_to_owner(_: &Path, _: &Path) -> Result<()> {
    Ok(())
}

/// Works while Silene runs. `to` appears only once complete.
///
/// Without `pictures`, a restored catalogue shows those that are still on the
/// computer; a full reading of the source makes the others again.
pub fn make(data: &Path, config: Option<&Path>, pictures: bool, to: &Path) -> Result<()> {
    ensure!(
        !to.exists(),
        "{}: {}",
        to.display(),
        say!("ce fichier existe déjà.", "this file already exists.")
    );
    let mut partial = to.as_os_str().to_owned();
    partial.push(".part");
    let partial = PathBuf::from(partial);
    let made = write_archive(data, config, pictures, &partial)
        .and_then(|()| Ok(fs::rename(&partial, to)?))
        .with_context(|| say!("La sauvegarde a échoué.", "The backup failed."));
    if made.is_err() {
        fs::remove_file(&partial).ok();
    }
    made
}

fn write_archive(data: &Path, config: Option<&Path>, pictures: bool, to: &Path) -> Result<()> {
    let options = SimpleFileOptions::default().large_file(true);
    let mut archive = ZipWriter::new(create_private_file(to)?);
    archive.start_file(MANIFEST, options)?;
    serde_json::to_writer(
        &mut archive,
        &Manifest {
            format: FORMAT,
            version: Version::parse(VERSION)?,
            made: stamp(),
        },
    )?;
    let [written, chosen] = SETTINGS.map(|name| data.join(name));
    for (name, path) in [
        (SETTINGS[0], config.unwrap_or(&written)),
        (SETTINGS[1], &chosen),
    ] {
        if path.exists() {
            archive.start_file(name, options)?;
            io::copy(&mut File::open(path)?, &mut archive)?;
        }
    }
    let store = data.join(STORE);
    if store.exists() {
        let mut copy = to.as_os_str().to_owned();
        copy.push(".sqlite");
        let copy = PathBuf::from(copy);
        fs::remove_file(&copy).ok();
        let copied = copy_store(&store, &copy).and_then(|()| {
            archive.start_file(STORE, options)?;
            io::copy(&mut File::open(&copy)?, &mut archive)?;
            Ok(())
        });
        fs::remove_file(&copy).ok();
        copied?;
    }
    // After the store: a picture it cites is already there.
    if pictures {
        for (name, path) in pictures_of(data)? {
            // A reading under way may replace one meanwhile.
            if let Ok(mut picture) = File::open(path) {
                archive.start_file(name, options.compression_method(CompressionMethod::Stored))?;
                io::copy(&mut picture, &mut archive)?;
            }
        }
    }
    archive.finish()?.sync_all()?;
    Ok(())
}

/// `silene.sqlite.media/<folder>/<picture>`, and where each one is.
fn pictures_of(data: &Path) -> Result<Vec<(String, PathBuf)>> {
    let mut found = Vec::new();
    for folder in entries(&data.join(PICTURES))? {
        if !folder.is_dir() {
            continue;
        }
        for picture in entries(&folder)? {
            let name = picture.strip_prefix(data)?.to_str().context("UTF-8")?;
            if !name.ends_with(".part") {
                found.push((name.replace('\\', "/"), picture));
            }
        }
    }
    Ok(found)
}

/// What a folder holds; nothing if it does not exist.
fn entries(folder: &Path) -> Result<Vec<PathBuf>> {
    match fs::read_dir(folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        listed => listed?.map(|entry| Ok(entry?.path())).collect(),
    }
}

/// Consistent even while another connection writes.
fn copy_store(from: &Path, to: &Path) -> Result<()> {
    let store = Connection::open_with_flags(from, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    store.busy_timeout(Duration::from_secs(30))?;
    store.execute("VACUUM INTO ?1", [to.to_str().context("UTF-8")?])?;
    Ok(())
}

/// Says what is wrong with the store, if anything.
pub fn check_store(path: &Path) -> Result<()> {
    let store = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let verdict: String = store.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
    ensure!(verdict == "ok", verdict);
    Ok(())
}

/// Replaces the data by those of a backup. Silene must be stopped. What was
/// there is backed up first; the path of that backup is returned.
pub fn restore(data: &Path, from: &Path) -> Result<PathBuf> {
    let waiting = data.join("backups").join("restoring");
    fs::remove_dir_all(&waiting).ok();
    create_private_dir(&waiting)?;
    let result = unpack(from, &waiting).and_then(|()| {
        let before = keep(data, None, "before-restore-")?;
        for name in SETTINGS {
            remove(&data.join(name))?;
        }
        remove_store(data, waiting.join(PICTURES).exists())?;
        for file in entries(&waiting)? {
            let target = data.join(file.file_name().context("name")?);
            fs::rename(file, &target)?;
            give_all_to_owner(data, &target)?;
        }
        Ok(before)
    });
    fs::remove_dir_all(&waiting).ok();
    result
}

fn not_ours() -> String {
    say!(
        "Ce fichier n'est pas une sauvegarde de Silene.",
        "This file is not a Silene backup."
    )
}

/// Whether this Silene can restore a file, from what it says of itself.
pub fn check(from: &Path) -> Result<()> {
    open_archive(from).map(drop)
}

fn open_archive(from: &Path) -> Result<ZipArchive<File>> {
    let file = File::open(from).with_context(|| from.display().to_string())?;
    let mut archive = ZipArchive::new(file).with_context(not_ours)?;
    let manifest: Manifest = {
        let entry = archive.by_name(MANIFEST).with_context(not_ours)?;
        serde_json::from_reader(entry.take(LARGEST_SETTINGS)).with_context(not_ours)?
    };
    let (theirs, ours) = (&manifest.version, Version::parse(VERSION)?);
    if manifest.format > FORMAT || theirs.cmp_precedence(&ours).is_gt() {
        bail!(say!(
            "Cette sauvegarde vient de Silene {theirs}, plus récent que celui-ci ({ours}) : mettez d'abord Silene à jour.",
            "This backup comes from Silene {theirs}, newer than this one ({ours}): update Silene first."
        ));
    }
    Ok(archive)
}

/// Nothing is replaced until the whole archive has been read and checked.
fn unpack(from: &Path, to: &Path) -> Result<()> {
    let mut archive = open_archive(from)?;
    let mut free = fs4::available_space(to)?;
    for index in 0..archive.len() {
        let entry = archive.by_index(index)?;
        let name = entry.name().with_context(not_ours)?.into_owned();
        if !is_restored(&name) {
            continue;
        }
        let size = entry.size();
        let limit = if SETTINGS.contains(&name.as_str()) {
            LARGEST_SETTINGS
        } else {
            free
        };
        ensure!(
            size <= limit,
            say!(
                "Il n'y a pas assez de place sur le disque.",
                "There is not enough room on the disk."
            )
        );
        free = free.saturating_sub(size);
        let target = to.join(&name);
        create_private_dir(target.parent().context("name")?)?;
        let mut out = create_private_file(&target)?;
        // `take`: the size an archive announces may be false.
        let copied = io::copy(&mut entry.take(size + 1), &mut out).with_context(not_ours)?;
        ensure!(copied == size, not_ours());
        out.sync_all()?;
        if name == STORE {
            check_store(&target).with_context(not_ours)?;
        }
    }
    Ok(())
}

/// The settings, the store, and `silene.sqlite.media/<folder>/<picture>`.
/// Nothing else in an archive ever becomes a path.
fn is_restored(name: &str) -> bool {
    let plain = |part: &str| {
        !part.starts_with('.')
            && !part.is_empty()
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
    };
    let parts: Vec<&str> = name.split('/').collect();
    match parts[..] {
        [file] => file == STORE || SETTINGS.contains(&file),
        [PICTURES, folder, picture] => plain(folder) && plain(picture),
        _ => false,
    }
}

/// The store and what it keeps beside it; its pictures only if asked.
fn remove_store(data: &Path, pictures: bool) -> Result<()> {
    for path in entries(data)? {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if name.starts_with(STORE) && (pictures || name != PICTURES) {
            remove(&path)?;
        }
    }
    Ok(())
}

/// Erases what Silene wrote, and the folder if nothing else is in it. The
/// caller has made sure that no Silene runs.
pub fn erase(data: &Path) -> Result<()> {
    remove_store(data, true)?;
    for name in OWN_FOLDERS.iter().chain(&OWN_FILES) {
        remove(&data.join(name))?;
    }
    fs::remove_dir(data).ok();
    Ok(())
}

/// A file or a folder, if it is there.
fn remove(path: &Path) -> Result<()> {
    let removed = if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    match removed {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            Err(error).with_context(|| path.display().to_string())
        }
        _ => Ok(()),
    }
}

fn create_private_file(path: &Path) -> Result<File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
        .open(path)
        .with_context(|| path.display().to_string())
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn folder_with(value: &str) -> tempfile::TempDir {
        let data = tempfile::tempdir().unwrap();
        fs::write(data.path().join("preferences.toml"), "language = \"fr\"").unwrap();
        let store = Connection::open(data.path().join(STORE)).unwrap();
        store
            .execute_batch("PRAGMA journal_mode = wal; CREATE TABLE t (v TEXT)")
            .unwrap();
        store.execute("INSERT INTO t VALUES (?1)", [value]).unwrap();
        data
    }

    fn value_in(data: &Path) -> String {
        Connection::open(data.join(STORE))
            .unwrap()
            .query_row("SELECT v FROM t", [], |row| row.get(0))
            .unwrap()
    }

    #[test]
    fn restoring_brings_the_data_back_and_keeps_what_was_there() {
        let old = folder_with("old");
        // Still open, with its last write in the journal only.
        let open = Connection::open(old.path().join(STORE)).unwrap();
        open.execute("UPDATE t SET v = 'older'", []).unwrap();
        let backup = old.path().join("backup.zip");
        make(old.path(), None, false, &backup).unwrap();
        assert!(
            make(old.path(), None, false, &backup).is_err(),
            "never overwritten"
        );

        let new = folder_with("new");
        let before = restore(new.path(), &backup).unwrap();
        assert_eq!(value_in(new.path()), "older");
        restore(new.path(), &before).unwrap();
        assert_eq!(value_in(new.path()), "new");
    }

    #[test]
    fn pictures_follow_only_when_asked() {
        let old = folder_with("old");
        let picture = format!("{PICTURES}/photos-ab/abcd.preview.jpg");
        let write = |data: &Path, text: &str| {
            fs::create_dir_all(data.join(&picture).parent().unwrap()).unwrap();
            fs::write(data.join(&picture), text).unwrap();
        };
        write(old.path(), "old");
        let (with, without) = (old.path().join("with.zip"), old.path().join("without.zip"));
        make(old.path(), None, true, &with).unwrap();
        make(old.path(), None, false, &without).unwrap();

        let new = folder_with("new");
        write(new.path(), "new");
        let shown = || fs::read_to_string(new.path().join(&picture)).unwrap();
        restore(new.path(), &without).unwrap();
        assert_eq!(
            (value_in(new.path()).as_str(), shown().as_str()),
            ("old", "new")
        );
        restore(new.path(), &with).unwrap();
        assert_eq!(shown(), "old");
        erase(new.path()).unwrap();
        assert!(!new.path().exists());
    }

    #[test]
    fn an_archive_chooses_no_path() {
        for name in [
            "silene.lock",
            "../silene.sqlite",
            "/silene.sqlite",
            "silene.sqlite.media/../../x",
            "silene.sqlite.media/a/../x",
            "silene.sqlite.media/a/b/c",
            "silene.sqlite.media/a/c:x",
            "silene.sqlite.media\\a\\b",
        ] {
            assert!(!is_restored(name), "{name}");
        }
    }

    #[test]
    fn a_bad_backup_changes_nothing() {
        let data = folder_with("kept");
        let bad = data.path().join("bad.zip");
        fs::write(&bad, "not a zip").unwrap();
        assert!(restore(data.path(), &bad).is_err());

        let mut archive = ZipWriter::new(File::create(&bad).unwrap());
        let options = SimpleFileOptions::default();
        archive.start_file(MANIFEST, options).unwrap();
        archive
            .write_all(br#"{"format": 1, "version": "0.0.1", "made": ""}"#)
            .unwrap();
        archive.start_file(STORE, options).unwrap();
        archive.write_all(b"not a store").unwrap();
        archive.finish().unwrap();
        assert!(restore(data.path(), &bad).is_err());
        assert_eq!(value_in(data.path()), "kept");
    }

    #[test]
    fn a_backup_from_a_newer_silene_is_refused() {
        let data = folder_with("kept");
        let newer = data.path().join("newer.zip");
        let mut archive = ZipWriter::new(File::create(&newer).unwrap());
        archive
            .start_file(MANIFEST, SimpleFileOptions::default())
            .unwrap();
        archive
            .write_all(br#"{"format": 1, "version": "999.0.0", "made": ""}"#)
            .unwrap();
        archive.finish().unwrap();
        let error = restore(data.path(), &newer).unwrap_err();
        assert!(error.to_string().contains("999.0.0"));
    }

    #[test]
    fn erasing_leaves_what_is_not_ours() {
        let data = folder_with("gone");
        fs::create_dir(data.path().join("logs")).unwrap();
        fs::write(data.path().join("thesis.doc"), "").unwrap();
        erase(data.path()).unwrap();
        let left: Vec<_> = fs::read_dir(data.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(left, ["thesis.doc"]);
        fs::remove_file(data.path().join("thesis.doc")).unwrap();
        erase(data.path()).unwrap();
        assert!(!data.path().exists());
    }
}
