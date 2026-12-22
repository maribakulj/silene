//! What the administration asks of the program that carries it. The program
//! implements it; tests use a small stand-in.

use crate::Language;
use axum::http::HeaderMap;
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
    /// On a server, the only folders it may read, named in its settings.
    pub folders: Vec<PathBuf>,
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
    /// This copy has no key to know them by: they are downloaded from `page`.
    ByHand,
}

/// One that keeps its access to a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Browser {
    pub id: String,
    /// Given by the person; may be empty.
    pub name: String,
    /// In seconds since 1970.
    pub used: i64,
    /// The one that asks.
    pub here: bool,
}

/// One thing learned about a public address before, or while, it is obtained.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    /// Stable, for tests and for whoever helps: `name_elsewhere`, `port_80_busy`.
    pub code: String,
    /// The address cannot work until this is solved.
    pub blocks: bool,
    /// What is seen, then what to do, in the words of the person.
    pub text: String,
    pub remedy: String,
}

/// What a name on the Internet leads to, seen from this computer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DomainReport {
    /// As it will be used: without `https://`, in lower case.
    pub domain: String,
    pub addresses: Vec<std::net::IpAddr>,
    pub findings: Vec<Finding>,
}

impl DomainReport {
    pub fn is_ready(&self) -> bool {
        !self.findings.iter().any(|finding| finding.blocks)
    }
}

/// Who gives the certificate, and what one agrees to by asking for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Authority {
    /// "Let's Encrypt", or a host name.
    pub name: String,
    /// The address of its terms, to be shown before the agreement.
    pub terms: Option<String>,
}

/// The public address Silene serves by itself, with its certificate.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Online {
    pub state: OnlineState,
    pub domain: Option<String>,
    /// When the certificate ends, in seconds since 1970. Silene renews it long
    /// before, unless the institution gave its own.
    pub ends: Option<i64>,
    pub own_certificate: bool,
    /// Why the last attempt, or the last renewal, failed.
    pub trouble: Option<Finding>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnlineState {
    #[default]
    Off,
    /// The authority was asked, and has not answered yet.
    Asking,
    On,
}

/// What a backup leaves out unless someone asks for it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Extras {
    /// Those Silene made: a full reading makes them again.
    pub pictures: bool,
    /// Those people sent. They hold everything their software knows, insurance
    /// values and storage places included. Without them, what is published
    /// comes back, and the next change asks for the file again.
    pub files: bool,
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

    /// A backup, and the name to give it.
    fn backup(&self, extras: Extras) -> Said<(String, File)>;
    /// Checks the backup, then stops Silene to put it in place.
    fn restore(&self, from: &Path) -> Said<()>;
    /// Puts in place what was prepared on another computer, whatever its
    /// system: a backup made there, without the settings of that computer.
    /// Passwords are never in it: they must be typed again.
    fn import(&self, from: &Path) -> Said<()>;
    /// `restore` and `import` keep a copy of what they replace, which may hold
    /// the files people sent. When it will be erased, in seconds since 1970.
    fn replaced_until(&self) -> Option<i64>;
    /// Erases that copy at once.
    fn forget_replaced(&self) -> Said<()>;

    fn online(&self) -> Online;
    /// Looks where a name leads. Contacts that name, and nothing else.
    fn check_domain(&self, domain: &str) -> Said<DomainReport>;
    /// Asks the authority for its terms.
    fn authority(&self) -> Said<Authority>;
    /// Asks for a certificate and serves the name over HTTPS, then keeps the
    /// certificate valid. Refused unless `agreed` to the terms of the
    /// authority. Returns at once: `online` tells what follows.
    fn obtain(&self, domain: &str, contact: Option<&str>, agreed: bool) -> Said<()>;
    /// Serves the name with the certificate of the institution, in PEM.
    fn use_certificate(&self, domain: &str, chain: &[u8], key: &[u8]) -> Said<()>;
    /// Stops serving the public address, and forgets its certificate.
    fn go_offline(&self) -> Said<()>;
    /// An address that opens the private pages once, at the public address
    /// when there is one: the session does not follow from one to the other.
    fn way_in(&self) -> Said<String>;
    /// What to send to the IT department to have the name lead here.
    fn access_request(&self, domain: &str) -> String;

    /// The browsers that need no new code to come back. `None` where none can
    /// keep its access: on a personal computer, the icon opens the page.
    fn browsers(&self, _headers: &HeaderMap) -> Option<Vec<Browser>> {
        None
    }
    /// Lets the browser of this request come back, and returns its cookie.
    fn keep_browser(&self, _headers: &HeaderMap, _name: &str) -> Said<String> {
        Err(String::new())
    }
    /// Takes the access away from one of them, or from everyone: those who
    /// came in with a code too.
    fn forget_browsers(&self, _id: Option<&str>) -> Said<()> {
        Ok(())
    }

    fn quit(&self);
    /// Stops Silene and erases everything it keeps.
    fn erase(&self);

    /// The last lines of the log.
    fn log(&self) -> String;
    /// The last errors of the log, newest first: when, in seconds since 1970,
    /// and what.
    fn last_errors(&self, _most: usize) -> Vec<(i64, String)> {
        Vec::new()
    }
    /// How many days of log are kept.
    fn log_days(&self) -> u32 {
        14
    }
    /// Erases at once those that are older.
    fn set_log_days(&self, _days: u32) -> Said<()> {
        Ok(())
    }
    /// The bytes that Silene can still write where its data are, if known.
    fn free_space(&self) -> Option<u64> {
        None
    }
}
