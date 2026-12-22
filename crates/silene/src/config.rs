//! Where Silene keeps its files, and its settings.
//!
//! A setting is looked up in this order: command line, environment,
//! `config.toml` (written by a person), `preferences.toml` (written by the
//! page), default. Silene never writes `config.toml`.

use std::ffi::OsString;
use std::fs;
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::lang::Lang;
use crate::say;

/// "SILE" on a telephone keypad.
pub const PREFERRED_PORT: u16 = 7453;
const UPDATE_URL: &str =
    "https://github.com/maribakulj/silene-r/releases/latest/download/silene-update.json";
/// Lines starting with "untrusted comment" aside, empty until the maintainer
/// has made the key: Silene then says that it cannot update itself.
const UPDATE_KEY: &str = include_str!("../../../packaging/update.pub");

/// Every key of `config.toml`; documented in `packaging/config.example.toml`.
const KEYS: [&str; 10] = [
    "address",
    "port",
    "public_url",
    "network",
    "language",
    "log",
    "browser",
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
    pub browser: Option<PathBuf>,
    pub update: UpdateLayer,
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
            browser: self.browser.or(below.browser),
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
                "port" => toml::Value::Integer(text.parse().with_context(|| name.clone())?),
                "update.daily" | "network" => {
                    toml::Value::Boolean(text.parse().with_context(|| name.clone())?)
                }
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
    pub browser: Option<PathBuf>,
    pub update_daily: bool,
    pub update_url: String,
    pub update_key: Option<String>,
}

impl Settings {
    pub fn load(options: &Options) -> Result<Self> {
        let data = match options
            .data
            .clone()
            .or_else(|| path_from_env("SILENE_DATA"))
        {
            Some(path) => path,
            None => default_data_dir()?,
        };
        // The program started at login must find the same folder. Going through
        // the components drops a final separator.
        let data: PathBuf = std::path::absolute(&data)?.components().collect();
        let named = options
            .config
            .clone()
            .or_else(|| path_from_env("SILENE_CONFIG"));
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
            browser: all.browser,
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

fn preferences_path(data: &Path) -> PathBuf {
    data.join("preferences.toml")
}

/// What was chosen on the page. Lenient, because the version before this one
/// may have to read what this one wrote.
fn preferences(data: &Path) -> Layer {
    fs::read_to_string(preferences_path(data))
        .ok()
        .and_then(|text| toml::from_str(&text).ok())
        .unwrap_or_default()
}

pub fn save_preference(data: &Path, change: impl FnOnce(&mut Layer)) -> Result<()> {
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
}
