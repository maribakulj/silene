//! What the public side is told, and what it counts.

use crate::{
    Format, default_formats,
    guard::{Buckets, Who},
    usage::Usage,
};
use sha2::{Digest, Sha256};
use silene_formats::Site;
use silene_sources::direct::Direct;
use silene_store::Store;
use std::{
    collections::BTreeMap,
    net::IpAddr,
    sync::{
        Arc, Mutex, PoisonError, RwLock,
        atomic::{AtomicBool, AtomicU64, AtomicUsize},
    },
};
use tokio::sync::Semaphore;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    French,
    English,
}

impl Language {
    pub fn code(self) -> &'static str {
        match self {
            Self::French => "fr",
            Self::English => "en",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        match code.split(['-', '_']).next()?.to_ascii_lowercase().as_str() {
            "fr" => Some(Self::French),
            "en" => Some(Self::English),
            _ => None,
        }
    }
}

/// Who may read what is published.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Access {
    /// Everybody. A key only raises the quota.
    #[default]
    Everyone,
    /// Holders of a key, on every route.
    KeysOnly,
}

/// A partner's key. Only its digest is kept: see [`hash_key`].
#[derive(Debug, Clone)]
pub struct ApiKey {
    /// Shown in the operator's figures, never to the public.
    pub name: String,
    pub hash: String,
    pub per_minute: u32,
}

/// The digest a key is recognised by. Keys are long and random, so a plain
/// SHA-256 is enough: there is nothing to guess.
pub fn hash_key(key: &str) -> String {
    Sha256::digest(key.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// An address or a range of them (`10.0.0.0/8`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Network {
    address: IpAddr,
    bits: u8,
}

impl Network {
    pub fn parse(text: &str) -> Option<Self> {
        let (address, bits) = match text.split_once('/') {
            Some((a, b)) => (a, Some(b.parse::<u8>().ok()?)),
            None => (text, None),
        };
        let address: IpAddr = address.trim().parse().ok()?;
        let most = if address.is_ipv4() { 32 } else { 128 };
        let bits = bits.unwrap_or(most);
        (bits <= most).then_some(Self { address, bits })
    }

    pub fn contains(&self, other: IpAddr) -> bool {
        let shift = |width: u8| u32::from(width - self.bits);
        match (self.address, other.to_canonical()) {
            (IpAddr::V4(a), IpAddr::V4(b)) => {
                let s = shift(32);
                a.to_bits().checked_shr(s) == b.to_bits().checked_shr(s)
            }
            (IpAddr::V6(a), IpAddr::V6(b)) => {
                let s = shift(128);
                a.to_bits().checked_shr(s) == b.to_bits().checked_shr(s)
            }
            _ => false,
        }
    }
}

/// What is served, but not as it should be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Warning {
    /// OAI-PMH must say whom to write to, and no usable address was given:
    /// harvesters read one that leads nowhere.
    NoContact,
}

/// Everything an operator can set on the public side.
#[derive(Clone)]
pub struct Settings {
    pub site: Site,
    /// Of the consultation page, when the visitor asks for none.
    pub language: Language,
    /// Whether visitors may search the catalogue in a page. Without it, a
    /// record keeps a page of its own: portals lead to it.
    pub search_page: bool,
    /// The address OAI-PMH must give to harvesters.
    pub contact: Option<String>,
    /// How each source is named to the public, by key.
    pub sources: BTreeMap<String, String>,
    /// The names of this computer, answered to as they are and with `.local`.
    /// So are its addresses, `localhost` and the name in `site.base_url`;
    /// under any other, which a hostile page may have led here, nothing is
    /// said.
    pub hosts: Vec<String>,
    /// Whether the pages of other sites may read the API: once the catalogue
    /// is on the Internet, not on a computer or a network of the institution.
    pub open_to_sites: bool,
    /// The proxies whose `X-Forwarded-For` is believed.
    pub trusted_proxies: Vec<Network>,
    pub access: Access,
    pub keys: Vec<ApiKey>,
    /// Requests a minute for one address without a key; 0 for no limit.
    pub per_minute: u32,
    /// Digest ([`hash_key`]) of the key [`crate::metrics_router`] asks for;
    /// without one, it gives nothing.
    pub metrics_key: Option<String>,
    pub formats: Vec<Format>,
    /// The sources asked at each visit, which the store does not hold.
    pub direct: Vec<Arc<Direct>>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            site: Site {
                base_url: "http://localhost:7453".to_owned(),
                name: "Silene".to_owned(),
            },
            language: Language::default(),
            search_page: false,
            contact: None,
            sources: BTreeMap::new(),
            hosts: Vec::new(),
            open_to_sites: false,
            trusted_proxies: Vec::new(),
            access: Access::default(),
            keys: Vec::new(),
            per_minute: 300,
            metrics_key: None,
            formats: default_formats(),
            direct: Vec::new(),
        }
    }
}

impl Settings {
    pub(crate) fn source_label<'a>(&'a self, key: &'a str) -> &'a str {
        self.sources.get(key).map_or(key, String::as_str)
    }

    /// Where the records of one value are: the search page, or the API.
    pub(crate) fn narrowed(&self, name: &str, value: &str) -> String {
        let path = if self.search_page { "/" } else { "/v1/search" };
        self.url(&crate::params::address(
            path,
            &[(name.to_owned(), value.to_owned())],
        ))
    }

    pub(crate) fn url(&self, path: &str) -> String {
        format!("{}{path}", self.site.base_url)
    }

    /// The contact, when it is an address OAI-PMH accepts.
    pub(crate) fn mailbox(&self) -> Option<&str> {
        let address = self.contact.as_deref()?.trim();
        let (name, domain) = address.split_once('@')?;
        let sound = !name.is_empty()
            && domain.split('.').all(|part| !part.is_empty())
            && domain.contains('.')
            && !domain.contains('@')
            && !address.contains(|c: char| c.is_whitespace() || c.is_control());
        sound.then_some(address)
    }

    /// What the operator should put right.
    pub fn warnings(&self) -> Vec<Warning> {
        let harvested = self.formats.iter().any(|f| f.oai.is_some());
        let mut out = Vec::new();
        if harvested && self.mailbox().is_none() {
            out.push(Warning::NoContact);
        }
        out
    }
}

/// Requests answered at once by the store; the others wait a little.
const WORKERS: usize = 16;

/// The public side, shared by every request.
#[derive(Clone)]
pub struct AppState(pub(crate) Arc<Inner>);

pub(crate) struct Inner {
    pub store: Store,
    settings: RwLock<Arc<Settings>>,
    published: AtomicBool,
    /// How many are taking something away that the store still shows.
    shut: AtomicUsize,
    /// Rises each time something is withdrawn: an answer begun before then is
    /// not given after.
    withdrawals: AtomicU64,
    pub workers: Arc<Semaphore>,
    pub buckets: Mutex<Buckets>,
    /// Who takes each download under way.
    pub downloads: Mutex<Vec<Who>>,
    pub usage: Mutex<Usage>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        let usage = self.usage.get_mut().unwrap_or_else(PoisonError::into_inner);
        usage.keep(&self.store);
    }
}

impl AppState {
    /// The publication is open or closed as the store remembers it.
    pub fn new(store: Store, settings: Settings) -> silene_store::Result<Self> {
        let published = store.serving()?;
        let usage = Mutex::new(Usage::load(&store)?);
        let state = Self(Arc::new(Inner {
            store,
            settings: RwLock::default(),
            published: AtomicBool::new(published),
            shut: AtomicUsize::new(0),
            withdrawals: AtomicU64::new(0),
            workers: Arc::new(Semaphore::new(WORKERS)),
            buckets: Mutex::default(),
            downloads: Mutex::default(),
            usage,
        }));
        state.set_settings(settings);
        Ok(state)
    }

    pub fn store(&self) -> &Store {
        &self.0.store
    }

    pub fn settings(&self) -> Arc<Settings> {
        self.0
            .settings
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Takes effect at the next request.
    pub fn set_settings(&self, mut settings: Settings) {
        let base = settings.site.base_url.trim_end_matches('/').len();
        settings.site.base_url.truncate(base);
        *self
            .0
            .settings
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Arc::new(settings);
    }

    pub fn published(&self) -> bool {
        self.0.published.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Answers nobody until it is dropped, without a word to the store: it is
    /// not a closed catalogue, only a busy one.
    pub(crate) fn shut(&self) -> Shut<'_> {
        let shut = &self.0.shut;
        shut.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.cut();
        Shut(shut)
    }

    pub(crate) fn is_shut(&self) -> bool {
        self.0.shut.load(std::sync::atomic::Ordering::SeqCst) > 0
    }

    /// Ends every answer under way: it may hold what was just withdrawn.
    pub(crate) fn cut(&self) {
        self.0
            .withdrawals
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    pub(crate) fn withdrawals(&self) -> u64 {
        let own = self.0.withdrawals.load(std::sync::atomic::Ordering::SeqCst);
        own + self.0.store.withdrawals()
    }

    /// Opens or closes the publication. Closed, every public route answers 503.
    /// Blocks on the store.
    pub fn set_published(&self, open: bool) -> silene_store::Result<()> {
        let set = |v| {
            self.0
                .published
                .store(v, std::sync::atomic::Ordering::SeqCst);
        };
        // Closing comes first, opening last: nothing is served that the store
        // does not count as served.
        if !open {
            set(false);
            self.cut();
        }
        self.0.store.set_serving(open)?;
        set(open);
        Ok(())
    }
}

pub(crate) struct Shut<'a>(&'a AtomicUsize);

impl Drop for Shut<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn networks() {
        let n = |t: &str| Network::parse(t).expect("valid");
        let ip = |t: &str| t.parse::<IpAddr>().expect("valid");
        assert!(n("10.0.0.0/8").contains(ip("10.2.3.4")));
        assert!(!n("10.0.0.0/8").contains(ip("11.0.0.1")));
        assert!(n("10.0.0.1").contains(ip("::ffff:10.0.0.1")));
        assert!(n("0.0.0.0/0").contains(ip("1.2.3.4")));
        assert!(n("2001:db8::/32").contains(ip("2001:db8:1::1")));
        assert!(!n("::1").contains(ip("127.0.0.1")));
        for bad in ["", "10.0.0.0/33", "x", "1.2.3.4/"] {
            assert_eq!(Network::parse(bad), None);
        }
    }
}
