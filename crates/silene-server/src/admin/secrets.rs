//! The accounts and keys of the sources: one file only its owner can read,
//! beside the data and in no backup. They go in, they are used, they are never
//! shown again.

use serde::{Deserialize, Serialize};
use silene_sources::config::{Credential, Secrets};
use std::{
    collections::BTreeMap,
    fs, io,
    io::Write,
    path::PathBuf,
    sync::{Mutex, MutexGuard, PoisonError},
};

pub const FILE: &str = "secrets.json";

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Entry {
    Password { user: String, password: String },
    Key { user: Option<String>, key: String },
}

#[derive(Clone, Serialize, Deserialize)]
struct Held {
    /// The only place it goes to.
    #[serde(default)]
    address: Option<String>,
    #[serde(flatten)]
    entry: Entry,
}

pub struct SecretFile {
    path: PathBuf,
    entries: Mutex<BTreeMap<String, Held>>,
}

impl SecretFile {
    pub fn open(path: PathBuf) -> io::Result<Self> {
        let entries = match fs::read(&path) {
            Ok(text) => serde_json::from_slice(&text)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
            Err(error) => return Err(error),
        };
        Ok(Self {
            path,
            entries: Mutex::new(entries),
        })
    }

    /// Keeps it for this address and no other.
    pub fn set(&self, name: &str, address: &str, secret: Credential) -> io::Result<()> {
        let entry = match secret {
            Credential::Password { user, password } => Entry::Password { user, password },
            Credential::Key { user, key } => Entry::Key { user, key },
        };
        self.change(|entries| {
            let address = Some(address.to_owned());
            entries.insert(name.to_owned(), Held { address, entry });
        })
    }

    /// `name` takes the place of `other`.
    pub fn rename(&self, name: &str, other: &str) -> io::Result<()> {
        self.change(|entries| {
            if let Some(held) = entries.remove(name) {
                entries.insert(other.to_owned(), held);
            }
        })
    }

    pub fn forget(&self, name: &str) -> io::Result<()> {
        self.change(|entries| {
            entries.remove(name);
        })
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<String, Held>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, change: impl FnOnce(&mut BTreeMap<String, Held>)) -> io::Result<()> {
        let mut entries = self.lock();
        let mut next = entries.clone();
        change(&mut next);
        // Written beside, then put in place in one step.
        let beside = self.path.with_extension("new");
        fs::remove_file(&beside).ok();
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&beside)?;
        file.write_all(&serde_json::to_vec(&next)?)?;
        file.sync_all()?;
        fs::rename(&beside, &self.path)?;
        *entries = next;
        Ok(())
    }
}

impl Secrets for SecretFile {
    fn get(&self, name: &str, address: &str) -> Option<Credential> {
        let held = self.lock().get(name)?.clone();
        if held.address.as_deref() != Some(address) {
            return None;
        }
        Some(match held.entry {
            Entry::Password { user, password } => Credential::Password { user, password },
            Entry::Key { user, key } => Credential::Key { user, key },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_kept_for_its_owner_only() {
        let folder = tempfile::tempdir().expect("folder");
        let path = folder.path().join(FILE);
        let secrets = SecretFile::open(path.clone()).expect("new");
        let key = Credential::Key {
            user: None,
            key: "k".into(),
        };
        let here = "https://here.example/";
        secrets.set("a", here, key.clone()).expect("written");
        secrets.set("b", here, key.clone()).expect("written");
        secrets.forget("b").expect("written");
        let again = SecretFile::open(path.clone()).expect("read back");
        assert!(again.get("a", here) == Some(key) && again.get("b", here).is_none());
        assert!(again.get("a", "https://here.example/other").is_none());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(path).expect("there").permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn a_secret_of_an_unknown_address_goes_nowhere() {
        let folder = tempfile::tempdir().expect("folder");
        let path = folder.path().join(FILE);
        fs::write(&path, r#"{"a":{"key":{"user":null,"key":"k"}}}"#).expect("written");
        let secrets = SecretFile::open(path).expect("read");
        assert!(secrets.get("a", "").is_none());
    }
}
