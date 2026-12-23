//! A catalogue that comes from a backup or from another computer is not public
//! until a person has seen what it would show that is not shown today: what
//! was withdrawn since, or what somebody else wrote.

use super::{
    readings::is_looser,
    state::{ADMIN, AdminState, Kept, PREFS, Prefs, SOURCES},
};
use serde::{Deserialize, Serialize};
use silene_policy::Field;
use silene_sources::{config::Source, http::Network};
use silene_store::{Hidden, Result, Store};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::Path,
    sync::{MutexGuard, PoisonError},
};

/// In the data folder until a person has answered; in no backup.
pub const FILE: &str = "restored.json";

/// What was public when the backup was put in place.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Before {
    sources: BTreeMap<String, Source>,
    counts: BTreeMap<String, Count>,
    /// That of this computer: it does not come with a catalogue.
    network: Option<Network>,
    /// Hidden here one by one: no backup shows them again.
    hidden: Vec<Hidden>,
    /// Which ones were hidden here could not be read.
    forgotten: bool,
    /// The person who restored it agreed beforehand.
    agreed: bool,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
struct Count {
    all: u64,
    new: u64,
    /// Among the new ones, those that will be hidden.
    hidden: u64,
}

/// What the catalogue would show that was not public before it was restored.
#[derive(Debug, Clone, PartialEq)]
pub struct Restored {
    pub sources: Vec<Becomes>,
    /// Nobody knows any more which records had been hidden one by one.
    pub forgotten: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Becomes {
    pub key: String,
    pub name: String,
    /// Whoever made the catalogue chose it: it may be a folder of this
    /// computer.
    pub address: String,
    pub fields: Vec<Field>,
    /// The next readings may show records that were withheld: other
    /// collections, fewer exclusions, another place.
    pub looser: bool,
    /// As they were restored.
    pub records: u64,
    /// Among them, those that were not public, or not in this form.
    pub new_records: u64,
}

/// Compares two stores that nothing uses, before `incoming` takes the place of
/// `current`, and leaves the question in the folder `data`. Opening a store may
/// change it: give a copy of `incoming` if an older Silene has to read it.
/// `agreed`: nothing is asked, the catalogue is as public as where it was.
pub fn compare(data: &Path, current: &Path, incoming: &Path, agreed: bool) -> Result<()> {
    let (place, had_one) = (current, current.exists());
    let current = match had_one.then(|| Store::open(current)) {
        Some(Ok(store)) => Some(store),
        // It knows what was hidden: nothing is replaced until it is closed.
        Some(Err(silene_store::Error::InUse)) => return Err(silene_store::Error::InUse),
        // One that cannot be read shows nothing: everything is asked about.
        Some(Err(error)) => {
            tracing::error!(%error, "what was public cannot be read");
            None
        }
        None => None,
    };
    let hidden = match &current {
        Some(store) => Some(store.hidden()?),
        None if had_one => silene_store::hidden_in(place).ok(),
        None => Some(Vec::new()),
    };
    write_question(data, current, hidden, incoming, agreed)
}

/// The same when the store that was there is damaged, and `hidden` is what
/// could still be read of the records hidden in it, if anything could.
pub fn compare_damaged(
    data: &Path,
    hidden: Option<Vec<Hidden>>,
    incoming: &Path,
    agreed: bool,
) -> Result<()> {
    write_question(data, None, hidden, incoming, agreed)
}

fn write_question(
    data: &Path,
    current: Option<Store>,
    hidden: Option<Vec<Hidden>>,
    incoming: &Path,
    agreed: bool,
) -> Result<()> {
    let ours: Prefs = match &current {
        Some(store) => store.state_get(ADMIN, PREFS)?.unwrap_or_default(),
        None => Prefs::default(),
    };
    let incoming = Store::open(incoming)?;
    let theirs: Prefs = incoming.state_get(ADMIN, PREFS)?.unwrap_or_default();
    let (ours_only, theirs_only) = (ours.site.keys_only, theirs.site.keys_only);
    let known = |key| ours.site.keys.contains(key);
    let same_readers = !ours_only || (theirs_only && theirs.site.keys.iter().all(known));
    // Another backup may still wait for an answer, or for Silene to start.
    let waiting = read(data)?;
    let unanswered = waiting.as_ref().is_some_and(|w| !w.agreed);
    let waiting = waiting.unwrap_or_default();
    let shown = match current {
        Some(store) if store.serving()? && same_readers && !unanswered => Some(store),
        _ => None,
    };

    let forgotten = hidden.is_none() || waiting.forgotten;
    let mut before = Before {
        network: waiting.network.or(Some(ours.network)),
        // Nobody can agree beforehand to what nobody knows.
        agreed: agreed && !forgotten,
        forgotten,
        hidden: [hidden.unwrap_or_default(), waiting.hidden].concat(),
        ..Before::default()
    };
    if let Some(store) = &shown {
        for (key, kept) in store.state_list::<Kept>(SOURCES)? {
            before.sources.insert(key, kept.source);
        }
    }
    for item in incoming.records() {
        let item = item?;
        let known = match &shown {
            Some(store) => store.get(&item.id)?,
            None => None,
        };
        let count = before.counts.entry(item.source).or_default();
        count.all += 1;
        let new = known.is_none_or(|known| known.record != item.record);
        count.new += u64::from(new);
        count.hidden += u64::from(new && before.hidden.iter().any(|h| h.id == item.id));
    }
    write(data, &before)?;
    Ok(())
}

/// The answer was given.
fn forget(data: &Path) -> io::Result<()> {
    match fs::remove_file(data.join(FILE)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn write(data: &Path, before: &Before) -> Result<()> {
    let beside = data.join("restored.new");
    fs::write(&beside, serde_json::to_vec(before)?)?;
    fs::rename(beside, data.join(FILE))?;
    Ok(())
}

/// One that cannot be read still asks, about everything.
pub(super) fn read(data: &Path) -> io::Result<Option<Before>> {
    match fs::read(data.join(FILE)) {
        Ok(text) => Ok(Some(serde_json::from_slice(&text).unwrap_or(Before {
            forgotten: true,
            ..Before::default()
        }))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

impl Before {
    /// Today, before other settings take the place of these.
    pub(super) fn now(sources: &BTreeMap<String, Kept>) -> Self {
        let sources = sources.iter();
        Self {
            sources: sources
                .map(|(key, kept)| (key.clone(), kept.source.clone()))
                .collect(),
            ..Self::default()
        }
    }

    /// What `sources` would show that was not public.
    pub(super) fn shows_more(&self, sources: &BTreeMap<String, Kept>) -> Vec<Becomes> {
        let sources = sources.iter();
        sources
            .map(|(key, kept)| self.becomes(key.clone(), kept.source.clone()))
            .filter(|s| s.looser || !s.fields.is_empty() || s.new_records > 0)
            .collect()
    }

    fn becomes(&self, key: String, source: Source) -> Becomes {
        let known = self.sources.get(&key);
        let is_new =
            |field: &&Field| known.is_none_or(|before| !before.policy.fields.contains(field));
        let Count { all, new, .. } = self.counts.get(&key).copied().unwrap_or_default();
        Becomes {
            fields: source
                .policy
                .fields
                .iter()
                .filter(is_new)
                .cloned()
                .collect(),
            looser: known.is_none_or(|before| is_looser(before, &source)),
            name: source.name,
            address: source.connection.address,
            records: all,
            new_records: new,
            key,
        }
    }
}

impl AdminState {
    /// What a person has to confirm before anything is public again, with the
    /// sources as they are now.
    pub fn restored(&self) -> Result<Option<Restored>> {
        let Some(before) = self.before().clone() else {
            return Ok(None);
        };
        let sources = before.shows_more(&self.sources()?);
        Ok(Some(Restored {
            sources,
            forgotten: before.forgotten,
        }))
    }

    /// The person has seen the list, and agrees.
    pub fn confirm_restored(&self) -> Result<()> {
        forget(&self.0.data)?;
        *self.before() = None;
        self.settle()
    }

    pub(super) fn waits_for_an_answer(&self) -> bool {
        self.before().is_some()
    }

    fn before(&self) -> MutexGuard<'_, Option<Before>> {
        let before = self.0.before.lock();
        before.unwrap_or_else(PoisonError::into_inner)
    }

    /// At the start: gives this computer its network settings back, and drops
    /// the question if there is nothing to ask.
    pub(super) fn take_restored(&self) -> Result<()> {
        let Some(mut before) = self.before().clone() else {
            return Ok(());
        };
        let Some(network) = before.network.take() else {
            return Ok(());
        };
        self.change(|prefs| {
            // The proxy is not in the store.
            let proxy = prefs.network.proxy.take();
            prefs.network = Network { proxy, ..network };
        })?;
        let ours = std::mem::take(&mut before.hidden);
        for hidden in &ours {
            let reason = hidden.reason.as_deref();
            self.store().hide(&hidden.source, &hidden.record, reason)?;
        }
        // The backup may be older than such a record.
        let known = self.store().hidden()?.into_iter().chain(ours);
        let mut met: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for hidden in known.filter(|h| h.met) {
            met.entry(hidden.source).or_default().insert(hidden.record);
        }
        for (source, met) in met {
            self.store().set_met(&source, &met, true)?;
        }
        for count in before.counts.values_mut() {
            let hidden = std::mem::take(&mut count.hidden);
            count.all = count.all.saturating_sub(hidden);
            count.new = count.new.saturating_sub(hidden);
        }
        *self.before() = Some(before.clone());
        if before.agreed
            || self
                .restored()?
                .is_some_and(|asked| asked.sources.is_empty() && !asked.forgotten)
        {
            return self.confirm_restored();
        }
        write(&self.0.data, &before)?;
        *self.before() = Some(before);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_left_by_an_older_silene_keeps_what_was_hidden() {
        let data = tempfile::tempdir().expect("folder");
        let place = data.path().join(FILE);
        let hidden = r#"{"id":"a_1","source":"a","record":"1","since":"2026-12-22T10:00:00Z","reason":null}"#;
        let old = format!(
            r#"{{"sources":{{}},"counts":{{}},"network":null,"hidden":[{hidden}],"agreed":true}}"#
        );
        fs::write(&place, old).expect("written");
        let before = read(data.path()).expect("read").expect("there");
        assert_eq!((before.hidden.len(), before.agreed), (1, true));
        assert!(!before.forgotten);

        fs::write(&place, "{").expect("written");
        let before = read(data.path()).expect("read").expect("there");
        assert!(before.forgotten && !before.agreed);
    }
}
