//! When each source is read again. Pure decisions: the caller has the clock
//! and the threads.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const MINUTE: i64 = 60;
const HOUR: i64 = 3600;
/// After a failure: five minutes, then twice as long each time, up to a day.
const FIRST_RETRY: i64 = 5 * MINUTE;
const LAST_RETRY: i64 = 24 * HOUR;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Schedule {
    /// Zero: only when someone asks.
    pub every_minutes: u32,
    /// The longest time between two readings of everything. Reading only what
    /// changed misses what the software does not say: some deletions, and
    /// records hidden since.
    pub full_every_hours: u32,
    /// How long its records are shown when no reading succeeds any more: what
    /// the source hides or deletes meanwhile is not known. Zero: for ever.
    pub shown_for_days: u32,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            every_minutes: 6 * 60,
            full_every_hours: 24,
            // Many institutions switch their computers off for a long holiday.
            shown_for_days: 30,
        }
    }
}

impl Schedule {
    /// When what was last read with success at `read` is no longer shown.
    /// `None`: never, or nothing reads this source by itself.
    pub fn shown_until(&self, read: i64) -> Option<i64> {
        if self.shown_for_days == 0 || self.every_minutes == 0 {
            return None;
        }
        // Not before the next reading had its chance.
        let days = i64::from(self.shown_for_days) * 24 * HOUR;
        Some(read + days.max(self.longest_wait() + HOUR))
    }

    /// From one reading to the next, when all goes well.
    pub fn longest_wait(&self) -> i64 {
        let every = i64::from(self.every_minutes) * MINUTE;
        every + every / 10
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Entry {
    running: bool,
    /// Asked for while it was being read: what is under way may not do.
    again: bool,
    /// When the last reading ended, well or not.
    ended: Option<i64>,
    failures: u32,
}

/// Which readings are due. Never two of one source at once.
#[derive(Debug, Default)]
pub struct Scheduler {
    entries: BTreeMap<String, Entry>,
}

/// A part of `span`, always the same for a source: ten sources set to the same
/// interval do not all start together.
fn jitter(key: &str, span: i64) -> i64 {
    use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
    let hash = BuildHasherDefault::<DefaultHasher>::default().hash_one(key);
    i64::try_from(hash % 1000).unwrap_or(0) * (span / 10) / 1000
}

impl Scheduler {
    /// What is known when the program starts: the last success of a source.
    pub fn remember(&mut self, key: &str, last_success: Option<i64>) {
        let entry = self.entries.entry(key.to_owned()).or_default();
        entry.ended = last_success;
        entry.again = entry.running && last_success.is_none();
    }

    /// When the source should next be read; `None` if only on demand, once it
    /// was read, or while it is being read.
    pub fn next(&self, key: &str, schedule: &Schedule) -> Option<i64> {
        let entry = self.entries.get(key).copied().unwrap_or_default();
        if entry.running {
            return None;
        }
        let Some(ended) = entry.ended else {
            // Publishing it was asking for it.
            return Some(i64::MIN);
        };
        if schedule.every_minutes == 0 {
            return None;
        }
        let every = i64::from(schedule.every_minutes) * MINUTE;
        let wait = match entry.failures {
            0 => every,
            n => (FIRST_RETRY << (n - 1).min(12)).min(LAST_RETRY),
        };
        Some(ended + wait + jitter(key, wait))
    }

    /// Marks the source as being read. `false`: it already is.
    pub fn start(&mut self, key: &str) -> bool {
        let entry = self.entries.entry(key.to_owned()).or_default();
        !std::mem::replace(&mut entry.running, true)
    }

    pub fn finish(&mut self, key: &str, succeeded: bool, now: i64) {
        let entry = self.entries.entry(key.to_owned()).or_default();
        entry.running = false;
        entry.ended = (!std::mem::take(&mut entry.again)).then_some(now);
        entry.failures = if succeeded { 0 } else { entry.failures + 1 };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interval_overlap_and_backoff() {
        let schedule = Schedule::default();
        let mut s = Scheduler::default();
        assert_eq!(s.next("a", &schedule), Some(i64::MIN));
        assert!(s.start("a"));
        assert!(!s.start("a"), "two readings of one source");
        assert_eq!(s.next("a", &schedule), None);

        s.finish("a", true, 0);
        let next = s.next("a", &schedule).unwrap();
        assert!((6 * HOUR..=6 * HOUR + 36 * MINUTE).contains(&next));
        s.remember("b", Some(0));
        assert_ne!(s.next("b", &schedule), Some(next), "both start together");

        let mut last = 0;
        for round in 0..20 {
            s.start("a");
            s.finish("a", false, 0);
            let wait = s.next("a", &schedule).unwrap();
            assert!(wait >= last && wait <= LAST_RETRY + LAST_RETRY / 10);
            assert!(round > 0 || wait <= 6 * MINUTE);
            last = wait;
        }
        s.start("a");
        s.finish("a", true, 0);
        assert_eq!(s.next("a", &schedule), Some(next));

        let manual = Schedule {
            every_minutes: 0,
            ..schedule
        };
        assert_eq!(s.next("a", &manual), None);
        assert_eq!(s.next("just published", &manual), Some(i64::MIN));

        // Its settings changed, and the reading under way was slow to stop.
        s.start("a");
        s.remember("a", None);
        s.finish("a", false, 5);
        assert_eq!(s.next("a", &schedule), Some(i64::MIN));
        s.start("a");
        s.finish("a", true, 5);
        assert!(s.next("a", &schedule) > Some(5));
        assert_eq!(manual.shown_until(0), None);
        let weekly = Schedule {
            every_minutes: 7 * 24 * 60,
            shown_for_days: 1,
            ..Schedule::default()
        };
        assert!(weekly.shown_until(0) > Some(7 * 24 * HOUR));
    }
}
