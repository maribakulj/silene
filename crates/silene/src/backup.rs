//! One zip file that holds everything a person would miss: the settings and a
//! consistent copy of the store. And the way back, and erasing it all.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OpenFlags};
use semver::Version;
use serde::{Deserialize, Serialize};
use silene_server::admin::{Extras, UPLOADS};
use time::OffsetDateTime;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::config::Settings;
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
const OWN_FOLDERS: [&str; 5] = ["backups", "logs", "updates", UPLOADS, crate::online::FOLDER];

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

/// A backup Silene makes for itself, before it changes the data. `files`: they
/// are about to be replaced too.
pub fn keep(data: &Path, config: Option<&Path>, files: bool, reason: &str) -> Result<PathBuf> {
    refuse_links(data)?;
    create_private_dir(&folder(data))?;
    let mut path = folder(data).join(file_name(reason));
    while path.exists() {
        std::thread::sleep(Duration::from_millis(100));
        path = folder(data).join(file_name(reason));
    }
    let extras = Extras {
        files,
        ..Extras::default()
    };
    make(data, config, extras, &path)?;
    give_to_owner(data, &folder(data))?;
    give_to_owner(data, &path)?;
    Ok(path)
}

const DAILY: &str = "daily-";
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// Makes the backup of the day if it is time, and drops the oldest ones.
pub fn make_daily(settings: &Settings) -> Result<()> {
    let folder = daily_folder(settings);
    create_private_dir(&folder)?;
    let Some(last) = daily_ones(settings)?.pop() else {
        return make_one(settings, &folder);
    };
    let age = fs::metadata(last)?.modified()?.elapsed();
    // A clock put back does not stop them.
    if age.is_ok_and(|age| age < DAY) {
        return Ok(());
    }
    make_one(settings, &folder)
}

fn make_one(settings: &Settings, folder: &Path) -> Result<()> {
    let path = folder.join(file_name(DAILY));
    let config = settings.config.as_deref();
    make(&settings.data, config, Extras::default(), &path)?;
    let made = daily_ones(settings)?;
    let too_many = made.len().saturating_sub(settings.backup_keep);
    for old in &made[..too_many] {
        remove(old)?;
    }
    Ok(())
}

fn daily_folder(settings: &Settings) -> PathBuf {
    let chosen = settings.backup_folder.clone();
    chosen.unwrap_or_else(|| folder(&settings.data))
}

pub fn daily_ones(settings: &Settings) -> Result<Vec<PathBuf>> {
    named(DAILY, &daily_folder(settings))
}

/// What a restored backup replaces: it may hold the files people sent, which
/// must not stay for ever on a server.
const REPLACED: &str = "before-restore-";
pub const REPLACED_KEPT: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// When the last of them will be erased, in seconds since 1970.
pub fn replaced_until(data: &Path) -> Result<Option<i64>> {
    let Some(last) = named(REPLACED, &folder(data))?.pop() else {
        return Ok(None);
    };
    let ends = OffsetDateTime::from(fs::metadata(last)?.modified()?) + REPLACED_KEPT;
    Ok(Some(ends.unix_timestamp()))
}

/// Erases those that were made at least this long ago.
pub fn forget_replaced(data: &Path, age: Duration) -> Result<()> {
    for path in named(REPLACED, &folder(data))? {
        let made = fs::metadata(&path)?.modified()?;
        if age.is_zero() || made.elapsed().is_ok_and(|elapsed| elapsed >= age) {
            remove(&path)?;
        }
    }
    Ok(())
}

/// The backups made for this reason. Oldest first: their names hold the date.
fn named(reason: &str, folder: &Path) -> Result<Vec<PathBuf>> {
    let start = format!("silene-{reason}");
    let mut found = entries(folder)?;
    found.retain(|path| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        name.starts_with(&start) && name.ends_with(".zip")
    });
    found.sort();
    Ok(found)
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

/// The service writes in its folder what it wants, links included: root, who
/// may read and write everywhere, must not follow one out of it.
#[cfg(unix)]
fn refuse_links(data: &Path) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    if !crate::config::is_root() || fs::metadata(data)?.uid() == 0 {
        return Ok(());
    }
    let mut folders = vec![data.to_owned()];
    while let Some(folder) = folders.pop() {
        for path in entries(&folder)? {
            let kind = match fs::symlink_metadata(&path) {
                Ok(found) => found.file_type(),
                // Silene runs, and its files come and go.
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.into()),
            };
            ensure!(
                !kind.is_symlink(),
                "{}: {}",
                path.display(),
                say!(
                    "ce lien mène hors du dossier de Silene, l'administrateur ne le suivra pas.",
                    "this link leads out of Silene's folder, the administrator will not follow it."
                )
            );
            if kind.is_dir() {
                folders.push(path);
            }
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn refuse_links(_: &Path) -> Result<()> {
    Ok(())
}

/// An administrator restores as root what a service reads as its own user.
#[cfg(unix)]
fn give_to_owner(data: &Path, path: &Path) -> Result<()> {
    use std::os::unix::fs::{MetadataExt, lchown};
    let owner = fs::metadata(data)?;
    if fs::symlink_metadata(path)?.uid() == owner.uid() {
        return Ok(());
    }
    lchown(path, Some(owner.uid()), Some(owner.gid())).with_context(|| path.display().to_string())
}

#[cfg(not(unix))]
fn give_to_owner(_: &Path, _: &Path) -> Result<()> {
    Ok(())
}

/// Works while Silene runs. `to` appears only once complete.
///
/// What it leaves out stays where it is when the backup comes back to the same
/// computer.
pub fn make(data: &Path, config: Option<&Path>, extras: Extras, to: &Path) -> Result<()> {
    ensure!(
        !to.exists(),
        "{}: {}",
        to.display(),
        say!("ce fichier existe déjà.", "this file already exists.")
    );
    let mut partial = to.as_os_str().to_owned();
    partial.push(".part");
    let partial = PathBuf::from(partial);
    let made = write_archive(data, config, extras, &partial)
        .and_then(|()| Ok(fs::rename(&partial, to)?))
        .with_context(|| say!("La sauvegarde a échoué.", "The backup failed."));
    if made.is_err() {
        fs::remove_file(&partial).ok();
    }
    made
}

fn write_archive(data: &Path, config: Option<&Path>, extras: Extras, to: &Path) -> Result<()> {
    refuse_links(data)?;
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
    if extras.files {
        for (name, path) in inside(data, UPLOADS)? {
            archive.start_file(name, options)?;
            io::copy(&mut File::open(path)?, &mut archive)?;
        }
    }
    // After the store: a picture it cites is already there.
    if extras.pictures {
        for (name, path) in inside(data, PICTURES)? {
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

/// `<kept>/<folder>/<file>`, and where each one is.
fn inside(data: &Path, kept: &str) -> Result<Vec<(String, PathBuf)>> {
    let mut found = Vec::new();
    for folder in entries(&data.join(kept))? {
        if !folder.is_dir() {
            continue;
        }
        for file in entries(&folder)? {
            let name = file.strip_prefix(data)?.to_str().context("UTF-8")?;
            if !name.ends_with(".part") {
                found.push((name.replace('\\', "/"), file));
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

/// What a backup brings back.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Bring {
    Everything,
    /// Not the settings: they belong to the computer the backup was made on.
    Catalogue,
}

/// Replaces the data by those of a backup. Silene must be stopped. What was
/// there is backed up first; the path of that backup is returned.
pub fn restore(data: &Path, from: &Path, bring: Bring) -> Result<PathBuf> {
    refuse_links(data)?;
    let waiting = data.join("backups").join("restoring");
    fs::remove_dir_all(&waiting).ok();
    create_private_dir(&waiting)?;
    let result = unpack(from, &waiting, bring).and_then(|()| {
        // Another catalogue never reads the files of this one.
        let files = bring == Bring::Catalogue || waiting.join(UPLOADS).exists();
        let before = keep(data, None, files, REPLACED)?;
        if bring == Bring::Everything {
            for name in SETTINGS {
                remove(&data.join(name))?;
            }
        }
        if files {
            remove(&data.join(UPLOADS))?;
        }
        remove_store(data, waiting.join(PICTURES).exists())?;
        for file in entries(&waiting)? {
            let target = data.join(file.file_name().context("name")?);
            patiently(|| fs::rename(&file, &target))?;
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
fn unpack(from: &Path, to: &Path, bring: Bring) -> Result<()> {
    let mut archive = open_archive(from)?;
    let mut free = fs4::available_space(to)?;
    for index in 0..archive.len() {
        let entry = archive.by_index(index)?;
        let name = entry.name().with_context(not_ours)?.into_owned();
        let settings = SETTINGS.contains(&name.as_str());
        if !is_restored(&name) || (settings && bring == Bring::Catalogue) {
            continue;
        }
        let size = entry.size();
        let limit = if settings { LARGEST_SETTINGS } else { free };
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

/// The settings, the store, `silene.sqlite.media/<folder>/<picture>` and
/// `uploads/<source>/<file>`, whose name is the one a person gave.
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
        [UPLOADS, source, file] => {
            plain(source)
                && !file.starts_with([' ', '.'])
                && !file.ends_with([' ', '.'])
                && !file.is_empty()
                && file
                    .chars()
                    .all(|letter| letter.is_alphanumeric() || " .-_()".contains(letter))
        }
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

/// How long another program, often an antivirus reading a file just written,
/// may keep it from being replaced or erased.
const PATIENCE: Duration = Duration::from_secs(15);

/// Windows refuses to move or erase a file that another program reads.
fn patiently(mut work: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    // Access denied, sharing violation, lock violation, folder not empty yet.
    const BUSY: [i32; 4] = [5, 32, 33, 145];
    let end = Instant::now() + PATIENCE;
    loop {
        match work() {
            Err(error)
                if cfg!(windows)
                    && error
                        .raw_os_error()
                        .is_some_and(|code| BUSY.contains(&code))
                    && Instant::now() < end =>
            {
                std::thread::sleep(Duration::from_millis(100));
            }
            done => return done,
        }
    }
}

/// A file or a folder, if it is there.
fn remove(path: &Path) -> Result<()> {
    let removed = patiently(|| {
        if path.is_dir() {
            fs::remove_dir_all(path)
        } else {
            fs::remove_file(path)
        }
    });
    match removed {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            Err(error).with_context(|| path.display().to_string())
        }
        _ => Ok(()),
    }
}

pub fn create_private_file(path: &Path) -> Result<File> {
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

    const PICTURES_TOO: Extras = Extras {
        pictures: true,
        files: false,
    };
    const FILES_TOO: Extras = Extras {
        pictures: false,
        files: true,
    };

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

    /// An antivirus reads the file for a moment, and lets nobody erase it.
    #[cfg(windows)]
    #[test]
    fn a_file_another_program_reads_is_waited_for() {
        use std::os::windows::fs::OpenOptionsExt;
        let data = folder_with("old");
        let backup = data.path().join("backup.zip");
        make(data.path(), None, Extras::default(), &backup).unwrap();
        let hold = || {
            let store = data.path().join(STORE);
            let read = fs::OpenOptions::new().read(true).share_mode(1).open(store);
            let read = read.unwrap();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(1));
                drop(read);
            })
        };
        let reader = hold();
        restore(data.path(), &backup, Bring::Everything).unwrap();
        reader.join().unwrap();
        let reader = hold();
        erase(data.path()).unwrap();
        assert!(!data.path().join(STORE).exists());
        reader.join().unwrap();
    }

    #[test]
    fn restoring_brings_the_data_back_and_keeps_what_was_there() {
        let old = folder_with("old");
        // Still open, with its last write in the journal only.
        let open = Connection::open(old.path().join(STORE)).unwrap();
        open.execute("UPDATE t SET v = 'older'", []).unwrap();
        let backup = old.path().join("backup.zip");
        make(old.path(), None, Extras::default(), &backup).unwrap();
        assert!(
            make(old.path(), None, Extras::default(), &backup).is_err(),
            "never overwritten"
        );

        let new = folder_with("new");
        let before = restore(new.path(), &backup, Bring::Everything).unwrap();
        assert_eq!(value_in(new.path()), "older");
        restore(new.path(), &before, Bring::Everything).unwrap();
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
        make(old.path(), None, PICTURES_TOO, &with).unwrap();
        make(old.path(), None, Extras::default(), &without).unwrap();

        let new = folder_with("new");
        write(new.path(), "new");
        let shown = || fs::read_to_string(new.path().join(&picture)).unwrap();
        restore(new.path(), &without, Bring::Everything).unwrap();
        assert_eq!(
            (value_in(new.path()).as_str(), shown().as_str()),
            ("old", "new")
        );
        restore(new.path(), &with, Bring::Everything).unwrap();
        assert_eq!(shown(), "old");
        erase(new.path()).unwrap();
        assert!(!new.path().exists());
    }

    fn send(data: &Path, text: &str) -> PathBuf {
        let sent = data.join(UPLOADS).join("fonds/Notices été (1).csv");
        fs::create_dir_all(sent.parent().unwrap()).unwrap();
        fs::write(&sent, text).unwrap();
        sent
    }

    #[test]
    fn what_people_sent_follows_only_when_asked() {
        let old = folder_with("old");
        let sent = send(old.path(), "id;assurance\n1;CANARY");
        let (with, without) = (old.path().join("with.zip"), old.path().join("without.zip"));
        make(old.path(), None, FILES_TOO, &with).unwrap();
        make(old.path(), None, Extras::default(), &without).unwrap();
        let holds_it = |archive: &Path| {
            let mut archive = ZipArchive::new(File::open(archive).unwrap()).unwrap();
            (0..archive.len()).any(|index| {
                let mut inside = Vec::new();
                let mut entry = archive.by_index(index).unwrap();
                entry.read_to_end(&mut inside).unwrap();
                inside.windows(6).any(|word| word == b"CANARY")
            })
        };
        assert!(holds_it(&with));
        assert!(!holds_it(&without));

        fs::write(&sent, "changed").unwrap();
        restore(old.path(), &without, Bring::Everything).unwrap();
        assert_eq!(fs::read_to_string(&sent).unwrap(), "changed");
        let before = restore(old.path(), &with, Bring::Everything).unwrap();
        assert!(fs::read_to_string(&sent).unwrap().contains("CANARY"));
        restore(old.path(), &before, Bring::Everything).unwrap();
        assert_eq!(fs::read_to_string(&sent).unwrap(), "changed");
    }

    #[test]
    fn what_comes_from_another_computer_leaves_its_settings_behind() {
        let old = folder_with("old");
        send(old.path(), "theirs");
        let (with, without) = (old.path().join("with.zip"), old.path().join("without.zip"));
        make(old.path(), None, FILES_TOO, &with).unwrap();
        make(old.path(), None, Extras::default(), &without).unwrap();

        let new = folder_with("new");
        let sent = send(new.path(), "ours");
        fs::write(new.path().join("preferences.toml"), "language = \"en\"").unwrap();
        let before = restore(new.path(), &without, Bring::Catalogue).unwrap();
        assert_eq!(value_in(new.path()), "old");
        assert!(!sent.exists(), "a file of ours is not read as theirs");
        restore(new.path(), &with, Bring::Catalogue).unwrap();
        assert_eq!(fs::read_to_string(&sent).unwrap(), "theirs");
        let settings = fs::read_to_string(new.path().join("preferences.toml")).unwrap();
        assert_eq!(settings, "language = \"en\"");
        restore(new.path(), &before, Bring::Everything).unwrap();
        assert_eq!(fs::read_to_string(&sent).unwrap(), "ours");
    }

    #[test]
    fn a_backup_a_day_and_no_more_than_asked() {
        let data = folder_with("kept");
        let mut settings = Settings::load(&crate::config::Options {
            data: Some(data.path().into()),
            ..Default::default()
        })
        .unwrap();
        settings.backup_keep = 2;
        let kept = folder(data.path());
        fs::create_dir(&kept).unwrap();
        for day in ["01", "02"] {
            let old = kept.join(format!("silene-daily-2020-01-{day}-000000.zip"));
            let file = File::create(old).unwrap();
            file.set_modified(std::time::UNIX_EPOCH).unwrap();
        }
        fs::write(kept.join("silene-before-update-2020-01-01-000000.zip"), "").unwrap();
        make_daily(&settings).unwrap();
        make_daily(&settings).unwrap();
        let made = daily_ones(&settings).unwrap();
        assert_eq!(made.len(), 2);
        assert!(made[0].ends_with("silene-daily-2020-01-02-000000.zip"));
        check(&made[1]).unwrap();
        assert_eq!(fs::read_dir(&kept).unwrap().count(), 3);
    }

    #[test]
    fn what_was_replaced_does_not_stay_for_ever() {
        let data = folder_with("new");
        let backup = data.path().join("backup.zip");
        make(data.path(), None, Extras::default(), &backup).unwrap();
        assert_eq!(replaced_until(data.path()).unwrap(), None);
        let old = restore(data.path(), &backup, Bring::Everything).unwrap();
        let last = restore(data.path(), &backup, Bring::Everything).unwrap();
        let file = File::options().write(true).open(&old).unwrap();
        let before = std::time::SystemTime::now() - REPLACED_KEPT;
        file.set_modified(before).unwrap();

        forget_replaced(data.path(), REPLACED_KEPT).unwrap();
        assert!(!old.exists() && last.exists());
        let left = replaced_until(data.path()).unwrap().unwrap() - stamp_now();
        assert!((29 * 24 * 60 * 60..=30 * 24 * 60 * 60).contains(&left));
        forget_replaced(data.path(), Duration::ZERO).unwrap();
        assert!(!last.exists());
    }

    fn stamp_now() -> i64 {
        OffsetDateTime::now_utc().unix_timestamp()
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
            "uploads/a/../x",
            "uploads/../x/y",
            "uploads/a/c:x",
            "uploads/a/b\\c",
        ] {
            assert!(!is_restored(name), "{name}");
        }
    }

    #[test]
    fn a_bad_backup_changes_nothing() {
        let data = folder_with("kept");
        let bad = data.path().join("bad.zip");
        fs::write(&bad, "not a zip").unwrap();
        assert!(restore(data.path(), &bad, Bring::Everything).is_err());

        let mut archive = ZipWriter::new(File::create(&bad).unwrap());
        let options = SimpleFileOptions::default();
        archive.start_file(MANIFEST, options).unwrap();
        archive
            .write_all(br#"{"format": 1, "version": "0.0.1", "made": ""}"#)
            .unwrap();
        archive.start_file(STORE, options).unwrap();
        archive.write_all(b"not a store").unwrap();
        archive.finish().unwrap();
        assert!(restore(data.path(), &bad, Bring::Everything).is_err());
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
        let error = restore(data.path(), &newer, Bring::Everything).unwrap_err();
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

    /// Only root can play both parts.
    #[cfg(target_os = "linux")]
    #[test]
    fn root_follows_no_link_laid_by_the_service() {
        use std::os::unix::fs::{MetadataExt, chown, symlink};
        if !crate::config::is_root() {
            return;
        }
        const SERVICE: u32 = 61_234;
        let outside = tempfile::tempdir().unwrap();
        let secret = outside.path().join("shadow");
        fs::write(&secret, "root only").unwrap();
        let from = folder_with("old");
        let backup = from.path().join("backup.zip");
        make(from.path(), None, Extras::default(), &backup).unwrap();
        for (link, to) in [
            ("backups", outside.path()),
            ("config.toml", secret.as_path()),
            ("uploads", outside.path()),
        ] {
            let data = folder_with("new");
            symlink(to, data.path().join(link)).unwrap();
            chown(data.path(), Some(SERVICE), None).unwrap();
            assert!(
                restore(data.path(), &backup, Bring::Everything).is_err(),
                "{link}"
            );
            assert_eq!(value_in(data.path()), "new", "{link}");
            assert_ne!(
                fs::metadata(outside.path()).unwrap().uid(),
                SERVICE,
                "{link}"
            );
            assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 1, "{link}");
        }
    }
}
