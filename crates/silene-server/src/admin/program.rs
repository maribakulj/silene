//! What the administration asks of the program that carries it. The program
//! implements it; tests use a small stand-in.

use crate::Language;
use serde::{Deserialize, Serialize};
use std::{fs::File, path::Path, path::PathBuf};

/// The error is already in the words of the person: the page shows it as is.
pub type Said<T> = Result<T, String>;

/// Who can open the public pages.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reach {
    #[default]
    Computer,
    /// The network this computer is on. The private pages stay on it alone.
    Network,
    /// At a public address the operator gave.
    Internet,
}

#[derive(Debug, Clone, Default)]
pub struct About {
    pub version: String,
    pub data: PathBuf,
    /// Started by a person on their own computer, not a service on a server.
    pub desktop: bool,
    /// Its icon is visible near the clock.
    pub icon: bool,
    pub at_login: bool,
    pub reach: Reach,
    /// The address of the public pages, without a final slash.
    pub public_url: String,
}

#[derive(Debug, Clone, Default)]
pub struct News {
    pub state: NewsState,
    pub version: Option<String>,
    pub notes: Option<String>,
    pub page: Option<String>,
    /// Where new versions are looked for.
    pub host: Option<String>,
    pub daily: bool,
    /// The Microsoft Store installs them by itself.
    pub store: bool,
    /// The version Silene can go back to.
    pub previous: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NewsState {
    #[default]
    Unknown,
    Latest,
    Available,
    /// There is one, that this installation cannot put in place itself.
    Elsewhere,
    Downloading,
    Failed,
}

/// Everything here may block.
pub trait Program: Send + Sync + 'static {
    fn about(&self) -> About;
    fn set_language(&self, language: Language) -> Said<()>;
    /// Opens the public pages to the network, or closes them to it.
    fn set_reach(&self, reach: Reach) -> Said<()>;
    fn set_at_login(&self, wanted: bool) -> Said<()>;

    fn news(&self) -> News;
    fn look_for_update(&self);
    /// Returns at once: `news` tells what follows.
    fn install_update(&self);
    fn undo_update(&self);
    fn set_update_daily(&self, daily: bool) -> Said<()>;

    /// A backup, and the name to give it. The pictures Silene made can be made
    /// again: they are left out unless asked for.
    fn backup(&self, pictures: bool) -> Said<(String, File)>;
    /// Checks the backup, then stops Silene to put it in place.
    fn restore(&self, from: &Path) -> Said<()>;
    fn quit(&self);
    /// Stops Silene and erases everything it keeps.
    fn erase(&self);

    /// The last lines of the log.
    fn log(&self) -> String;
}
