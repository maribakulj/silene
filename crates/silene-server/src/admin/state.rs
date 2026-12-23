//! What the administration remembers: what is published, what is being
//! prepared, and what the last readings gave. No value of a record is here.

use super::{
    draft::Account,
    links::Linking,
    looks::Looks,
    online::Checked,
    program::{Program, Reach},
    readings::{Hold, Readings},
    restored::{self, Before},
    secrets::{self, SecretFile},
    setup::safe_name,
};
use crate::{Access, ApiKey, AppState, Language, Settings, default_formats};
use serde::{Deserialize, Serialize};
use silene_formats::Site;
use silene_sources::{
    config::{Credential, Secrets as _, Source},
    http::Network,
    sync::Report,
};
use silene_store::Store;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
};

pub(super) const ADMIN: &str = "admin";
pub(super) const PREFS: &str = "prefs";
pub(super) const SOURCES: &str = "source";
const DRAFTS: &str = "draft";
const OUTCOMES: &str = "reading";
/// The proxy's address may hold a password: it is kept with the secrets.
const PROXY: &str = "network.proxy";

/// What was chosen once for everything.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub language: Option<String>,
    pub expert: bool,
    /// The operator wants the catalogue open to the public.
    pub open: bool,
    /// Sources whose stored records may hold what was just withdrawn: nothing
    /// is open until each was filtered or read again.
    pub held: BTreeMap<String, Hold>,
    /// Who can open the public pages was answered.
    pub reach_chosen: bool,
    pub site: SiteInfo,
    pub network: Network,
    /// The name of their free account at GeoNames.
    pub geonames: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SiteInfo {
    /// The institution, at the top of the public pages.
    pub name: String,
    pub contact: Option<String>,
    pub keys: Vec<Key>,
    pub keys_only: bool,
    /// Requests a minute without a key; 0 for no limit.
    pub per_minute: u32,
    /// Visitors may search the catalogue in a page.
    pub search_page: bool,
    /// Forms of the records that are not offered, by name.
    pub without: BTreeSet<String>,
}

impl Default for SiteInfo {
    fn default() -> Self {
        Self {
            name: String::new(),
            contact: None,
            keys: Vec::new(),
            keys_only: false,
            per_minute: 300,
            search_page: false,
            without: BTreeSet::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key {
    pub name: String,
    pub hash: String,
    pub per_minute: u32,
}

/// A source with what the pages say of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    pub source: Source,
    /// "Koha 23.11", "CSV".
    #[serde(default)]
    pub software: Option<String>,
    /// The file the person sent, by its own name.
    #[serde(default)]
    pub file: Option<String>,
    /// The account its software asks for: the account itself is elsewhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<Account>,
}

impl Kept {
    /// The name of the file, if it can only be in the folder of the source: a
    /// configuration or a backup may come from anyone.
    pub(super) fn own_file(&self) -> Option<&str> {
        let name = self.file.as_deref()?;
        (safe_name(name) == name).then_some(name)
    }
}

/// How a reading ended.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Outcome {
    pub ended: i64,
    pub report: Option<Report>,
    /// The name of the failure's code, and its technical detail.
    pub failure: Option<(String, String)>,
    /// The operator has answered it.
    pub settled: bool,
    /// When a reading last succeeded.
    pub succeeded: Option<i64>,
}

/// Shared by every private page, and by the readings.
#[derive(Clone)]
pub struct AdminState(pub(super) Arc<Inner>);

pub(super) struct Inner {
    pub public: AppState,
    pub program: Arc<dyn Program>,
    pub secrets: SecretFile,
    pub data: PathBuf,
    /// Proof that a form comes from one of our own pages.
    pub proof: String,
    folders: OnceLock<Option<Vec<PathBuf>>>,
    prefs: Mutex<Prefs>,
    pub looks: Looks,
    pub readings: Readings,
    pub linking: Linking,
    pub checked: Checked,
    pub before: Mutex<Option<Before>>,
    /// Held while the history is written.
    pub history: Mutex<()>,
}

impl AdminState {
    pub fn new(
        public: AppState,
        program: Arc<dyn Program>,
        data: &Path,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let store = public.store();
        let mut prefs: Prefs = store.state_get(ADMIN, PREFS)?.unwrap_or_default();
        let secrets = SecretFile::open(data.join(secrets::FILE))?;
        if let Some(Credential::Key { key, .. }) = secrets.get(PROXY, PROXY) {
            prefs.network.proxy = Some(key);
        }
        let admin = Self(Arc::new(Inner {
            program,
            secrets,
            data: data.to_owned(),
            proof: super::secret()?,
            folders: OnceLock::new(),
            prefs: Mutex::new(prefs),
            looks: Looks::default(),
            readings: Readings::default(),
            linking: Linking::default(),
            checked: Checked::default(),
            before: Mutex::new(restored::read(data)?),
            history: Mutex::new(()),
            public,
        }));
        admin.settle_files()?;
        admin.take_restored()?;
        admin.refresh()?;
        Ok(admin)
    }

    /// See [`silene_sources::profiles::Access::folders`]. Whoever holds the
    /// administration of a server must not read the machine.
    pub(super) fn folders(&self) -> Option<&[PathBuf]> {
        let folders = || {
            let about = self.0.program.about();
            let sent = self.0.data.join(super::UPLOADS);
            (!about.desktop).then(|| [vec![sent], about.folders].concat())
        };
        self.0.folders.get_or_init(folders).as_deref()
    }

    /// The files people sent are in this folder, even when what is here was
    /// prepared on another computer, where it had another name. Nothing else
    /// stays there: not what a stopped program was receiving, nor the file of
    /// a source that is gone.
    fn settle_files(&self) -> silene_store::Result<()> {
        let sources = self.sources()?;
        let drafts = self.drafts()?;
        let sent = std::fs::read_dir(self.0.data.join(super::UPLOADS));
        for entry in sent.into_iter().flatten().flatten() {
            let (path, name) = (entry.path(), entry.file_name());
            let name = name.to_string_lossy();
            let removed = if !path.is_dir() {
                std::fs::remove_file(&path)
            } else if sources.contains_key(&*name) || drafts.iter().any(|(k, _)| *k == name) {
                continue;
            } else {
                std::fs::remove_dir_all(&path)
            };
            if let Err(error) = removed {
                tracing::warn!(%error, "a file sent stays");
            }
        }
        for (key, mut kept) in sources {
            let Some(name) = kept.own_file() else {
                continue;
            };
            let place = self.uploads(&key).join(name);
            let place = place.to_string_lossy();
            if kept.source.connection.address != place {
                kept.source.connection.address = place.into_owned();
                self.set_source(&kept)?;
            }
        }
        Ok(())
    }

    pub fn store(&self) -> &Store {
        self.0.public.store()
    }

    pub(super) fn prefs(&self) -> Prefs {
        self.lock().clone()
    }

    fn lock(&self) -> MutexGuard<'_, Prefs> {
        self.0.prefs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn change(&self, change: impl FnOnce(&mut Prefs)) -> silene_store::Result<()> {
        {
            let mut prefs = self.lock();
            let mut next = prefs.clone();
            change(&mut next);
            let mut written = next.clone();
            written.network.proxy = None;
            self.store().state_set(ADMIN, PREFS, &written)?;
            *prefs = next;
        }
        self.refresh()
    }

    pub(super) fn set_network(&self, network: Network) -> Result<(), super::view::Trouble> {
        match &network.proxy {
            Some(proxy) => self.0.secrets.set(
                PROXY,
                PROXY,
                Credential::Key {
                    user: None,
                    key: proxy.clone(),
                },
            )?,
            None => self.0.secrets.forget(PROXY)?,
        }
        Ok(self.change(|p| p.network = network)?)
    }

    /// Puts what was chosen in force on the public side. To be called again when
    /// the public address changes.
    pub fn refresh(&self) -> silene_store::Result<()> {
        let prefs = self.prefs();
        let site = &prefs.site;
        let about = self.0.program.about();
        let mut formats = default_formats();
        formats.retain(|f| !site.without.contains(f.name));
        let sources = self.sources()?;
        let direct = self.direct(&sources);
        let kept = self.0.public.settings();
        self.0.public.set_settings(Settings {
            site: Site {
                base_url: about.public_url,
                name: if site.name.is_empty() {
                    "Silene".to_owned()
                } else {
                    site.name.clone()
                },
            },
            language: prefs
                .language
                .as_deref()
                .and_then(Language::from_code)
                .unwrap_or_default(),
            search_page: site.search_page,
            contact: site.contact.clone(),
            sources: sources
                .into_iter()
                .map(|(key, kept)| (key, kept.source.name))
                // Nobody was asked to name the only one.
                .filter(|(_, name)| !name.is_empty())
                .collect(),
            hosts: kept.hosts.clone(),
            open_to_sites: about.reach == Reach::Internet,
            metrics_key: kept.metrics_key.clone(),
            trusted_proxies: kept.trusted_proxies.clone(),
            access: if site.keys_only {
                Access::KeysOnly
            } else {
                Access::Everyone
            },
            keys: site
                .keys
                .iter()
                .map(|k| ApiKey {
                    name: k.name.clone(),
                    hash: k.hash.clone(),
                    per_minute: k.per_minute,
                })
                .collect(),
            per_minute: site.per_minute,
            formats,
            direct,
        });
        self.remember()?;
        self.settle()
    }

    /// Opens the public pages if the operator wants them open and nothing that
    /// was withdrawn could still show; closes them otherwise.
    pub(super) fn settle(&self) -> silene_store::Result<()> {
        let prefs = self.lock();
        let open = prefs.open
            && prefs.held.is_empty()
            && !self.waits_for_an_answer()
            && !self.is_all_silent()?;
        if self.0.public.published() != open {
            self.0.public.set_published(open)?;
        }
        Ok(())
    }

    /// What is in force, by key.
    pub(super) fn sources(&self) -> silene_store::Result<BTreeMap<String, Kept>> {
        let mut sources: BTreeMap<String, Kept> =
            self.store().state_list(SOURCES)?.into_iter().collect();
        for hidden in self.store().hidden()? {
            if let Some(kept) = sources.get_mut(&hidden.source) {
                kept.source.policy.hidden.insert(hidden.record);
            }
        }
        Ok(sources)
    }

    pub(super) fn source(&self, key: &str) -> silene_store::Result<Option<Kept>> {
        let mut found: Option<Kept> = self.store().state_get(SOURCES, key)?;
        if let Some(kept) = &mut found {
            kept.source.policy.hidden = self.store().hidden_of(key)?;
        }
        Ok(found)
    }

    pub(super) fn set_source(&self, kept: &Kept) -> silene_store::Result<()> {
        let mut kept = kept.clone();
        // The store has them, and nothing else shows one again.
        kept.source.policy.hidden.clear();
        self.store().state_set(SOURCES, &kept.source.key, &kept)
    }

    pub(super) fn forget_source(&self, key: &str) -> silene_store::Result<()> {
        self.store().state_delete(SOURCES, key)?;
        self.store().state_delete(OUTCOMES, key)
    }

    pub(super) fn draft(&self, key: &str) -> silene_store::Result<Option<super::draft::Draft>> {
        let mut found: Option<super::draft::Draft> = self.store().state_get(DRAFTS, key)?;
        if let Some(source) = found.as_mut().and_then(|d| d.source.as_mut()) {
            source.policy.hidden.extend(self.store().hidden_of(key)?);
        }
        Ok(found)
    }

    pub(super) fn drafts(&self) -> silene_store::Result<Vec<(String, super::draft::Draft)>> {
        self.store().state_list(DRAFTS)
    }

    pub(super) fn set_draft(
        &self,
        key: &str,
        draft: &super::draft::Draft,
    ) -> silene_store::Result<()> {
        let mut draft = draft.clone();
        if let Some(source) = &mut draft.source {
            // Only what a configuration brought is left to hide.
            let known = self.store().hidden_of(key)?;
            source.policy.hidden.retain(|id| !known.contains(id));
        }
        self.store().state_set(DRAFTS, key, &draft)
    }

    pub(super) fn drop_draft(&self, key: &str) -> silene_store::Result<()> {
        self.store().state_delete(DRAFTS, key)
    }

    pub(super) fn outcome(&self, key: &str) -> silene_store::Result<Option<Outcome>> {
        self.store().state_get(OUTCOMES, key)
    }

    pub(super) fn set_outcome(&self, key: &str, outcome: &Outcome) -> silene_store::Result<()> {
        self.store().state_set(OUTCOMES, key, outcome)
    }

    /// The file a person sent is not here: a backup leaves it out unless
    /// asked. What it published stays, until they send it again.
    pub(super) fn lacks_file(&self, kept: &Kept) -> bool {
        let folder = self.uploads(&kept.source.key);
        let here = |name: &str| folder.join(name).is_file();
        kept.file.is_some() && !kept.own_file().is_some_and(here)
    }

    /// Where the file sent to take the place of the one of `kept` waits until
    /// it was read, and accepted.
    pub(super) fn newer_file(&self, kept: &Kept) -> Option<PathBuf> {
        // No file of theirs has such a name, and backups leave it out.
        let folder = self.uploads(&kept.source.key).join(".newer.part");
        Some(folder.join(kept.own_file()?))
    }

    /// Some of the files people sent are here.
    pub(super) fn has_files(&self) -> silene_store::Result<bool> {
        let sources = self.sources()?;
        Ok(sources
            .values()
            .any(|kept| kept.file.is_some() && !self.lacks_file(kept)))
    }

    /// Where the files a person sends are kept.
    pub(super) fn uploads(&self, key: &str) -> PathBuf {
        self.0.data.join(super::UPLOADS).join(key)
    }
}
