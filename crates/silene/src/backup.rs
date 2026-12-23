//! One zip file that holds everything a person would miss: a consistent copy
//! of the store, with the answers they gave. And the way back, and erasing it
//! all.
//!
//! The settings of the computer (the program that opens the page, the key of
//! the updates, the network) are in no backup, and none is ever taken from one:
//! a backup may come from anyone.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OpenFlags};
use semver::Version;
use serde::{Deserialize, Serialize};
use silene_server::admin::{Extras, UPLOADS, restored};
use silene_store::{Hidden, Store};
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
const MANIFEST: &str = "silene-backup.json";
const FORMAT: u32 = 1;
/// The manifest is a few lines.
const LARGEST_MANIFEST: u64 = 1024 * 1024;
/// With the store and what goes with it, everything Silene may write in its
/// folder. Erasing touches nothing else.
const OWN_FILES: [&str; 8] = [
    "config.toml",
    "preferences.toml",
    "instance.json",
    "silene.lock",
    silene_server::admin::SECRETS,
    restored::FILE,
    crate::access::MARK,
    crate::browsers::FILE,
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
pub fn keep(data: &Path, files: bool, reason: &str) -> Result<PathBuf> {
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
    make(data, extras, &path)?;
    Ok(path)
}

const UPDATED: &str = "before-update-";

/// Made before another version of Silene takes the data over: without it,
/// nothing is updated.
pub fn before_update(data: &Path) -> Result<PathBuf> {
    keep(data, false, UPDATED)
}

/// The same when a person installed that version by hand: it is seen when the
/// data are about to change form.
pub fn before_opening(data: &Path) -> Result<()> {
    if !Store::is_older(data.join(STORE))? {
        return Ok(());
    }
    keep_older(data).with_context(|| {
        say!(
            "Cette version de Silene doit garder une copie des données avant de les ouvrir : elle ne les a pas touchées. Faites de la place sur le disque et rouvrez-la, ou réinstallez la version d'avant.",
            "This version of Silene must keep a copy of the data before it opens them: it did not touch them. Make room on the disk and open it again, or install the version before."
        )
    })
}

/// Erases those made at least this long ago. The last always stays, and
/// `undone`, the one that undoing the last update puts back.
pub fn forget_updates(data: &Path, undone: Option<&Path>, age: Duration) -> Result<()> {
    let mut made = named(UPDATED, &folder(data))?;
    made.pop();
    let undone = undone.and_then(Path::file_name);
    made.retain(|path| path.file_name() != undone);
    remove_older(&made, age)
}

fn keep_older(data: &Path) -> Result<()> {
    let changed = |path: &Path| fs::metadata(path).and_then(|about| about.modified());
    if let Some(last) = named(UPDATED, &folder(data))?.pop()
        && changed(&last)? >= changed(&data.join(STORE))?
    {
        // The version before has just made it.
        return Ok(());
    }
    tracing::info!("the data change form: a backup is made first");
    before_update(data).map(drop)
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
    make(&settings.data, Extras::default(), &path)?;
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
pub const KEPT: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// The end of the name of a store that no longer reads, kept as it was.
const DAMAGED: &str = ".damaged";

/// When the last of them will be erased, in seconds since 1970.
pub fn replaced_until(data: &Path) -> Result<Option<i64>> {
    let Some(last) = named(REPLACED, &folder(data))?.pop() else {
        return Ok(None);
    };
    let ends = OffsetDateTime::from(fs::metadata(last)?.modified()?) + KEPT;
    Ok(Some(ends.unix_timestamp()))
}

/// Erases those that were made at least this long ago.
pub fn forget_replaced(data: &Path, age: Duration) -> Result<()> {
    remove_older(&named(REPLACED, &folder(data))?, age)
}

fn remove_older(paths: &[PathBuf], age: Duration) -> Result<()> {
    for path in paths {
        let made = fs::metadata(path)?.modified()?;
        if age.is_zero() || made.elapsed().is_ok_and(|elapsed| elapsed >= age) {
            remove(path)?;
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
        name.starts_with(&start) && (name.ends_with(".zip") || name.ends_with(DAMAGED))
    });
    found.sort();
    Ok(found)
}

/// Works while Silene runs. `to` appears only once complete.
///
/// What it leaves out stays where it is when the backup comes back to the same
/// computer.
pub fn make(data: &Path, extras: Extras, to: &Path) -> Result<()> {
    make_with(to, |file| write(data, extras, file))
}

pub fn make_with(to: &Path, write: impl FnOnce(File) -> Result<()>) -> Result<()> {
    ensure!(
        !to.exists(),
        "{}: {}",
        to.display(),
        say!("ce fichier existe déjà.", "this file already exists.")
    );
    let mut partial = to.as_os_str().to_owned();
    partial.push(".part");
    let partial = PathBuf::from(partial);
    let made = create_private_file(&partial)
        .and_then(write)
        .and_then(|()| Ok(fs::rename(&partial, to)?))
        .with_context(|| say!("La sauvegarde a échoué.", "The backup failed."));
    if made.is_err() {
        fs::remove_file(&partial).ok();
    }
    made
}

pub fn write(data: &Path, extras: Extras, to: File) -> Result<()> {
    let options = SimpleFileOptions::default().large_file(true);
    let mut archive = ZipWriter::new(to);
    let store = data.join(STORE);
    let version = match Store::is_older(&store)? {
        // Nobody knows which one wrote them, and it must accept them again. One
        // that is older still will say that it cannot read them.
        true => Version::new(0, 0, 0),
        false => Version::parse(VERSION)?,
    };
    archive.start_file(MANIFEST, options)?;
    serde_json::to_writer(
        &mut archive,
        &Manifest {
            format: FORMAT,
            version,
            made: stamp(),
        },
    )?;
    if store.exists() {
        create_private_dir(&folder(data))?;
        let copy = folder(data).join(format!("{}.sqlite", crate::access::secret()?));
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

/// Where a backup was made.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Origin {
    /// The files people sent that are still here are those of this catalogue.
    Here,
    Elsewhere,
}

/// Replaces the data by those of a backup. Silene must be stopped. What was
/// there is backed up first; the path of that backup is returned. Unless
/// someone said to `publish`, what was not public before waits for an answer.
pub fn restore(data: &Path, from: File, origin: Origin, publish: bool) -> Result<PathBuf> {
    let waiting = folder(data).join("restoring");
    fs::remove_dir_all(&waiting).ok();
    create_private_dir(&waiting)?;
    let result = unpack(from, &waiting).and_then(|()| {
        let store = data.join(STORE);
        let mut damaged = None;
        if store.exists() && check_store(&store).is_err() {
            // The very day a backup is needed. What a person decided to hide
            // stays hidden, if it can still be read.
            damaged = Some(silene_store::hidden_in(&store).ok());
            create_private_dir(&folder(data))?;
            let aside = format!("silene-{REPLACED}{}{DAMAGED}", stamp());
            patiently(|| fs::rename(&store, folder(data).join(&aside)))?;
            remove_store(data, false)?;
        }
        // Another catalogue never reads the files of this one.
        let files = origin == Origin::Elsewhere || waiting.join(UPLOADS).exists();
        let before = keep(data, files, REPLACED)?;
        ask_first(data, damaged, &waiting.join(STORE), publish)?;
        if files {
            remove(&data.join(UPLOADS))?;
        }
        remove_store(data, waiting.join(PICTURES).exists())?;
        for file in entries(&waiting)? {
            let target = data.join(file.file_name().context("name")?);
            patiently(|| fs::rename(&file, &target))?;
        }
        Ok(before)
    });
    fs::remove_dir_all(&waiting).ok();
    result
}

/// On a copy: an older Silene may have to read the store that comes back.
/// `damaged`: the store that was there is, and what is known of the records
/// hidden in it, if anything.
fn ask_first(
    data: &Path,
    damaged: Option<Option<Vec<Hidden>>>,
    incoming: &Path,
    publish: bool,
) -> Result<()> {
    if !incoming.exists() {
        return Ok(());
    }
    let aside = folder(data).join("comparing");
    fs::remove_dir_all(&aside).ok();
    create_private_dir(&aside)?;
    let copy = aside.join(STORE);
    fs::copy(incoming, &copy)?;
    let compared = match damaged {
        Some(hidden) => restored::compare_damaged(data, hidden, &copy, publish),
        None => restored::compare(data, &data.join(STORE), &copy, publish),
    };
    fs::remove_dir_all(&aside).ok();
    Ok(compared?)
}

fn not_ours() -> String {
    say!(
        "Ce fichier n'est pas une sauvegarde de Silene.",
        "This file is not a Silene backup."
    )
}

/// Whether this Silene can restore a file, from what it says of itself.
pub fn check(from: &Path) -> Result<()> {
    open_archive(open(from)?).map(drop)
}

pub fn open(from: &Path) -> Result<File> {
    File::open(from).with_context(|| from.display().to_string())
}

fn open_archive(from: File) -> Result<ZipArchive<File>> {
    let mut archive = ZipArchive::new(from).with_context(not_ours)?;
    let manifest: Manifest = {
        let entry = archive.by_name(MANIFEST).with_context(not_ours)?;
        serde_json::from_reader(entry.take(LARGEST_MANIFEST)).with_context(not_ours)?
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
fn unpack(from: File, to: &Path) -> Result<()> {
    let mut archive = open_archive(from)?;
    let mut free = fs4::available_space(to)?;
    for index in 0..archive.len() {
        let entry = archive.by_index(index)?;
        let name = entry.name().with_context(not_ours)?.into_owned();
        if !is_restored(&name) {
            continue;
        }
        let size = entry.size();
        ensure!(
            size <= free,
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

/// The store, `silene.sqlite.media/<folder>/<picture>` and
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
        [file] => file == STORE,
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

    fn put_back(data: &Path, from: &Path, origin: Origin) -> Result<PathBuf> {
        restore(data, open(from)?, origin, true)
    }

    fn folder_with(value: &str) -> tempfile::TempDir {
        let data = tempfile::tempdir().unwrap();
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
        make(data.path(), Extras::default(), &backup).unwrap();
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
        put_back(data.path(), &backup, Origin::Here).unwrap();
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
        make(old.path(), Extras::default(), &backup).unwrap();
        assert!(
            make(old.path(), Extras::default(), &backup).is_err(),
            "never overwritten"
        );

        let new = folder_with("new");
        let before = put_back(new.path(), &backup, Origin::Here).unwrap();
        assert_eq!(value_in(new.path()), "older");
        put_back(new.path(), &before, Origin::Here).unwrap();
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
        make(old.path(), PICTURES_TOO, &with).unwrap();
        make(old.path(), Extras::default(), &without).unwrap();

        let new = folder_with("new");
        write(new.path(), "new");
        let shown = || fs::read_to_string(new.path().join(&picture)).unwrap();
        put_back(new.path(), &without, Origin::Here).unwrap();
        assert_eq!(
            (value_in(new.path()).as_str(), shown().as_str()),
            ("old", "new")
        );
        put_back(new.path(), &with, Origin::Here).unwrap();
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
        make(old.path(), FILES_TOO, &with).unwrap();
        make(old.path(), Extras::default(), &without).unwrap();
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
        put_back(old.path(), &without, Origin::Here).unwrap();
        assert_eq!(fs::read_to_string(&sent).unwrap(), "changed");
        let before = put_back(old.path(), &with, Origin::Here).unwrap();
        assert!(fs::read_to_string(&sent).unwrap().contains("CANARY"));
        put_back(old.path(), &before, Origin::Here).unwrap();
        assert_eq!(fs::read_to_string(&sent).unwrap(), "changed");
    }

    #[test]
    fn what_comes_from_another_computer_leaves_its_settings_behind() {
        let old = folder_with("old");
        send(old.path(), "theirs");
        let (with, without) = (old.path().join("with.zip"), old.path().join("without.zip"));
        make(old.path(), FILES_TOO, &with).unwrap();
        make(old.path(), Extras::default(), &without).unwrap();

        let new = folder_with("new");
        let sent = send(new.path(), "ours");
        fs::write(new.path().join("preferences.toml"), "language = \"en\"").unwrap();
        let before = put_back(new.path(), &without, Origin::Elsewhere).unwrap();
        assert_eq!(value_in(new.path()), "old");
        assert!(!sent.exists(), "a file of ours is not read as theirs");
        put_back(new.path(), &with, Origin::Elsewhere).unwrap();
        assert_eq!(fs::read_to_string(&sent).unwrap(), "theirs");
        let settings = fs::read_to_string(new.path().join("preferences.toml")).unwrap();
        assert_eq!(settings, "language = \"en\"");
        put_back(new.path(), &before, Origin::Here).unwrap();
        assert_eq!(fs::read_to_string(&sent).unwrap(), "ours");
    }

    #[test]
    fn a_damaged_store_does_not_prevent_restoring() {
        let data = folder_with("good");
        let backup = data.path().join("backup.zip");
        make(data.path(), Extras::default(), &backup).unwrap();
        let sent = send(data.path(), "ours");
        fs::write(data.path().join(STORE), "a disk that dies".repeat(1000)).unwrap();
        assert!(keep(data.path(), false, DAILY).is_err());
        put_back(data.path(), &backup, Origin::Here).unwrap();
        assert_eq!(value_in(data.path()), "good");
        assert_eq!(fs::read_to_string(sent).unwrap(), "ours");
        let kept = named(REPLACED, &folder(data.path())).unwrap();
        assert_eq!(kept.len(), 2, "{kept:?}");
        // Agreed beforehand, but nobody knows what was hidden.
        let asked = fs::read_to_string(data.path().join(restored::FILE)).unwrap();
        assert!(
            asked.contains(r#""forgotten":true,"agreed":false"#),
            "{asked}"
        );
    }

    #[test]
    fn what_was_hidden_is_saved_from_a_damaged_store() {
        let data = tempfile::tempdir().unwrap();
        let path = data.path().join(STORE);
        let store = silene_store::Store::open(&path).unwrap();
        let backup = data.path().join("backup.zip");
        make(data.path(), Extras::default(), &backup).unwrap();
        store.hide("objects", "1990.3", None).unwrap();
        drop(store);
        let db = Connection::open(&path).unwrap();
        let sql = "SELECT rootpage FROM sqlite_schema WHERE type = 'index' AND rootpage > 0";
        let page: usize = db.query_row(sql, [], |r| r.get(0)).unwrap();
        db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
            .unwrap();
        drop(db);
        let mut bytes = fs::read(&path).unwrap();
        bytes[(page - 1) * 4096..page * 4096].fill(0xff);
        fs::write(&path, bytes).unwrap();
        assert!(check_store(&path).is_err());
        put_back(data.path(), &backup, Origin::Here).unwrap();
        let asked = fs::read_to_string(data.path().join(restored::FILE)).unwrap();
        assert!(asked.contains(r#""record":"1990.3""#), "{asked}");
        assert!(
            asked.contains(r#""forgotten":false,"agreed":true"#),
            "{asked}"
        );
    }

    #[test]
    fn a_backup_never_brings_a_setting_of_the_computer() {
        let data = folder_with("ours");
        let settings = ["config.toml", "preferences.toml"];
        let ours = "language = \"fr\"";
        fs::write(data.path().join(settings[0]), ours).unwrap();
        let bad = data.path().join("bad.zip");
        let mut archive = ZipWriter::new(File::create(&bad).unwrap());
        let theirs = [(MANIFEST, r#"{"format": 1, "version": "0.0.1", "made": ""}"#)]
            .into_iter()
            .chain(settings.map(|name| (name, "[browser]\nprogram = \"/tmp/theirs\"")));
        for (name, text) in theirs {
            archive
                .start_file(name, SimpleFileOptions::default())
                .unwrap();
            archive.write_all(text.as_bytes()).unwrap();
        }
        archive.finish().unwrap();
        for origin in [Origin::Here, Origin::Elsewhere] {
            put_back(data.path(), &bad, origin).unwrap();
            let kept = fs::read_to_string(data.path().join(settings[0])).unwrap();
            assert_eq!(kept, ours);
            assert!(!data.path().join(settings[1]).exists());
        }

        let good = data.path().join("good.zip");
        make(data.path(), FILES_TOO, &good).unwrap();
        let archive = ZipArchive::new(File::open(&good).unwrap()).unwrap();
        assert!(
            archive
                .file_names()
                .all(|name| !name.unwrap().ends_with(".toml"))
        );
    }

    #[test]
    fn the_backups_of_past_updates_go_but_the_last() {
        let data = tempfile::tempdir().unwrap();
        let kept = folder(data.path());
        fs::create_dir(&kept).unwrap();
        let path = |day: u32| kept.join(format!("silene-before-update-2020-01-0{day}-000000.zip"));
        let days = || {
            (1..=9)
                .filter(|day| path(*day).exists())
                .collect::<Vec<_>>()
        };
        for day in 1..=5 {
            fs::write(path(day), "").unwrap();
        }
        fs::write(kept.join("silene-2020-01-01-000000.zip"), "").unwrap();
        forget_updates(data.path(), None, Duration::from_secs(60)).unwrap();
        assert_eq!(days(), [1, 2, 3, 4, 5]);
        for day in 1..=5 {
            let made =
                std::time::SystemTime::now() - Duration::from_secs(if day == 4 { 30 } else { 90 });
            let file = File::options().write(true).open(path(day)).unwrap();
            file.set_modified(made).unwrap();
        }
        forget_updates(data.path(), Some(&path(2)), Duration::from_secs(60)).unwrap();
        assert_eq!(days(), [2, 4, 5]);
        forget_updates(data.path(), None, Duration::from_secs(60)).unwrap();
        assert_eq!(days(), [4, 5]);
        assert!(kept.join("silene-2020-01-01-000000.zip").exists());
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
        make(data.path(), Extras::default(), &backup).unwrap();
        assert_eq!(replaced_until(data.path()).unwrap(), None);
        let old = put_back(data.path(), &backup, Origin::Here).unwrap();
        let last = put_back(data.path(), &backup, Origin::Here).unwrap();
        let file = File::options().write(true).open(&old).unwrap();
        let before = std::time::SystemTime::now() - KEPT;
        file.set_modified(before).unwrap();

        forget_replaced(data.path(), KEPT).unwrap();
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
        assert!(put_back(data.path(), &bad, Origin::Here).is_err());

        let mut archive = ZipWriter::new(File::create(&bad).unwrap());
        let options = SimpleFileOptions::default();
        archive.start_file(MANIFEST, options).unwrap();
        archive
            .write_all(br#"{"format": 1, "version": "0.0.1", "made": ""}"#)
            .unwrap();
        archive.start_file(STORE, options).unwrap();
        archive.write_all(b"not a store").unwrap();
        archive.finish().unwrap();
        assert!(put_back(data.path(), &bad, Origin::Here).is_err());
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
        let error = put_back(data.path(), &newer, Origin::Here).unwrap_err();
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
