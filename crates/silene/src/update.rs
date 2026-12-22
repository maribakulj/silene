//! New versions: looked for only with the person's agreement, believed only
//! when signed, installed only when asked, and reversible.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use minisign_verify::{PublicKey, Signature};
use reqwest::Url;
use reqwest::blocking::Client;
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::access::hex;
use crate::backup::Origin;
use crate::config::{DOWNLOADS, Settings, preferences_path, write_whole};
use crate::install::Install;
use crate::instance::create_private_dir;
use crate::{VERSION, backup, say};

const LARGEST_MANIFEST: u64 = 64 * 1024;
const LARGEST_FILE: u64 = 512 * 1024 * 1024;

/// What the signed manifest says about the latest version.
#[derive(Debug, Clone, Deserialize)]
pub struct Release {
    pub version: Version,
    /// Where a person can read about it and download it.
    pub page: String,
    #[serde(default)]
    pub notes: Notes,
    files: BTreeMap<String, Asset>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Notes {
    pub fr: String,
    pub en: String,
}

#[derive(Debug, Clone, Deserialize)]
struct Asset {
    url: String,
    sha256: String,
    size: u64,
}

/// Asks the configured address, and nobody else. `None`: nothing newer.
pub fn check(settings: &Settings) -> Result<Option<Release>> {
    let Some(key) = &settings.update_key else {
        bail!(say!(
            "Cette copie de Silene ne sait pas chercher de nouvelles versions : téléchargez-les vous-même, sur {DOWNLOADS}",
            "This copy of Silene cannot look for new versions: download them yourself, at {DOWNLOADS}"
        ));
    };
    let key = PublicKey::from_base64(key).context("update.key")?;
    let client = client()?;
    let manifest = fetch(&client, &settings.update_url, LARGEST_MANIFEST)?;
    let signature = fetch(
        &client,
        &format!("{}.minisig", settings.update_url),
        LARGEST_MANIFEST,
    )?;
    let release = read_manifest(&key, &manifest, &signature)?;
    Ok(Some(release).filter(|release| release.version > current()))
}

fn current() -> Version {
    Version::parse(VERSION).unwrap_or(Version::new(0, 0, 0))
}

fn read_manifest(key: &PublicKey, manifest: &[u8], signature: &[u8]) -> Result<Release> {
    let refused = || {
        say!(
            "La réponse n'est pas signée par Silene : elle est ignorée.",
            "The answer is not signed by Silene: it is ignored."
        )
    };
    let signature = std::str::from_utf8(signature)
        .ok()
        .and_then(|text| Signature::decode(text).ok())
        .with_context(refused)?;
    key.verify(manifest, &signature, false)
        .with_context(refused)?;
    let release: Release = serde_json::from_slice(manifest)?;
    allowed(&release.page.parse()?)?;
    Ok(release)
}

/// HTTPS, except on this very computer.
fn allowed(url: &Url) -> Result<()> {
    let local = matches!(url.host_str(), Some("127.0.0.1" | "[::1]"));
    ensure!(
        url.scheme() == "https" || (url.scheme() == "http" && local),
        say!(
            "Adresse refusée, elle n'est pas en HTTPS : {url}",
            "Address refused, it is not HTTPS: {url}"
        )
    );
    Ok(())
}

fn client() -> Result<Client> {
    let same_rule = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() > 5 || allowed(attempt.url()).is_err() {
            attempt.stop()
        } else {
            attempt.follow()
        }
    });
    Ok(Client::builder()
        .user_agent("Silene")
        .redirect(same_rule)
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(30 * 60))
        .build()?)
}

fn get(client: &Client, url: &str) -> Result<reqwest::blocking::Response> {
    let url: Url = url.parse()?;
    allowed(&url)?;
    let answer = client.get(url).send()?.error_for_status()?;
    ensure!(answer.status().is_success(), "HTTP {}", answer.status());
    Ok(answer)
}

fn fetch(client: &Client, url: &str, limit: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    get(client, url)?.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit, "{url}: too large");
    Ok(bytes)
}

fn folder(data: &Path) -> PathBuf {
    data.join("updates")
}

/// A verified file, ready to be installed once Silene has stopped.
#[derive(Debug, Clone)]
pub struct Ready {
    pub version: Version,
    file: PathBuf,
}

impl Release {
    pub fn installs_on(&self, install: &Install) -> bool {
        install
            .update_file()
            .is_some_and(|name| self.files.contains_key(name))
    }

    pub fn download(&self, data: &Path, install: &Install) -> Result<Ready> {
        check_replaceable(install)?;
        let asset = install
            .update_file()
            .and_then(|name| self.files.get(name))
            .with_context(|| {
                say!(
                    "Cette version n'existe pas pour ce système.",
                    "This version does not exist for this system."
                )
            })?;
        ensure!(asset.size <= LARGEST_FILE, "{}: too large", asset.url);
        create_private_dir(&folder(data))?;
        let store = fs::metadata(data.join(backup::STORE)).map_or(0, |about| about.len());
        check_room(fs4::available_space(data)?, store, asset.size)?;
        let extension = match install {
            Install::Windows(_) => "exe",
            Install::Mac(_) => "dmg",
            _ => "AppImage",
        };
        let file = folder(data).join(format!("silene-update.{extension}"));
        let mut answer = get(&client()?, &asset.url)?.take(asset.size + 1);
        let mut out = File::create(&file)?;
        let mut hash = Sha256::new();
        let mut buffer = vec![0; 64 * 1024];
        loop {
            let count = answer.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            hash.update(&buffer[..count]);
            out.write_all(&buffer[..count])?;
        }
        out.sync_all()?;
        drop(out);
        if hex(&hash.finalize()) != asset.sha256.to_lowercase() {
            fs::remove_file(&file).ok();
            bail!(say!(
                "Le fichier reçu n'est pas celui que Silene a publié : il est effacé.",
                "The file received is not the one Silene published: it is deleted."
            ));
        }
        Ok(Ready {
            version: self.version.clone(),
            file,
        })
    }
}

/// Said before anything is downloaded, and before Silene stops.
fn check_replaceable(install: &Install) -> Result<()> {
    let place = match install {
        Install::Windows(folder) => Some(folder.as_path()),
        Install::Mac(path) | Install::AppImage(path) => path.parent(),
        Install::Store | Install::System => None,
    };
    let probe = place.map(|place| place.join(".silene-update"));
    let writable =
        probe.is_some_and(|probe| File::create(&probe).is_ok() && fs::remove_file(&probe).is_ok());
    ensure!(
        writable,
        say!(
            "Silene ne peut pas se remplacer là où il est. Sur un Mac, glissez-le d'abord dans Applications.",
            "Silene cannot replace itself where it is. On a Mac, drag it to Applications first."
        )
    );
    Ok(())
}

/// The backup is a copy of the store, then an archive; the update is the file,
/// the former version put aside and the new one, about twice the file each.
fn check_room(free: u64, store: u64, file: u64) -> Result<()> {
    let needed = 2 * store + 5 * file;
    let (needed_mb, free_mb) = (needed.div_ceil(1_000_000), free / 1_000_000);
    ensure!(
        free >= needed,
        say!(
            "Il faut environ {needed_mb} Mo de libre sur le disque pour cette mise à jour, et il en reste {free_mb}. Rien n'a changé.",
            "This update needs about {needed_mb} MB of free disk space, and {free_mb} are left. Nothing has changed."
        )
    );
    Ok(())
}

/// The version an update replaced.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Previous {
    pub version: Version,
    /// The data as they were just before the update.
    backup: PathBuf,
}

pub fn previous(data: &Path) -> Option<Previous> {
    let text = fs::read(folder(data).join("previous.json")).ok()?;
    serde_json::from_slice(&text).ok()
}

/// Erases the backups of past updates that nobody will go back to.
pub fn forget_backups(data: &Path) -> Result<()> {
    let previous = previous(data).map(|previous| previous.backup);
    backup::forget_updates(data, previous.as_deref(), backup::KEPT)
}

/// The files that are the program.
fn program(install: &Install) -> Vec<PathBuf> {
    match install {
        Install::Windows(folder) => ["silene.exe", "silene-desktop.exe"]
            .map(|name| folder.join(name))
            .to_vec(),
        Install::Mac(path) | Install::AppImage(path) => vec![path.clone()],
        Install::Store | Install::System => Vec::new(),
    }
}

/// Silene must have stopped serving. Backs the data up, sets this version
/// aside, and puts the new one in its place. On Windows the installer does the
/// last step, once this process has ended, and starts the new version.
pub fn apply(settings: &Settings, install: &Install, ready: &Ready) -> Result<()> {
    let data = &settings.data;
    let backup = backup::before_update(data)?;

    let aside = folder(data).join("previous");
    fs::remove_file(folder(data).join("previous.json")).ok();
    fs::remove_dir_all(&aside).ok();
    create_private_dir(&aside)?;
    for path in program(install) {
        copy_program(&path, &aside.join(path.file_name().context("name")?))?;
    }
    // The next version may write settings that this one does not know.
    let chosen = preferences_path(data);
    if chosen.exists() {
        fs::copy(&chosen, aside.join("preferences.toml"))?;
    }
    let previous = Previous {
        version: current(),
        backup,
    };
    write_whole(
        &folder(data).join("previous.json"),
        &serde_json::to_vec(&previous)?,
    )?;

    match install {
        Install::Windows(_) => {
            Command::new(&ready.file)
                .args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/RELAUNCH"])
                .spawn()?;
        }
        Install::Mac(bundle) => {
            let volume = folder(data).join("volume");
            create_private_dir(&volume)?;
            run(Command::new("/usr/bin/hdiutil")
                .args([
                    "attach",
                    "-nobrowse",
                    "-readonly",
                    "-noautoopen",
                    "-mountpoint",
                ])
                .args([&volume, &ready.file]))?;
            let new = volume.join("Silene.app");
            let replaced = run(Command::new("/usr/bin/codesign")
                .args(["--verify", "--deep", "--strict"])
                .arg(&new))
            .and_then(|()| replace(&new, bundle));
            run(Command::new("/usr/bin/hdiutil").arg("detach").arg(&volume)).ok();
            replaced?;
        }
        Install::AppImage(image) => replace(&ready.file, image)?,
        Install::Store | Install::System => bail!("not ours to replace"),
    }
    Ok(())
}

/// Puts back the version and the data from before the last update. Silene
/// must have stopped serving.
pub fn roll_back(settings: &Settings, install: &Install) -> Result<Version> {
    let data = &settings.data;
    let previous = previous(data).with_context(|| {
        say!(
            "Aucune version précédente n'est gardée sur cet ordinateur.",
            "No previous version is kept on this computer."
        )
    })?;
    check_replaceable(install)?;
    backup::restore(data, backup::open(&previous.backup)?, Origin::Here, false)?;
    let aside = folder(data).join("previous");
    let chosen = preferences_path(data);
    remove(&chosen).ok();
    fs::rename(aside.join("preferences.toml"), &chosen).ok();
    for path in program(install) {
        replace(&aside.join(path.file_name().context("name")?), &path)?;
    }
    fs::remove_file(folder(data).join("previous.json"))?;
    fs::remove_dir_all(&aside).ok();
    Ok(previous.version)
}

/// Starts the program in place, new or old, on the same data.
pub fn relaunch(install: &Install, data: &Path) -> Result<()> {
    match install {
        Install::Mac(bundle) => run(Command::new("/usr/bin/open")
            .arg("-n")
            .arg(bundle)
            .arg("--args")
            .arg("--data")
            .arg(data)),
        _ => {
            Command::new(install.launcher()?)
                .arg("--data")
                .arg(data)
                .spawn()?;
            Ok(())
        }
    }
}

/// Removes what an update leaves behind once the new version has started.
pub fn tidy(data: &Path, install: &Install) {
    for extension in ["exe", "dmg", "AppImage"] {
        fs::remove_file(folder(data).join(format!("silene-update.{extension}"))).ok();
    }
    for path in program(install) {
        remove(&old(&path)).ok();
    }
}

fn old(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".old");
    name.into()
}

/// Copies beside the target first, so that the exchange is two renames. A
/// running program can be renamed on every system, not overwritten.
fn replace(new: &Path, target: &Path) -> Result<()> {
    let mut beside = target.as_os_str().to_owned();
    beside.push(".new");
    let beside = PathBuf::from(beside);
    remove(&beside).ok();
    copy_program(new, &beside)?;
    let old = old(target);
    remove(&old).ok();
    fs::rename(target, &old).with_context(|| target.display().to_string())?;
    if let Err(error) = fs::rename(&beside, target) {
        fs::rename(&old, target).ok();
        return Err(error.into());
    }
    remove(&old).ok();
    Ok(())
}

fn copy_program(from: &Path, to: &Path) -> Result<()> {
    if from.is_dir() {
        // Keeps the signature and the links of a bundle.
        return run(Command::new("/usr/bin/ditto").arg(from).arg(to));
    }
    fs::copy(from, to).with_context(|| from.display().to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(to, fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

fn remove(path: &Path) -> std::io::Result<()> {
    if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

fn run(command: &mut Command) -> Result<()> {
    let output = command.output()?;
    ensure!(
        output.status.success(),
        "{}: {}",
        command.get_program().display(),
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use minisign::{KeyAlgorithm, KeyPair};

    use super::*;

    fn signed(manifest: &str) -> (PublicKey, Vec<u8>) {
        let pair = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap();
        let signature = minisign::sign(None, &pair.sk, manifest.as_bytes(), None, None).unwrap();
        let key = PublicKey::from_base64(&pair.pk.to_base64()).unwrap();
        (key, signature.to_bytes())
    }

    const MANIFEST: &str = r#"{"version": "9.0.0", "page": "https://example.org", "files": {}}"#;

    #[test]
    fn only_a_signed_manifest_is_read() {
        let (key, signature) = signed(MANIFEST);
        let release = read_manifest(&key, MANIFEST.as_bytes(), &signature).unwrap();
        assert_eq!(release.version, Version::new(9, 0, 0));

        let changed = MANIFEST.replace("9.0.0", "9.0.1");
        assert!(read_manifest(&key, changed.as_bytes(), &signature).is_err());
        assert!(read_manifest(&key, MANIFEST.as_bytes(), b"").is_err());
        let (other_key, _) = signed(MANIFEST);
        assert!(read_manifest(&other_key, MANIFEST.as_bytes(), &signature).is_err());
    }

    #[test]
    fn plain_http_is_for_this_computer_only() {
        for (url, expected) in [
            ("https://example.org/a", true),
            ("http://127.0.0.1:80/a", true),
            ("http://example.org/a", false),
            ("http://127.0.0.1.example.org/a", false),
            ("file:///etc/passwd", false),
        ] {
            assert_eq!(allowed(&url.parse().unwrap()).is_ok(), expected, "{url}");
        }
    }

    #[test]
    fn an_update_without_room_is_refused_before_it_begins() {
        let mb = 1_000_000;
        assert!(check_room(450 * mb, 100 * mb, 50 * mb).is_ok());
        let said = check_room(449 * mb, 100 * mb, 50 * mb).unwrap_err();
        assert!(said.to_string().contains("450") && said.to_string().contains("449"));
    }

    #[test]
    fn a_file_takes_the_place_of_another() {
        let folder = tempfile::tempdir().unwrap();
        let (new, target) = (folder.path().join("new"), folder.path().join("target"));
        fs::write(&new, "2").unwrap();
        fs::write(&target, "1").unwrap();
        replace(&new, &target).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"2");
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 2);
    }
}
