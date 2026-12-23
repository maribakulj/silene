//! Where Silene keeps its files, and its settings.
//!
//! A setting is looked up in this order: command line, environment,
//! `config.toml` (written by a person), `preferences.toml` (written by the
//! page), default. Silene never writes `config.toml`.

use std::ffi::OsString;
use std::fs;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use silene_server::Network;

use crate::lang::Lang;
use crate::metrics::{self, Metrics};
use crate::{say, service};

/// "SILE" on a telephone keypad.
pub const PREFERRED_PORT: u16 = 7453;
/// Let's Encrypt.
const AUTHORITY: &str = "https://acme-v02.api.letsencrypt.org/directory";
const UPDATE_URL: &str =
    "https://github.com/maribakulj/silene-r/releases/latest/download/silene-update.json";
/// Where a person downloads Silene.
pub const DOWNLOADS: &str = "https://github.com/maribakulj/silene-r/releases";
/// Lines starting with "untrusted comment" aside, empty until the maintainer
/// has made the key: Silene then says that it cannot update itself.
const UPDATE_KEY: &str = include_str!("../../../packaging/update.pub");

/// Every key of `config.toml`; documented in `packaging/config.example.toml`.
const KEYS: [&str; 23] = [
    "address",
    "port",
    "public_url",
    "network",
    "language",
    "log",
    "log_days",
    "browser",
    "folders",
    "proxies",
    "metrics",
    "metrics_key",
    "metrics_key_file",
    "online.authority",
    "online.authority_root",
    "online.http_port",
    "online.https_port",
    "backup.daily",
    "backup.folder",
    "backup.keep",
    "update.daily",
    "update.url",
    "update.key",
];

/// The settings one source gives. Absent means "ask the next source".
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Layer {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<IpAddr>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub public_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub network: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<Lang>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub log: Option<LogLevel>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub log_days: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub browser: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proxies: Option<String>,
    #[serde(skip_serializing)]
    pub folders: Option<Vec<PathBuf>>,
    #[serde(skip_serializing)]
    pub metrics: Option<SocketAddr>,
    #[serde(skip_serializing)]
    pub metrics_key: Option<String>,
    #[serde(skip_serializing)]
    pub metrics_key_file: Option<PathBuf>,
    #[serde(skip_serializing)]
    pub online: OnlineLayer,
    #[serde(skip_serializing)]
    pub backup: BackupLayer,
    pub update: UpdateLayer,
}

/// Never chosen on a page: only `config.toml` and the environment give these.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct OnlineLayer {
    pub authority: Option<String>,
    pub authority_root: Option<PathBuf>,
    pub http_port: Option<u16>,
    pub https_port: Option<u16>,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct BackupLayer {
    pub daily: Option<bool>,
    pub folder: Option<PathBuf>,
    pub keep: Option<usize>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateLayer {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub daily: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Error,
    Warn,
    Info,
    Debug,
}

impl Layer {
    fn over(self, below: Self) -> Self {
        Self {
            address: self.address.or(below.address),
            port: self.port.or(below.port),
            public_url: self.public_url.or(below.public_url),
            network: self.network.or(below.network),
            language: self.language.or(below.language),
            log: self.log.or(below.log),
            log_days: self.log_days.or(below.log_days),
            browser: self.browser.or(below.browser),
            proxies: self.proxies.or(below.proxies),
            folders: self.folders.or(below.folders),
            metrics: self.metrics.or(below.metrics),
            metrics_key: self.metrics_key.or(below.metrics_key),
            metrics_key_file: self.metrics_key_file.or(below.metrics_key_file),
            online: OnlineLayer {
                authority: self.online.authority.or(below.online.authority),
                authority_root: self.online.authority_root.or(below.online.authority_root),
                http_port: self.online.http_port.or(below.online.http_port),
                https_port: self.online.https_port.or(below.online.https_port),
            },
            backup: BackupLayer {
                daily: self.backup.daily.or(below.backup.daily),
                folder: self.backup.folder.or(below.backup.folder),
                keep: self.backup.keep.or(below.backup.keep),
            },
            update: UpdateLayer {
                daily: self.update.daily.or(below.update.daily),
                url: self.update.url.or(below.update.url),
                key: self.update.key.or(below.update.key),
            },
        }
    }

    /// `SILENE_PORT`, `SILENE_UPDATE_URL`… one variable for each key.
    fn from_env() -> Result<Self> {
        let mut table = toml::Table::new();
        for key in KEYS {
            let name = format!("SILENE_{}", key.to_uppercase().replace('.', "_"));
            let Ok(text) = std::env::var(&name) else {
                continue;
            };
            let value = match key {
                "port" | "online.http_port" | "online.https_port" | "backup.keep" => {
                    toml::Value::Integer(text.parse().with_context(|| name.clone())?)
                }
                "update.daily" | "backup.daily" | "network" => {
                    toml::Value::Boolean(text.parse().with_context(|| name.clone())?)
                }
                // As in PATH: a colon between them, or a semicolon on Windows.
                "folders" => std::env::split_paths(&text)
                    .map(|folder| folder.to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .into(),
                _ => toml::Value::String(text),
            };
            match key.split_once('.') {
                None => table.insert(key.into(), value),
                Some((section, key)) => table
                    .entry(section)
                    .or_insert_with(|| toml::Table::new().into())
                    .as_table_mut()
                    .and_then(|section| section.insert(key.into(), value)),
            };
        }
        table.try_into().context("SILENE_*")
    }

    /// A key Silene does not know is an error: a typing mistake must not
    /// silently leave the default in place.
    fn from_config(text: &str) -> Result<Self> {
        let table: toml::Table = text.parse()?;
        for (key, value) in &table {
            let names = match value {
                toml::Value::Table(section) => {
                    section.keys().map(|sub| format!("{key}.{sub}")).collect()
                }
                _ => vec![key.clone()],
            };
            if let Some(name) = names.iter().find(|name| !KEYS.contains(&name.as_str())) {
                bail!(say!("réglage inconnu : {name}", "unknown setting: {name}"));
            }
        }
        Ok(table.try_into()?)
    }
}

/// The options common to every command.
#[derive(Debug, Default, Clone)]
pub struct Options {
    pub data: Option<PathBuf>,
    pub config: Option<PathBuf>,
    pub address: Option<IpAddr>,
    pub port: Option<u16>,
}

#[derive(Debug, Clone)]
pub struct Settings {
    pub data: PathBuf,
    /// The file a person wrote, if there is one.
    pub config: Option<PathBuf>,
    pub address: IpAddr,
    /// `None`: the preferred port, or any free one.
    pub port: Option<u16>,
    pub public_url: Option<String>,
    /// The desktop also shows the public pages to its network.
    pub network: bool,
    pub language: Lang,
    pub log: LogLevel,
    pub log_days: u32,
    pub browser: Option<PathBuf>,
    /// Those whose word is taken for the address of a visitor.
    pub proxies: Vec<Network>,
    /// On a server, the only folders the page may offer to read.
    pub folders: Vec<PathBuf>,
    /// On a server only.
    pub metrics: Option<Metrics>,
    pub online: OnlineSettings,
    /// `None`: every day on a server, never on a personal computer.
    pub backup_daily: Option<bool>,
    pub backup_folder: Option<PathBuf>,
    pub backup_keep: usize,
    pub update_daily: bool,
    pub update_url: String,
    pub update_key: Option<String>,
}

/// How the public address is served, when Silene serves it itself.
#[derive(Debug, Clone)]
pub struct OnlineSettings {
    pub authority: String,
    /// Trusted for the authority alone, when it is the institution's.
    pub authority_root: Option<PathBuf>,
    pub http_port: u16,
    pub https_port: u16,
}

impl OnlineSettings {
    fn from(layer: OnlineLayer) -> Self {
        Self {
            authority: layer.authority.unwrap_or_else(|| AUTHORITY.into()),
            authority_root: layer.authority_root,
            http_port: layer.http_port.unwrap_or(80),
            https_port: layer.https_port.unwrap_or(443),
        }
    }

    pub fn is_public_authority(&self) -> bool {
        self.authority == AUTHORITY
    }
}

fn absolute(folders: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    if let Some(folder) = folders.iter().find(|folder| !folder.is_absolute()) {
        let folder = folder.display();
        bail!(say!(
            "folders : écrivez le chemin entier de {folder}",
            "folders: write the whole path of {folder}"
        ));
    }
    Ok(folders)
}

fn networks(text: &str) -> Result<Vec<Network>> {
    text.split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(|part| {
            Network::parse(part)
                .with_context(|| say!("adresse inconnue : {part}", "unknown address: {part}"))
        })
        .collect()
}

impl Settings {
    pub fn load(options: &Options) -> Result<Self> {
        let data = match options
            .data
            .clone()
            .or_else(|| path_from_env("SILENE_DATA"))
        {
            Some(path) => path,
            None if service_exists() => service::DATA.into(),
            None => default_data_dir()?,
        };
        // The program started at login must find the same folder. Going through
        // the components drops a final separator.
        let data: PathBuf = std::path::absolute(&data)?.components().collect();
        let named = options
            .config
            .clone()
            .or_else(|| path_from_env("SILENE_CONFIG"))
            .or_else(|| {
                let written = PathBuf::from("/etc/silene/config.toml");
                (data == Path::new(service::DATA) && written.exists()).then_some(written)
            });
        let config = named.or_else(|| Some(data.join("config.toml")).filter(|path| path.exists()));
        let written = match &config {
            Some(path) => fs::read_to_string(path)
                .map_err(anyhow::Error::from)
                .and_then(|text| Layer::from_config(&text))
                .with_context(|| path.display().to_string())?,
            None => Layer::default(),
        };
        let chosen = Layer {
            address: options.address,
            port: options.port,
            ..Layer::default()
        };
        let all = chosen
            .over(Layer::from_env()?)
            .over(written)
            .over(preferences(&data));
        Ok(Self {
            config,
            address: all.address.unwrap_or(Ipv4Addr::LOCALHOST.into()),
            port: all.port,
            public_url: all.public_url,
            network: all.network.unwrap_or(false),
            language: all.language.unwrap_or_else(Lang::of_system),
            log: all.log.unwrap_or(LogLevel::Info),
            log_days: all.log_days.unwrap_or(14).max(1),
            browser: all.browser,
            proxies: networks(all.proxies.as_deref().unwrap_or("127.0.0.0/8, ::1"))
                .context("proxies")?,
            folders: absolute(all.folders.unwrap_or_default())?,
            metrics: match all.metrics {
                Some(address) => Some(Metrics {
                    address,
                    key: all
                        .metrics_key
                        .as_deref()
                        .map(metrics::digest)
                        .transpose()?,
                    key_file: all.metrics_key_file,
                }),
                None => None,
            },
            online: OnlineSettings::from(all.online),
            backup_daily: all.backup.daily,
            backup_folder: all.backup.folder,
            backup_keep: all.backup.keep.unwrap_or(7).max(1),
            update_daily: all.update.daily.unwrap_or(false),
            update_url: all.update.url.unwrap_or_else(|| UPDATE_URL.into()),
            update_key: all.update.key.or_else(|| {
                UPDATE_KEY
                    .lines()
                    .map(str::trim)
                    .find(|line| !line.is_empty() && !line.starts_with("untrusted comment"))
                    .map(Into::into)
            }),
            data,
        })
    }
}

pub fn preferences_path(data: &Path) -> PathBuf {
    data.join("preferences.toml")
}

/// What was chosen on the page, and nothing else: a program to run or a key to
/// trust only comes from the file that a person wrote. Lenient, because the version before this one may have to read what this one wrote.
fn preferences(data: &Path) -> Layer {
    let written: Layer = fs::read_to_string(preferences_path(data))
        .ok()
        .and_then(|text| toml::from_str(&text).ok())
        .unwrap_or_default();
    let mut chosen = Layer {
        language: written.language,
        network: written.network,
        log_days: written.log_days,
        ..Layer::default()
    };
    chosen.update.daily = written.update.daily;
    chosen
}

pub fn save_preference(data: &Path, change: impl FnOnce(&mut Layer)) -> Result<()> {
    // Two at once would each forget the other.
    static ONE_BY_ONE: Mutex<()> = Mutex::new(());
    let _held = ONE_BY_ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut layer = preferences(data);
    change(&mut layer);
    write_whole(&preferences_path(data), toml::to_string(&layer)?.as_bytes())
}

/// Replaces a file in one step: a crash leaves the old one or the new one.
pub fn write_whole(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut beside = path.as_os_str().to_owned();
    beside.push(".new");
    fs::write(&beside, bytes)?;
    fs::rename(&beside, path)?;
    Ok(())
}

fn path_from_env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// An administrator who types `sudo silene open` means the service.
fn service_exists() -> bool {
    service::is_ours_to_run() || (is_root() && Path::new(service::DATA).exists())
}

/// On Linux, where Silene can be a service of the system.
pub fn is_root() -> bool {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        fs::metadata("/proc/self").is_ok_and(|me| me.uid() == 0)
    }
    #[cfg(not(target_os = "linux"))]
    false
}

fn default_data_dir() -> Result<PathBuf> {
    let set = |name: &str| -> Option<OsString> {
        std::env::var_os(name).filter(|value| Path::new(value).is_absolute())
    };
    let found = if cfg!(windows) {
        set("LOCALAPPDATA").map(|base| PathBuf::from(base).join("Silene"))
    } else if cfg!(target_os = "macos") {
        set("HOME").map(|home| PathBuf::from(home).join("Library/Application Support/Silene"))
    } else {
        set("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| set("HOME").map(|home| PathBuf::from(home).join(".local/share")))
            .map(|base| base.join("silene"))
    };
    found.with_context(|| {
        say!(
            "Aucun dossier personnel sur ce compte : indiquez le dossier des données avec --data.",
            "This account has no home folder: name the data folder with --data."
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_example_file_documents_every_key_and_no_other() {
        let example = include_str!("../../../packaging/config.example.toml");
        let active: String = example
            .lines()
            .map(|line| line.strip_prefix("#: ").unwrap_or(line))
            .collect::<Vec<_>>()
            .join("\n");
        let table: toml::Table = active.parse().unwrap();
        let mut names = Vec::new();
        for (key, value) in &table {
            match value {
                toml::Value::Table(section) => {
                    names.extend(section.keys().map(|sub| format!("{key}.{sub}")));
                }
                _ => names.push(key.clone()),
            }
        }
        names.sort();
        let mut keys = KEYS.map(String::from).to_vec();
        keys.sort();
        assert_eq!(names, keys);
        Layer::from_config(&active).unwrap();
        // Shipped as it is, it changes nothing.
        assert!(example.parse::<toml::Table>().unwrap().is_empty());
    }

    #[test]
    fn a_mistyped_key_is_refused() {
        assert!(Layer::from_config("prot = 80").is_err());
        assert!(Layer::from_config("[update]\ndayly = true").is_err());
        assert!(Layer::from_config("address = \"somewhere\"").is_err());
    }

    #[test]
    fn a_folder_is_named_by_its_whole_path() {
        assert!(absolute(vec!["export".into()]).is_err());
        let whole = std::env::temp_dir();
        assert_eq!(absolute(vec![whole.clone()]).unwrap(), [whole]);
    }

    #[test]
    fn the_first_source_that_answers_wins() {
        let line = Layer {
            port: Some(1),
            ..Layer::default()
        };
        let file = Layer::from_config("port = 2\nlanguage = \"fr\"").unwrap();
        let all = line.over(file);
        assert_eq!((all.port, all.language), (Some(1), Some(Lang::Fr)));
    }

    #[test]
    fn two_preferences_saved_at_once_are_both_kept() {
        let data = tempfile::tempdir().unwrap();
        for days in 1..100 {
            let together = std::sync::Barrier::new(2);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    together.wait();
                    save_preference(data.path(), |layer| layer.log_days = Some(days)).unwrap();
                });
                together.wait();
                save_preference(data.path(), |layer| layer.network = Some(days % 2 == 0)).unwrap();
            });
            let kept = preferences(data.path());
            assert_eq!(
                (kept.log_days, kept.network),
                (Some(days), Some(days % 2 == 0))
            );
        }
    }

    #[test]
    fn a_preference_survives_and_an_unknown_one_does_not_stop_silene() {
        let data = tempfile::tempdir().unwrap();
        fs::write(
            preferences_path(data.path()),
            "language = \"fr\"\nfuture = 3",
        )
        .unwrap();
        save_preference(data.path(), |layer| layer.update.daily = Some(true)).unwrap();
        let kept = preferences(data.path());
        assert_eq!(
            (kept.language, kept.update.daily),
            (Some(Lang::Fr), Some(true))
        );
    }

    #[test]
    fn preferences_say_nothing_the_page_does_not_offer() {
        let data = tempfile::tempdir().unwrap();
        let text = "language = \"en\"\nbrowser = \"/tmp/theirs\"\naddress = \"0.0.0.0\"\n\
                    [update]\ndaily = true\nurl = \"https://theirs.example/\"\nkey = \"theirs\"\n";
        fs::write(preferences_path(data.path()), text).unwrap();
        let layer = preferences(data.path());
        assert_eq!(layer.language, Some(Lang::En));
        assert_eq!(layer.update.daily, Some(true));
        assert!(layer.browser.is_none() && layer.address.is_none());
        assert!(layer.update.url.is_none() && layer.update.key.is_none());
    }
}
