//! Readings in the background: one at a time for each source, on the schedule
//! or when asked, stopped when asked. And what stands between a change of the
//! rules and the public pages.

use super::state::{AdminState, Kept, Outcome};
use serde::{Deserialize, Serialize};
use silene_formats::mapping::Mapping;
use silene_model::{SourceRecord, Visibility};
use silene_policy::{Context, Decision, Field, Policy, Selector};
use silene_sources::{
    config::{Part, Source},
    direct::Direct,
    failure::{Code, Failure},
    http::Cancel,
    schedule::Scheduler,
    sync::{Report, Request, sync},
};
use silene_store::{Among, Change, Error, Mode, Set};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

const TICK: Duration = Duration::from_secs(5);
/// Others wait for their turn: this computer has other things to do.
const AT_ONCE: usize = 2;
const PAGE: u32 = 200;

/// Why a source is not shown until it is dealt with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hold {
    /// The new rules can be applied to what is stored: it takes a moment.
    Filter,
    /// Only a new reading can tell what must go.
    Read,
}

#[derive(Default)]
pub struct Readings {
    live: Mutex<BTreeMap<String, Live>>,
    scheduler: Mutex<Scheduler>,
    changed: Condvar,
    /// The sources asked at each visit, and the settings each was opened with.
    direct: Mutex<BTreeMap<String, (Source, Arc<Direct>)>>,
    stopping: AtomicBool,
}

struct Live {
    cancel: Cancel,
    report: Report,
    /// The person stopped it, and with it gave up the file just sent.
    given_up: bool,
}

/// A reading under way, for a page.
#[derive(Debug, Clone)]
pub struct Progress {
    pub report: Report,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether both publish the same records in the same way.
fn is_same(a: &Source, b: &Source) -> bool {
    a.domain == b.domain
        && a.connection == b.connection
        && reads(a.mapping.as_ref()) == reads(b.mapping.as_ref())
        && rules(&a.policy) == rules(&b.policy)
}

/// Without the answers known to hide: a new one hides as well.
fn reads(mapping: Option<&Mapping>) -> Option<Mapping> {
    let mut mapping = mapping?.clone();
    for column in mapping.columns.values_mut() {
        column.closed_values.clear();
    }
    Some(mapping)
}

/// Without the records hidden one by one: the store keeps to those by itself,
/// and hiding one more must not have everything read again.
fn rules(policy: &Policy) -> Policy {
    Policy {
        hidden: BTreeSet::new(),
        ..policy.clone()
    }
}

/// Whether `new` may show what `old` withholds.
pub fn is_looser(old: &Source, new: &Source) -> bool {
    match (old.connection.options.direct, new.connection.options.direct) {
        (false, false) => hold(new, old).is_some(),
        _ => !is_same(old, new),
    }
}

/// What stands between the old rules and the new ones for what is already
/// stored. `None`: the public may go on seeing it until the next reading.
pub fn hold(old: &Source, new: &Source) -> Option<Hold> {
    if old.connection.options.direct {
        // Nothing of it is stored.
        return None;
    }
    let moved = {
        // Another place, or other columns: what is stored is not of it.
        let (a, b) = (&old.connection, &new.connection);
        let mut options = b.options.clone();
        options.check_pages = a.options.check_pages;
        let mut said = a.options.parts.iter();
        if said.all(|(word, part)| *part == Part::Hidden || options.parts.get(word) == Some(part)) {
            // More people are shown, none less.
            options.parts.clone_from(&a.options.parts);
        }
        (a.kind, &a.address, &a.options) != (b.kind, &b.address, &options)
            || reads(old.mapping.as_ref()) != reads(new.mapping.as_ref())
    };
    if moved
        || (old.policy.unknown_visibility_is_public && !new.policy.unknown_visibility_is_public)
    {
        return Some(Hold::Read);
    }
    let shown = |field: &Field| old.policy.allows(field);
    let tested: Vec<Field> = new
        .policy
        .exclusions
        .iter()
        .filter(|e| !old.policy.exclusions.contains(e))
        .map(|e| match &e.selector {
            Selector::Type => Field::Types,
            Selector::Collection => Field::Collections,
            Selector::Extra { name } => Field::Extra(name.clone()),
        })
        .chain((!keeps(&old.policy, &new.policy)).then_some(Field::Collections))
        .collect();
    if !tested.iter().all(shown) {
        // The stored records do not hold what the new rule looks at.
        return Some(Hold::Read);
    }
    let fewer = !old.policy.fields.is_subset(&new.policy.fields);
    (fewer || !tested.is_empty()).then_some(Hold::Filter)
}

/// Every collection shown before still is.
fn keeps(old: &Policy, new: &Policy) -> bool {
    match (&old.collections, &new.collections) {
        (_, None) => true,
        (None, Some(_)) => false,
        (Some(old), Some(new)) => old.is_subset(new),
    }
}

impl AdminState {
    /// Finishes what a stopped program left, then reads on schedule until
    /// [`AdminState::stop`].
    pub fn start(&self) -> silene_store::Result<()> {
        // Silene may have been stopped for a long time.
        self.close_silent()?;
        for (key, kept) in &self.sources()? {
            let ended = self.outcome(key)?.map(|o| o.ended);
            // One asked at each visit has to be opened first.
            let ended = ended.filter(|_| !kept.source.connection.options.direct);
            lock(&self.0.readings.scheduler).remember(key, ended);
        }
        for key in self.prefs().held.keys() {
            self.read(key, Request::default());
        }
        for (key, kept) in &self.sources()? {
            let newer = self.newer_file(kept).is_some_and(|file| file.is_file());
            if newer && self.waits_for(key)?.is_none() {
                // It was sent, and Silene stopped before the end.
                self.read(key, Request::default());
            }
        }
        let admin = self.clone();
        std::thread::spawn(move || {
            while !admin.0.readings.stopping.load(Ordering::Relaxed) {
                let due = admin.close_silent().and_then(|()| admin.read_what_is_due());
                if let Err(error) = due {
                    tracing::error!(%error, "schedule");
                }
                let live = lock(&admin.0.readings.live);
                if admin.0.readings.stopping.load(Ordering::Relaxed) {
                    // Told while it was at work: nobody would wake it.
                    break;
                }
                drop(admin.0.readings.changed.wait_timeout(live, TICK));
            }
        });
        Ok(())
    }

    /// Stops every reading, and waits a little for them to end.
    pub fn stop(&self) {
        self.0.readings.stopping.store(true, Ordering::Relaxed);
        self.0.looks.stop();
        self.0.linking.stop();
        let end = Instant::now() + Duration::from_secs(5);
        let mut live = lock(&self.0.readings.live);
        self.0.readings.changed.notify_all();
        live.values().for_each(|l| l.cancel.cancel());
        while !live.is_empty() && Instant::now() < end {
            let left = Duration::from_millis(200);
            live = match self.0.readings.changed.wait_timeout(live, left) {
                Ok((live, _)) => live,
                Err(poisoned) => poisoned.into_inner().0,
            };
        }
    }

    /// Lets go of the store. The threads just stopped may hold it a moment
    /// longer: this waits for them.
    pub fn close(self) {
        let end = Instant::now() + Duration::from_secs(5);
        while std::sync::Arc::strong_count(&self.0) > 1 && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn read_what_is_due(&self) -> silene_store::Result<()> {
        let now = self.store().now();
        for (key, kept) in self.sources()? {
            let next = lock(&self.0.readings.scheduler).next(&key, &kept.source.schedule);
            if next.is_some_and(|next| next <= now)
                && self.waits_for(&key)?.is_none()
                && !self.lacks_file(&kept)
            {
                self.read(&key, Request::default());
            }
        }
        Ok(())
    }

    /// A reading waits for the operator: it would empty the source, or records
    /// they have hidden may come back.
    fn waits_for(&self, key: &str) -> silene_store::Result<Option<Outcome>> {
        Ok(self.outcome(key)?.filter(|o| {
            !o.settled
                && o.failure.as_ref().is_some_and(|f| {
                    [Code::Shrunk, Code::HiddenLost]
                        .iter()
                        .any(|c| c.name() == f.0)
                })
        }))
    }

    /// The person has answered what its last reading asked.
    pub(super) fn settle_question(&self, key: &str) -> silene_store::Result<()> {
        if let Some(mut outcome) = self.outcome(key)? {
            outcome.settled = true;
            self.set_outcome(key, &outcome)?;
        }
        Ok(())
    }

    /// When the source is read again by itself.
    pub(super) fn next_reading(&self, kept: &Kept) -> Option<i64> {
        let next = lock(&self.0.readings.scheduler).next(&kept.source.key, &kept.source.schedule);
        // Overdue, it waits for others to end.
        next.map(|at| at.max(self.store().now() + 1))
    }

    pub(super) fn progress(&self, key: &str) -> Option<Progress> {
        lock(&self.0.readings.live).get(key).map(|live| Progress {
            report: live.report.clone(),
        })
    }

    pub(super) fn cancel_reading(&self, key: &str) {
        if let Some(live) = lock(&self.0.readings.live).get(key) {
            live.cancel.cancel();
        }
    }

    /// The person wants no more of it.
    pub(super) fn give_up(&self, key: &str) {
        if let Some(live) = lock(&self.0.readings.live).get_mut(key) {
            live.given_up = true;
            live.cancel.cancel();
        }
    }

    /// Waits for the end of a reading, but not longer than `limit`.
    pub(super) fn wait_for_reading(&self, key: &str, limit: Duration) {
        let end = Instant::now() + limit;
        let mut live = lock(&self.0.readings.live);
        while live.contains_key(key) {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            live = match self.0.readings.changed.wait_timeout(live, left) {
                Ok((live, _)) => live,
                Err(poisoned) => poisoned.into_inner().0,
            };
        }
    }

    /// Starts reading a source in force. `false`: it is being read already, or
    /// too many others are.
    pub(super) fn read(&self, key: &str, request: Request) -> bool {
        let cancel = Cancel::default();
        {
            let mut live = lock(&self.0.readings.live);
            let full = live.len() >= AT_ONCE && !self.prefs().held.contains_key(key);
            if full || live.contains_key(key) || !lock(&self.0.readings.scheduler).start(key) {
                return false;
            }
            let now = Live {
                cancel: cancel.clone(),
                report: Report::default(),
                given_up: false,
            };
            live.insert(key.to_owned(), now);
        }
        let (admin, key) = (self.clone(), key.to_owned());
        std::thread::spawn(move || {
            let ended = Ending(&admin, &key);
            let begun = Instant::now();
            let outcome = admin.read_now(&key, request, &cancel);
            let stopped = admin.0.readings.stopping.load(Ordering::Relaxed);
            let succeeded = outcome.is_ok();
            let read = outcome.as_ref().ok().map(|report| crate::LastReading {
                took: begun.elapsed(),
                read: report.read,
                refused: report.refused.values().sum(),
                failed: report.failed,
            });
            admin.0.public.reading_ended(&key, read);
            let given_up = lock(&admin.0.readings.live)
                .get(&key)
                .is_some_and(|live| live.given_up);
            // Of these, the file itself is not the cause.
            let waits = |f: &Failure| {
                matches!(
                    f.code,
                    Code::Shrunk
                        | Code::NewColumn
                        | Code::ColumnGone
                        | Code::HiddenLost
                        | Code::NoSpace
                        | Code::Busy
                        | Code::Store
                ) || (f.code == Code::Cancelled && !given_up)
            };
            if !stopped && outcome.as_ref().is_err_and(|f| !waits(f)) {
                // The former file stays, and what comes next is about it.
                admin.drop_newer_file(&key);
            }
            // Silene closing is not a failure to tell anyone about.
            if succeeded || !stopped {
                admin.conclude(&key, outcome);
            }
            lock(&admin.0.readings.scheduler).finish(&key, succeeded, admin.store().now());
            drop(ended);
        });
        true
    }

    fn read_now(&self, key: &str, request: Request, cancel: &Cancel) -> Result<Report, Failure> {
        let kept = self
            .source(key)?
            .ok_or_else(|| Failure::new(Code::BadConfiguration, "no such source"))?;
        if self.prefs().held.get(key) == Some(&Hold::Filter) {
            self.filter_again(&kept.source)?;
            self.release(&kept.source)?;
        }
        self.has_room()?;
        let prefs = self.prefs();
        let access = self.access(&prefs.network, cancel);
        let newer = self.newer_file(&kept).filter(|file| file.is_file());
        let mut source = kept.source.clone();
        if let Some(file) = &newer {
            source.connection.address = file.to_string_lossy().into_owned();
        }
        let report = sync(self.store(), &source, &access, request, &mut |report| {
            if let Some(live) = lock(&self.0.readings.live).get_mut(key) {
                live.report = report.clone();
            }
        })?;
        if let Some(file) = newer {
            std::fs::rename(&file, &kept.source.connection.address)
                .map_err(|e| Failure::new(Code::Store, e.kind().to_string()))?;
            self.drop_newer_file(key);
        }
        self.release(&kept.source)?;
        // It may have been closed for want of a reading.
        self.settle()?;
        if kept.source.connection.options.direct {
            self.open_direct(&kept.source, cancel)?;
        }
        Ok(report)
    }

    /// Lets visitors ask the source itself, or no longer if it cannot be.
    fn open_direct(&self, source: &Source, cancel: &Cancel) -> Result<(), Failure> {
        let prefs = self.prefs();
        let opened = Direct::open(source, &self.access(&prefs.network, cancel));
        let mut direct = lock(&self.0.readings.direct);
        let result = match opened {
            Ok(opened) => {
                let opened = (source.clone(), Arc::new(opened));
                direct.insert(source.key.clone(), opened);
                Ok(())
            }
            Err(failure) => {
                direct.remove(&source.key);
                Err(failure)
            }
        };
        drop(direct);
        self.refresh()?;
        result
    }

    /// Those opened with the settings in force: a change takes a source out
    /// until it is opened again.
    pub(super) fn direct(&self, sources: &BTreeMap<String, Kept>) -> Vec<Arc<Direct>> {
        let mut direct = lock(&self.0.readings.direct);
        direct.retain(|key, (opened, _)| {
            let kept = sources.get(key);
            kept.is_some_and(|kept| is_same(&kept.source, opened))
        });
        for (key, (_, direct)) in direct.iter() {
            if let Some(kept) = sources.get(key) {
                direct.hide(kept.source.policy.hidden.clone());
            }
        }
        direct.values().map(|(_, direct)| direct.clone()).collect()
    }

    /// What is stored now follows the rules of `read`: shown again, unless
    /// others took their place meanwhile.
    pub(super) fn release(&self, read: &Source) -> silene_store::Result<()> {
        let key = read.key.as_str();
        let in_force = self.source(key)?;
        if in_force.is_some_and(|kept| is_same(&kept.source, read))
            && self.prefs().held.contains_key(key)
        {
            self.change(|p| {
                p.held.remove(key);
            })?;
        }
        Ok(())
    }

    /// Passes what is stored through the new rules, without the source: what
    /// they withdraw is gone in a moment, even if the source does not answer.
    fn filter_again(&self, source: &Source) -> silene_store::Result<()> {
        let store = self.store();
        let state = store.source_state(&source.key)?;
        if state.is_some_and(|state| state.closed.is_some()) {
            // Nothing of it is stored, and this is not a reading of it.
            return Ok(());
        }
        let set = Set::Source(source.key.clone());
        let among = Among {
            set: Some(&set),
            ..Among::default()
        };
        let context = Context {
            today: self.today(),
        };
        let mut reading = store.begin(&source.key, Mode::Full, source.policy.revision)?;
        let mut from: Option<String> = None;
        loop {
            let page = store.changes(None, None, &among, from.as_deref(), PAGE)?;
            for change in page.changes {
                let Change::Present(item) = change else {
                    continue;
                };
                let stored = SourceRecord::new((*item.record).clone(), Visibility::Public);
                if let Decision::Publish { record, .. } = source.policy.apply(stored, &context) {
                    reading.put(&record)?;
                }
            }
            from = page.next;
            if from.is_none() {
                break;
            }
        }
        reading.commit(None, true)?;
        if !source.policy.allows(&Field::Collections) {
            store.forget_collections(&source.key)?;
        }
        Ok(())
    }

    fn conclude(&self, key: &str, result: Result<Report, Failure>) {
        let before = self.outcome(key).ok().flatten().unwrap_or_default();
        let outcome = match result {
            Ok(report) => {
                tracing::info!(source = key, records = report.records, "read");
                let now = self.store().now();
                Outcome {
                    ended: now,
                    succeeded: Some(now),
                    report: Some(report),
                    ..Outcome::default()
                }
            }
            // The operator stopped it: they know.
            Err(failure) if failure.code == Code::Cancelled => before,
            Err(failure) => {
                // The detail may hold an address: the page shows it, not the log.
                tracing::warn!(source = key, code = failure.code.name(), "not read");
                let asks = matches!(
                    failure.code,
                    Code::NewColumn | Code::ColumnGone | Code::HiddenLost | Code::Shrunk
                );
                let told = self.progress(key).filter(|_| asks).map(|p| Report {
                    unanswered: p.report.unanswered,
                    lost: p.report.lost,
                    left: p.report.left,
                    ..before.report.clone().unwrap_or_default()
                });
                Outcome {
                    ended: self.store().now(),
                    failure: Some((failure.code.name().to_owned(), failure.detail)),
                    settled: false,
                    report: told.or(before.report),
                    succeeded: before.succeeded,
                }
            }
        };
        if let Err(error) = self.set_outcome(key, &outcome) {
            tracing::error!(%error, "outcome");
        }
    }

    /// Forgets the file sent to take the place of another. `false`: there was
    /// none.
    pub(super) fn drop_newer_file(&self, key: &str) -> bool {
        let kept = self.source(key).ok().flatten();
        let file = kept.and_then(|kept| self.newer_file(&kept));
        let there = file.as_ref().is_some_and(|file| file.is_file());
        let Some(file) = file else { return false };
        if let Some(folder) = file.parent() {
            std::fs::remove_dir_all(folder).ok();
        }
        // The questions about it have no object any more.
        let draft = self.draft(key).ok().flatten().and_then(|d| d.source);
        if draft.is_some_and(|s| *s.connection.address == *file.to_string_lossy()) {
            self.drop_draft(key).ok();
        }
        there
    }

    /// The address of a source once the file that waits has taken its place.
    pub(super) fn settle_address(&self, source: &mut Source) -> silene_store::Result<()> {
        let kept = self.source(&source.key)?;
        let newer = kept.as_ref().and_then(|kept| self.newer_file(kept));
        if let Some((kept, newer)) = kept.zip(newer)
            && *source.connection.address == *newer.to_string_lossy()
        {
            source.connection.address = kept.source.connection.address;
        }
        Ok(())
    }

    fn hold(&self, key: &str, hold: Option<Hold>) -> silene_store::Result<()> {
        let Some(hold) = hold else { return Ok(()) };
        self.change(|p| {
            // An older hold may ask for more.
            let held = p.held.entry(key.to_owned()).or_insert(hold);
            if hold == Hold::Read {
                *held = hold;
            }
        })
    }

    /// Publishes a source the person has just prepared.
    pub(super) fn put_in_force(&self, kept: Kept) -> Result<(), Error> {
        // The first one opens the catalogue. Whoever closed it since opens it.
        let is_first = self.sources()?.is_empty();
        self.replace_in_force(kept)?;
        self.change(|p| p.open |= is_first)
    }

    /// Puts a source in force. What it withdraws is out of reach before this
    /// returns.
    pub(super) fn replace_in_force(&self, mut kept: Kept) -> Result<(), Error> {
        let key = kept.source.key.clone();
        let old = self.source(&key)?;
        // Those of a configuration from elsewhere.
        for id in std::mem::take(&mut kept.source.policy.hidden) {
            if !old
                .as_ref()
                .is_some_and(|o| o.source.policy.hidden.contains(&id))
            {
                self.store().hide(&key, &id, None)?;
            }
        }
        if let Some(old) = &old {
            kept.source.policy.revision = old.source.policy.revision;
            if is_same(&kept.source, &old.source) {
                // Another name, another schedule: the records do not change.
                self.set_source(&kept)?;
                return self.refresh();
            }
            kept.source.policy.revision += 1;
        }
        let hold = old.as_ref().and_then(|o| hold(&o.source, &kept.source));
        self.hold(&key, hold)?;
        // A reading under the old rules must not end after the new ones.
        self.cancel_reading(&key);
        self.wait_for_reading(&key, Duration::from_secs(60));
        self.set_source(&kept)?;
        // That reading may have ended well, and lifted what holds it.
        self.hold(&key, hold)?;
        // Due at once, should the reading asked for now find no room.
        self.read_soon(&key);
        self.refresh()
    }

    /// Due at once.
    pub(super) fn read_soon(&self, key: &str) {
        lock(&self.0.readings.scheduler).remember(key, None);
    }

    /// Takes a source away, and at once everything it published.
    pub(super) fn withdraw(&self, key: &str) -> Result<(), super::view::Trouble> {
        self.cancel_reading(key);
        self.wait_for_reading(key, Duration::from_secs(60));
        let credential = self
            .source(key)?
            .and_then(|k| k.source.connection.credential);
        self.store().forget_source(key)?;
        self.0.public.cut();
        self.forget_source(key)?;
        self.drop_draft(key)?;
        self.0.looks.forget(key);
        if let Some(name) = credential {
            self.0.secrets.forget(&name)?;
        }
        std::fs::remove_dir_all(self.uploads(key)).ok();
        let none_left = self.sources()?.is_empty();
        self.change(|p| {
            p.held.remove(key);
            p.open &= !none_left;
        })?;
        Ok(())
    }
}

/// Frees the source however the thread ends.
struct Ending<'a>(&'a AdminState, &'a str);

impl Drop for Ending<'_> {
    fn drop(&mut self) {
        lock(&self.0.0.readings.live).remove(self.1);
        self.0.0.readings.changed.notify_all();
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::program::{
        About, Authority, DomainReport, Extras, News, Online, Program, Reach, Said,
    };
    use super::*;
    use crate::{AppState, Language, Settings};
    use silene_model::Domain;
    use silene_sources::config::{Connection, Kind};
    use std::{fs::File, path::Path};

    struct Nothing;

    fn no<T>() -> Said<T> {
        Err(String::new())
    }

    impl Program for Nothing {
        fn about(&self) -> About {
            About::default()
        }
        fn set_language(&self, _: Language) -> Said<()> {
            no()
        }
        fn set_reach(&self, _: Reach) -> Said<()> {
            no()
        }
        fn set_at_login(&self, _: bool) -> Said<()> {
            no()
        }
        fn news(&self) -> News {
            News::default()
        }
        fn look_for_update(&self) {}
        fn install_update(&self) {}
        fn undo_update(&self) {}
        fn set_update_daily(&self, _: bool) -> Said<()> {
            no()
        }
        fn backup(&self, _: Extras) -> Said<(String, File)> {
            no()
        }
        fn restore(&self, _: &Path) -> Said<()> {
            no()
        }
        fn import(&self, _: &Path) -> Said<()> {
            no()
        }
        fn replaced_until(&self) -> Option<i64> {
            None
        }
        fn forget_replaced(&self) -> Said<()> {
            no()
        }
        fn online(&self) -> Online {
            Online::default()
        }
        fn check_domain(&self, _: &str) -> Said<DomainReport> {
            no()
        }
        fn authority(&self) -> Said<Authority> {
            no()
        }
        fn obtain(&self, _: &str, _: Option<&str>, _: bool) -> Said<()> {
            no()
        }
        fn use_certificate(&self, _: &str, _: &[u8], _: &[u8]) -> Said<()> {
            no()
        }
        fn go_offline(&self) -> Said<()> {
            no()
        }
        fn way_in(&self) -> Said<String> {
            no()
        }
        fn access_request(&self, _: &str) -> String {
            String::new()
        }
        fn quit(&self) {}
        fn erase(&self) {}
        fn log(&self) -> String {
            String::new()
        }
    }

    fn kept(fields: &[Field]) -> Kept {
        let policy = Policy {
            fields: fields.iter().cloned().collect(),
            ..Policy::default()
        };
        Kept {
            source: Source {
                key: "a".to_owned(),
                name: String::new(),
                domain: Domain::Museum,
                connection: Connection::new(Kind::File, "a.csv"),
                mapping: None,
                schedule: silene_sources::schedule::Schedule::default(),
                policy,
            },
            software: None,
            file: None,
            account: None,
        }
    }

    pub fn admin(data: &std::path::Path) -> AdminState {
        let store = silene_store::Store::open(data.join("s.db")).expect("store");
        let public = AppState::new(store, Settings::default()).expect("state");
        AdminState::new(public, Arc::new(Nothing), data).expect("admin")
    }

    #[test]
    fn a_reading_under_the_old_rules_lifts_no_hold() {
        let data = tempfile::tempdir().expect("folder");
        let admin = admin(data.path());
        let old = kept(&[Field::Titles, Field::Makers]);
        admin.put_in_force(old.clone()).expect("in force");
        assert!(admin.0.public.published());

        // One is under way, too far gone to be stopped.
        let live = Live {
            cancel: Cancel::default(),
            report: Report::default(),
            given_up: false,
        };
        lock(&admin.0.readings.live).insert("a".to_owned(), live);
        let other = admin.clone();
        let change = std::thread::spawn(move || other.put_in_force(kept(&[Field::Titles])));
        while admin.prefs().held.is_empty() {
            std::thread::sleep(Duration::from_millis(5));
        }
        // It ends well.
        admin.release(&old.source).expect("release");
        drop(Ending(&admin, "a"));
        change.join().expect("no panic").expect("in force");
        assert_eq!(admin.prefs().held.get("a"), Some(&Hold::Filter));
        assert!(!admin.0.public.published());

        // Another, that nobody waited for any longer.
        admin.release(&old.source).expect("release");
        assert!(!admin.0.public.published());
        let new = admin.source("a").expect("store").expect("source");
        admin.release(&new.source).expect("release");
        assert!(admin.0.public.published());
    }

    #[test]
    fn a_source_that_waits_for_its_turn_is_not_said_to_be_read_long_ago() {
        let data = tempfile::tempdir().expect("folder");
        let admin = admin(data.path());
        let kept = kept(&[Field::Titles]);
        admin.put_in_force(kept.clone()).expect("in force");
        let next = admin.next_reading(&kept).expect("scheduled");
        assert!(next > admin.store().now());
    }
}
