//! How much the catalogue is used: figures by route for the operator's tools,
//! and requests a day for the administration. Neither holds what was asked, nor
//! by whom.

use crate::AppState;
use serde::{Deserialize, Serialize};
use silene_store::{Store, rfc3339};
use std::{
    collections::BTreeMap,
    fmt::Write as _,
    sync::PoisonError,
    time::{Duration, Instant},
};

/// Where the days are kept in the store, by date.
const SPACE: &str = "usage";
const KEPT: usize = 30;
/// What a stopped program loses at most.
const WRITE_EVERY: Duration = Duration::from_secs(60);

/// What a visitor notices.
const SLOW: Duration = Duration::from_secs(1);

/// In seconds; the figures say how many answers took no longer.
const STEPS: [f64; 8] = [0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0];

/// The requests answered in one day, by people and robots alike.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Day {
    /// `2026-12-22`, in UTC.
    #[serde(skip)]
    pub date: String,
    pub pages: u64,
    pub api: u64,
    pub harvests: u64,
    pub downloads: u64,
    /// Too many at once, without the key it takes, or that Silene failed to
    /// answer.
    pub refused: u64,
    /// Answered, after more than a second.
    pub slow: u64,
    /// Those of each program that has a key, by the digest of the key.
    pub keys: BTreeMap<String, u64>,
}

impl Day {
    fn count(&mut self, route: &str, status: u16, spent: Duration, key: Option<&str>) {
        if matches!(status, 401 | 429 | 500..) {
            self.refused += 1;
            return;
        }
        if status >= 400 {
            return;
        }
        if let Some(key) = key {
            *self.keys.entry(key.to_owned()).or_default() += 1;
        }
        self.slow += u64::from(spent > SLOW);
        let field = match route {
            "/" | "/records" | "/entities" => &mut self.pages,
            "/v1/export" => &mut self.downloads,
            "/oai" => &mut self.harvests,
            "/la" => &mut self.api,
            route if route.starts_with("/v1") => &mut self.api,
            _ => return,
        };
        *field += 1;
    }
}

/// What a reading of a source gave, for the figures.
#[derive(Debug, Clone, Copy)]
pub struct LastReading {
    pub took: Duration,
    pub read: u64,
    /// Held back by the rules of the institution.
    pub refused: u64,
    /// That could not be understood.
    pub failed: u64,
}

#[derive(Default)]
pub(crate) struct Usage {
    /// The last reading of each source that reached its end.
    last: BTreeMap<String, LastReading>,
    requests: BTreeMap<(&'static str, u16), u64>,
    answers: BTreeMap<&'static str, Times>,
    /// The readings of each source, by whether they succeeded.
    readings: BTreeMap<(String, bool), u64>,
    today: Day,
    written: Option<Instant>,
}

#[derive(Default)]
struct Times {
    steps: [u64; STEPS.len()],
    count: u64,
    seconds: f64,
}

fn date(now: i64) -> String {
    let mut date = rfc3339(now);
    date.truncate(10);
    date
}

fn kept(store: &Store, date: &str) -> silene_store::Result<Day> {
    let day: Option<Day> = store.state_get(SPACE, date)?;
    Ok(Day {
        date: date.to_owned(),
        ..day.unwrap_or_default()
    })
}

fn write(store: &Store, day: &Day) -> silene_store::Result<()> {
    store.state_set(SPACE, &day.date, day)?;
    let days: Vec<(String, Day)> = store.state_list(SPACE)?;
    for (date, _) in days.iter().rev().skip(KEPT) {
        store.state_delete(SPACE, date)?;
    }
    Ok(())
}

impl Usage {
    pub fn load(store: &Store) -> silene_store::Result<Self> {
        Ok(Self {
            today: kept(store, &date(store.now()))?,
            ..Self::default()
        })
    }

    /// To be called as the program ends.
    pub fn keep(&self, store: &Store) {
        if self.written.is_some()
            && let Err(error) = write(store, &self.today)
        {
            tracing::error!(%error, "the requests of the day could not be kept");
        }
    }
}

impl AppState {
    fn usage_now(&self) -> std::sync::MutexGuard<'_, Usage> {
        self.0.usage.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `key`: the digest of the one that was given, when it is known.
    pub(crate) fn answered(
        &self,
        route: &'static str,
        status: u16,
        spent: Duration,
        key: Option<&str>,
    ) {
        let today = date(self.store().now());
        let mut usage = self.usage_now();
        *usage.requests.entry((route, status)).or_default() += 1;
        let times = usage.answers.entry(route).or_default();
        times.count += 1;
        times.seconds += spent.as_secs_f64();
        for (count, step) in times.steps.iter_mut().zip(STEPS) {
            *count += u64::from(spent.as_secs_f64() <= step);
        }
        let mut over = Vec::new();
        if usage.today.date != today {
            let next = Day {
                date: today,
                ..Day::default()
            };
            over.push(std::mem::replace(&mut usage.today, next));
        }
        usage.today.count(route, status, spent, key);
        if usage.written.is_none_or(|at| at.elapsed() >= WRITE_EVERY) {
            usage.written = Some(Instant::now());
            over.push(usage.today.clone());
        }
        drop(usage);
        if !over.is_empty() {
            let store = self.store().clone();
            // Not waited for: a long reading being applied holds the store.
            tokio::task::spawn_blocking(move || {
                for day in over {
                    if let Err(error) = write(&store, &day) {
                        tracing::error!(%error, "the requests of the day could not be kept");
                    }
                }
            });
        }
    }

    /// The requests answered each day, the oldest first, today included: thirty
    /// days at most, and none for a day without any.
    pub fn usage(&self) -> silene_store::Result<Vec<Day>> {
        let mut days: Vec<Day> = self
            .store()
            .state_list(SPACE)?
            .into_iter()
            .map(|(date, day)| Day { date, ..day })
            .collect();
        let today = self.usage_now().today.clone();
        days.retain(|d| d.date != today.date);
        days.push(today);
        days.sort_by(|a, b| a.date.cmp(&b.date));
        days.drain(..days.len().saturating_sub(KEPT));
        Ok(days)
    }

    /// To be told at the end of each reading of a source, for the figures.
    /// `read`: `None` when it failed.
    pub fn reading_ended(&self, source: &str, read: Option<LastReading>) {
        let mut usage = self.usage_now();
        let succeeded = read.is_some();
        if let Some(read) = read {
            usage.last.insert(source.to_owned(), read);
        }
        *usage
            .readings
            .entry((source.to_owned(), succeeded))
            .or_default() += 1;
    }

    /// In the words of Prometheus. A source key and a route need no escape.
    pub(crate) fn figures(&self) -> silene_store::Result<String> {
        let store = self.store();
        let now = store.now();
        let states = store.source_states()?;
        let mut out = String::new();
        let usage = self.usage_now();
        kind(&mut out, "silene_requests_total", "counter");
        for ((route, status), n) in &usage.requests {
            let labels = format!("route=\"{route}\",status=\"{status}\"");
            line(&mut out, "silene_requests_total", &labels, n);
        }
        kind(&mut out, "silene_answer_seconds", "histogram");
        for (route, times) in &usage.answers {
            let steps = STEPS.iter().map(f64::to_string).zip(times.steps);
            for (step, n) in steps.chain([("+Inf".to_owned(), times.count)]) {
                let labels = format!("route=\"{route}\",le=\"{step}\"");
                line(&mut out, "silene_answer_seconds_bucket", &labels, n);
            }
            let labels = format!("route=\"{route}\"");
            line(
                &mut out,
                "silene_answer_seconds_sum",
                &labels,
                times.seconds,
            );
            line(
                &mut out,
                "silene_answer_seconds_count",
                &labels,
                times.count,
            );
        }
        kind(&mut out, "silene_readings_total", "counter");
        for ((source, succeeded), n) in &usage.readings {
            let result = if *succeeded { "success" } else { "failure" };
            let labels = format!("source=\"{source}\",result=\"{result}\"");
            line(&mut out, "silene_readings_total", &labels, n);
        }
        kind(&mut out, "silene_last_reading_seconds", "gauge");
        for (source, last) in &usage.last {
            let labels = format!("source=\"{source}\"");
            let seconds = last.took.as_secs_f64();
            line(&mut out, "silene_last_reading_seconds", &labels, seconds);
        }
        kind(&mut out, "silene_last_reading_records", "gauge");
        for (source, last) in &usage.last {
            let by = [
                ("read", last.read),
                ("refused", last.refused),
                ("failed", last.failed),
            ];
            for (result, n) in by {
                let labels = format!("source=\"{source}\",result=\"{result}\"");
                line(&mut out, "silene_last_reading_records", &labels, n);
            }
        }
        drop(usage);
        kind(&mut out, "silene_records", "gauge");
        for (source, state) in &states {
            let labels = format!("source=\"{source}\"");
            line(&mut out, "silene_records", &labels, state.records);
        }
        kind(&mut out, "silene_source_closed", "gauge");
        for (source, state) in &states {
            let labels = format!("source=\"{source}\"");
            let closed = u8::from(state.closed.is_some());
            line(&mut out, "silene_source_closed", &labels, closed);
        }
        kind(&mut out, "silene_last_success_age_seconds", "gauge");
        for (source, state) in &states {
            let read = state.last_success.as_deref();
            if let Some(read) = read.and_then(silene_store::parse_rfc3339) {
                let labels = format!("source=\"{source}\"");
                line(
                    &mut out,
                    "silene_last_success_age_seconds",
                    &labels,
                    now - read,
                );
            }
        }
        kind(&mut out, "silene_published", "gauge");
        let _ = writeln!(out, "silene_published {}", u8::from(self.published()));
        Ok(out)
    }
}

fn kind(out: &mut String, name: &str, kind: &str) {
    let _ = writeln!(out, "# TYPE {name} {kind}");
}

fn line(out: &mut String, name: &str, labels: &str, value: impl std::fmt::Display) {
    let _ = writeln!(out, "{name}{{{labels}}} {value}");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Settings;
    use std::sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    };

    #[tokio::test]
    async fn thirty_days_are_kept_through_restarts() {
        let folder = tempfile::tempdir().expect("a folder");
        let time = Arc::new(AtomicI64::new(1_797_940_800));
        let open = || {
            let time = time.clone();
            let clock = Arc::new(move || time.load(Ordering::SeqCst));
            // The last one to write may still hold the file.
            let store = loop {
                let path = folder.path().join("silene.db");
                match Store::open_with_clock(path, clock.clone()) {
                    Ok(store) => break store,
                    Err(silene_store::Error::InUse) => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("{error}"),
                }
            };
            AppState::new(store, Settings::default()).expect("a state")
        };
        let mut state = open();
        for day in 0..40 {
            for (route, status) in [
                ("/", 200),
                ("/records", 304),
                ("/records", 404),
                ("/v1/search", 200),
                ("/oai", 200),
                ("/v1/export", 200),
                ("/assets", 200),
                ("/healthz", 200),
                ("other", 200),
                ("/v1/search", 429),
                ("/", 503),
            ] {
                state.answered(route, status, Duration::from_millis(3), Some("portal"));
            }
            if day % 7 == 0 {
                drop(state);
                state = open();
                state.answered("/", 200, Duration::from_secs(2), None);
            }
            time.fetch_add(86_400, Ordering::SeqCst);
            // The day before is written aside.
            tokio::task::yield_now().await;
        }
        drop(state);
        let days = open().usage().expect("the days");
        assert_eq!(days.len(), KEPT);
        assert!(days.is_sorted_by(|a, b| a.date < b.date));
        // Day 35 saw a restart; today, the fortieth, nobody came.
        let day = |n: i64| {
            let date = date(1_797_940_800 + n * 86_400);
            days.iter().find(|d| d.date == date).cloned().expect("kept")
        };
        assert_eq!(day(40).pages, 0);
        assert_eq!((day(35).pages, day(36).pages), (3, 2));
        let one = day(36);
        assert_eq!((one.api, one.harvests, one.downloads), (1, 1, 1));
        assert_eq!((one.refused, one.slow), (2, 0));
        assert_eq!((day(35).refused, day(35).slow), (2, 1));
        // Neither what was refused, nor what was not there.
        assert_eq!(one.keys, BTreeMap::from([("portal".to_owned(), 8)]));
    }
}
