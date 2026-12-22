//! What an operator says of a source. No secret is ever part of it.

use crate::failure::{Code, Failure};
use crate::guard::{Perimeter, parse_address};
use crate::http::{Cancel, Client, Network};
use serde::{Deserialize, Serialize};
use silene_formats::mapping::Mapping;
use silene_formats::table;
use silene_model::Domain;
use silene_policy::Policy;
use std::collections::BTreeMap;
use std::path::PathBuf;
use url::Url;

/// The software, protocol or file a connection reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Koha,
    Pmb,
    Atom,
    Archivesspace,
    Collectiveaccess,
    Collectionspace,
    MuseumDigital,
    Piwigo,
    Resourcespace,
    Phraseanet,
    OmekaS,
    OmekaClassic,
    Dspace,
    Elasticsearch,
    Opensearch,
    Solr,
    OaiPmh,
    Sru,
    JsonApi,
    /// A folder of this computer, watched for new exports.
    Folder,
    /// One file, of this computer or at an address.
    File,
}

/// Where a source is and how to read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Connection {
    pub kind: Kind,
    /// A web address, or a path for a folder or a file.
    pub address: String,
    /// The operator confirmed that this address is on the internal network.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub internal: bool,
    /// The name under which [`Secrets`] holds the account, if there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential: Option<String>,
    #[serde(default)]
    pub options: Options,
}

/// Settings most sources leave empty.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Options {
    /// OAI-PMH metadata prefix or SRU schema. Empty: the richest Silene reads.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    /// OAI-PMH sets, item sets, albums, collections or indexes to read,
    /// by their key. Empty: everything.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sets: Vec<String>,
    /// SRU, indexes, photo libraries: the search that lists what to read, in
    /// the software's own language. Empty: everything.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    /// SRU: an index with numbers (a year) to cut a large set along.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub split: Option<Split>,
    /// The field and values that mark a public record, where the software has
    /// such a field and the account can see others.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub public_when: Option<PublicWhen>,
    /// The institution's own fields to read too, by their code, where the
    /// software only gives what is asked for.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<String>,
    /// What the institution's own words for the part of a person mean, as it
    /// said. A person tied by a word that is not here is never published:
    /// see [`silene_model::Tie`].
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub parts: BTreeMap<String, Part>,
    /// Koha: for a version whose server also gives the records its catalogue
    /// hides, look at the public page of each before publishing it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub check_pages: bool,
    /// A folder where each export replaces the one before: only the most
    /// recent file counts.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub newest_only: bool,
    /// A search index: asked at each visit by [`crate::direct`], and never
    /// copied.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub direct: bool,
    /// How to read a table, where Silene would choose wrong.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub table: Option<table::Options>,
    /// An unknown JSON API, as [`crate::json::propose_api`] found it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api: Option<crate::json::Api>,
}

/// The part of a person in a thing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    Author,
    Contributor,
    Publisher,
    /// Not for the public: asked, and answered.
    Hidden,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Split {
    pub index: String,
    pub from: i64,
    /// Not included.
    pub to: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicWhen {
    pub field: String,
    pub values: Vec<String>,
}

/// One source of this Silene.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Source {
    /// Short, stable, safe in an address.
    pub key: String,
    pub name: String,
    pub domain: Domain,
    pub connection: Connection,
    /// How the institution's own fields become ours, for a table, an unknown
    /// API or a search index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mapping: Option<Mapping>,
    #[serde(default)]
    pub policy: Policy,
    #[serde(default)]
    pub schedule: crate::schedule::Schedule,
}

/// An account or a key. Shown nowhere.
#[derive(Clone, PartialEq, Eq)]
pub enum Credential {
    Password {
        user: String,
        password: String,
    },
    /// A key alone, or with the name of the account it belongs to.
    Key {
        user: Option<String>,
        key: String,
    },
}

impl std::fmt::Debug for Credential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Credential(..)")
    }
}

/// Where the accounts are kept: the system's keyring, a private file.
pub trait Secrets {
    /// The account of this name, if it was given for this very address: a
    /// backup or a configuration may keep the name and lead elsewhere.
    fn get(&self, name: &str, address: &str) -> Option<Credential>;
}

/// For tests and for sources without an account.
impl Secrets for BTreeMap<String, Credential> {
    fn get(&self, name: &str, _: &str) -> Option<Credential> {
        BTreeMap::get(self, name).cloned()
    }
}

pub struct NoSecrets;

impl Secrets for NoSecrets {
    fn get(&self, _: &str, _: &str) -> Option<Credential> {
        None
    }
}

impl Connection {
    pub fn new(kind: Kind, address: impl Into<String>) -> Self {
        Self {
            kind,
            address: address.into(),
            internal: false,
            credential: None,
            options: Options::default(),
        }
    }

    /// The address of the installation: without a final slash.
    pub fn url(&self) -> Result<Url, Failure> {
        parse_address(&self.address)
    }

    pub fn path(&self) -> PathBuf {
        PathBuf::from(&self.address)
    }

    pub fn client(&self, network: &Network, cancel: &Cancel) -> Result<Client, Failure> {
        Client::new(Perimeter::new(&self.url()?, self.internal), network, cancel)
    }

    /// The account, `None` when the source asks for none.
    pub fn secret(&self, secrets: &dyn Secrets) -> Result<Option<Credential>, Failure> {
        match &self.credential {
            None => Ok(None),
            Some(name) => secrets
                .get(name, &self.address)
                .map(Some)
                .ok_or_else(|| Failure::new(Code::MissingSecret, name)),
        }
    }
}

/// `base` with `path` after its own path, which may be a sub-folder of a site.
pub fn under(base: &Url, path: &str) -> Url {
    let mut url = base.clone();
    let (path, query) = path
        .split_once('?')
        .map_or((path, None), |(p, q)| (p, Some(q)));
    let joined = format!(
        "{}/{}",
        base.path().trim_end_matches('/'),
        path.trim_start_matches('/')
    );
    url.set_path(&joined);
    url.set_query(query);
    url
}

/// `url` with more parameters after those it has.
pub fn with_query(url: &Url, pairs: &[(&str, &str)]) -> Url {
    let mut url = url.clone();
    url.query_pairs_mut().extend_pairs(pairs);
    url
}
