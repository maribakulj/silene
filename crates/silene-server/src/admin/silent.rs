//! A source that no longer answers. What it hides or deletes meanwhile is not
//! known: the person is told, then its records are no longer shown until a
//! reading succeeds.

use super::state::{AdminState, Kept, Outcome};
use silene_store::Error;

const TOLD_AFTER: i64 = 48 * 3600;

pub struct Silent {
    /// The last reading that succeeded.
    pub since: i64,
    pub shown_until: Option<i64>,
}

impl AdminState {
    /// `None`: it was read not long ago, or nothing reads it by itself.
    pub(super) fn silent(&self, kept: &Kept, outcome: &Outcome) -> Option<Silent> {
        let since = outcome.succeeded?;
        let schedule = &kept.source.schedule;
        let is_read = kept.file.is_none()
            && !kept.source.connection.options.direct
            && schedule.every_minutes > 0;
        let shown_until = schedule.shown_until(since);
        let told = since + TOLD_AFTER.max(schedule.longest_wait());
        let told = shown_until.map_or(told, |until| told.min(until));
        (is_read && self.store().now() >= told).then_some(Silent { since, shown_until })
    }

    /// Nothing is left to show, for want of a reading: better a closed door
    /// than an empty catalogue.
    pub(super) fn is_all_silent(&self) -> silene_store::Result<bool> {
        let mut is_silent = false;
        for (key, kept) in self.sources()? {
            let state = self.store().source_state(&key)?;
            let closed = state.as_ref().is_some_and(|s| s.closed.is_some());
            let shows = state.is_some_and(|s| s.records > 0);
            if shows || kept.source.connection.options.direct {
                return Ok(false);
            }
            is_silent |= closed;
        }
        Ok(is_silent)
    }

    /// Takes the records of those that were silent for too long away from the
    /// public. The next reading that succeeds brings them back.
    pub(super) fn close_silent(&self) -> silene_store::Result<()> {
        let now = self.store().now();
        for (key, kept) in self.sources()? {
            let outcome = self.outcome(&key)?.unwrap_or_default();
            let until = self.silent(&kept, &outcome).and_then(|s| s.shown_until);
            if until.is_none_or(|until| now < until) {
                continue;
            }
            let state = self.store().source_state(&key)?;
            if state.is_none_or(|state| state.closed.is_some()) {
                continue;
            }
            match self.store().close_source(&key) {
                Ok(()) => {
                    self.0.public.cut();
                    self.settle()?;
                    tracing::warn!(source = key, "not read for too long: no longer shown");
                }
                // It is being read: this may be the reading that succeeds.
                Err(Error::Busy) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}
