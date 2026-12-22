//! From a source to the store: read, pass through the policy, publish at once
//! or not at all.
//!
//! What a reading does not find, or can no longer read, is withdrawn. What
//! may be missing by accident is not: a reading that got fewer records than
//! the source announced changes nothing, and one that would empty most of the
//! source waits for the operator's word.

use crate::config::Source;
use crate::connector::{Connector, Item, Looked, Plan, Start};
use crate::failure::{Code, Failure};
use crate::pictures;
use crate::profiles::{Access, open};
use crate::reconcile::Links;
use serde::{Deserialize, Serialize};
use silene_formats::mapping::suggest;
use silene_model::{Domain, Media, MediaKind, Point, SourceRecord};
use silene_policy::{Context, Decision, Field, Refusal};
use silene_store::{Error, Mode, Reading, Scope, Store, rfc3339};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::time::{Duration, Instant};

const DAY: i64 = 86_400;
/// How much is lost at worst when the program stops.
const CHECKPOINT_EVERY: Duration = Duration::from_secs(10);
const TELL_EVERY: Duration = Duration::from_millis(500);
/// Failures told one by one; the others are counted.
const MAX_FAILURES: usize = 200;
const MAX_PATHS: usize = 1000;
/// A source changes while it is read: one record in a hundred may be missing.
const MAY_MISS: u64 = 100;

/// What the operator asks of one reading.
#[derive(Debug, Clone, Copy, Default)]
pub struct Request {
    /// Read everything, whatever the schedule says.
    pub full: bool,
    /// Publish even if most of the records are gone.
    pub allow_shrink: bool,
}

/// What happened, without a single value of a record.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Report {
    /// Everything was read, not only the changes.
    pub full: bool,
    /// The source had not changed at all.
    pub unchanged: bool,
    pub started: i64,
    /// How many records the source said it has.
    pub announced: Option<u64>,
    pub read: u64,
    pub published: u64,
    /// Said by the source to be deleted, or no longer public.
    pub gone: u64,
    /// By [`refusal_name`].
    pub refused: BTreeMap<String, u64>,
    /// The fields held back, and in how many records.
    pub withheld: BTreeMap<String, u64>,
    /// The places of a record no field of Silene holds, and how often.
    pub unread: BTreeMap<String, u64>,
    /// The institution's own words for the part of a person that nobody has
    /// explained yet, and in how many records: these people are held back.
    /// See [`crate::config::Options::parts`].
    pub unknown_parts: BTreeMap<String, u64>,
    /// The photographs of a folder that no copy could be made of: their
    /// records are published without them.
    pub pictures_failed: u64,
    pub failed: u64,
    /// The first ones: the source's identifier, and why.
    pub failures: Vec<(Option<String>, String)>,
    /// How many the source publishes now.
    pub records: u64,
}

/// The stable name of a refusal, for reports and translations.
pub fn refusal_name(refusal: &Refusal) -> &'static str {
    match refusal {
        Refusal::Hidden => "hidden",
        Refusal::HiddenHere => "hidden_here",
        Refusal::VisibilityUnknown => "visibility_unknown",
        Refusal::OutOfScope => "out_of_scope",
        Refusal::Unsafe => "unsafe",
    }
}

/// What the store keeps between two readings.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    since: Option<String>,
    full_at: i64,
    /// Changes with the connection and the mapping: another catalogue.
    source: String,
}

/// What a checkpoint keeps of a reading in progress.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    resume: Option<String>,
    source: String,
    report: Report,
    /// The end was reached, and this was the cursor.
    done: Option<Option<String>>,
    /// The revision of the links its first records were staged with.
    #[serde(default)]
    links: u64,
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        let code = match error {
            Error::Busy => Code::Busy,
            Error::Shrunk { .. } => Code::Shrunk,
            _ => Code::Store,
        };
        Self::new(code, error.to_string())
    }
}

pub(crate) fn today(now: i64) -> Option<Point> {
    Point::parse_iso(rfc3339(now).get(..10)?)
}

/// Fits a record to its source: a format does not always know its trade.
pub(crate) fn placed(mut record: SourceRecord, source: &Source) -> SourceRecord {
    if record.record.domain == Domain::General {
        record.record.domain = source.domain;
    }
    record
}

/// Reads `source` as needed, and publishes what its policy allows.
///
/// `progress` hears of the reading as it goes. Everything here blocks: call it
/// from a thread that may.
pub fn sync(
    store: &Store,
    source: &Source,
    access: &Access<'_>,
    request: Request,
    progress: &mut dyn FnMut(&Report),
) -> Result<Report, Failure> {
    let now = store.now();
    let access = &Access {
        today: today(now),
        ..*access
    };
    let context = Context {
        today: access
            .today
            .ok_or_else(|| Failure::new(Code::BadConfiguration, "clock"))?,
    };
    let revision = source.policy.revision;
    let key = source.key.as_str();
    if source.connection.options.direct {
        // What an earlier copy published has nothing left to correct it.
        if store.source_state(key)?.is_some() {
            store.forget_source(key)?;
        }
        return Ok(Report {
            unchanged: true,
            started: now,
            ..Report::default()
        });
    }
    let connector = open(&source.connection, source.mapping.as_ref(), access)?;

    let itself = identity(source);
    let state = store.source_state(key)?;
    let saved: Option<Saved> = state
        .filter(|s| s.policy_revision == revision)
        .and_then(|s| serde_json::from_str(&s.cursor?).ok())
        .filter(|s: &Saved| s.source == itself);
    // Everything is read again when the next reading would be too late for it.
    let every = i64::from(source.schedule.full_every_hours) * 3600;
    let next = now + source.schedule.longest_wait();
    let since = saved
        .as_ref()
        .filter(|s| !request.full && next - s.full_at <= every)
        .and_then(|s| s.since.clone());
    let plan = match &since {
        Some(since) => connector.plan(Some(since))?,
        None => Plan::Full,
    };
    let mode = match plan {
        Plan::Full => Mode::Full,
        Plan::Changes | Plan::Nothing => Mode::Incremental,
    };

    let mut left = store.resume(key, mode, revision)?;
    let mut at = Progress::default();
    if let Some((_, token)) = &left {
        at = serde_json::from_str(token).unwrap_or_default();
        // What was staged a day ago may have been hidden since; and one that
        // waited for the operator's word may only have met a bad moment.
        let refused = at.done.is_some() && !request.allow_shrink;
        if at.source != itself || refused || now - at.report.started >= DAY {
            left = None;
            at = Progress::default();
        }
    }
    let links = Links::load(store)?;
    let mut reading = match left {
        Some((reading, _)) => reading,
        None => {
            at.source.clone_from(&itself);
            at.report.started = now;
            at.links = links.revision;
            at.report.full = mode == Mode::Full;
            store.begin(key, mode, revision)?
        }
    };

    if plan == Plan::Nothing {
        at.report.unchanged = true;
        at.done = Some(since.clone());
    }
    if at.done.is_none() {
        let start = Start {
            since: since.filter(|_| mode == Mode::Incremental),
            resume: at.resume.take(),
        };
        let mut ear = Ear {
            source,
            store,
            connector: connector.as_ref(),
            context,
            links,
            reading: &mut reading,
            at: &mut at,
            seen: HashSet::new(),
            before: 0,
            last: None,
            told: None,
            progress,
        };
        ear.before = ear.at.report.read + ear.at.report.gone + ear.at.report.failed;
        let read = connector.read(&start, &mut |item| {
            if source.mapping.is_none() && !connector.unmapped().is_empty() {
                return Err(Code::MappingNeeded.into());
            }
            ear.hear(item)
        });
        let had = ear.before + ear.seen.len() as u64;
        match read {
            Ok(cursor) => {
                let report = &at.report;
                if let Some(announced) = report.announced.filter(|_| report.full)
                    && announced.saturating_sub(had) * MAY_MISS > announced
                {
                    let detail = format!("{had} of {announced}");
                    return Err(Failure::new(Code::Incomplete, detail));
                }
                at.done = Some(cursor);
            }
            Err(failure) => {
                // What was read of a folder that has changed is worth nothing.
                if failure.is_passing() && failure.code != Code::FileChanging {
                    reading.keep();
                }
                return Err(failure);
            }
        }
    }

    let full_at = match (mode, &saved) {
        (Mode::Incremental, Some(saved)) => saved.full_at,
        _ => at.report.started,
    };
    let cursor = Saved {
        since: at.done.clone().flatten(),
        full_at,
        source: itself,
    };
    let cursor = serde_json::to_string(&cursor).unwrap_or_default();
    // To publish it later, if it shrinks too much and the operator agrees.
    let token = serde_json::to_string(&at).unwrap_or_default();
    reading.checkpoint(&token)?;
    let staged_with = at.links;
    match reading.commit(Some(cursor), request.allow_shrink) {
        Ok(state) => {
            if !source.policy.allows(&Field::Collections) {
                store.forget_collections(key)?;
            }
            // Someone decided while this was read.
            let links = Links::load(store)?;
            if links.revision != staged_with {
                store.revise(Scope::Source(key), &|record| links.apply(record))?;
            }
            let mut report = at.report;
            report.records = state.records;
            Ok(report)
        }
        Err(error) => {
            if matches!(error, Error::Shrunk { .. }) {
                reading.keep();
            }
            Err(error.into())
        }
    }
}

/// What makes a source the same from one reading to the next.
fn identity(source: &Source) -> String {
    use sha2::Digest;
    let text = serde_json::to_vec(&(&source.connection, &source.mapping, source.domain));
    let hash = sha2::Sha256::digest(text.unwrap_or_default());
    hash.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

struct Ear<'a> {
    source: &'a Source,
    store: &'a Store,
    connector: &'a dyn Connector,
    context: Context,
    links: Links,
    reading: &'a mut Reading,
    at: &'a mut Progress,
    /// The records of this run, by hash: a list may give one twice.
    seen: HashSet<u64>,
    /// How many an interrupted run had.
    before: u64,
    last: Option<Instant>,
    told: Option<Instant>,
    progress: &'a mut dyn FnMut(&Report),
}

impl Ear<'_> {
    fn hear(&mut self, item: Item) -> Result<(), Failure> {
        if self.told.is_none_or(|t| t.elapsed() >= TELL_EVERY) {
            (self.progress)(&self.at.report);
            self.told = Some(Instant::now());
        }
        match item {
            Item::Record(record) => self.record(placed(*record, self.source))?,
            Item::Gone(id) => {
                self.at.report.gone += 1;
                self.note(&id);
                self.reading.delete(&id)?;
            }
            Item::Failed { id, reason } => {
                let report = &mut self.at.report;
                report.failed += 1;
                if report.failures.len() < MAX_FAILURES {
                    report.failures.push((id.clone(), reason));
                }
                // It changed and nobody can tell how: it is not shown as it was.
                match id {
                    Some(id) => {
                        self.note(&id);
                        self.reading.delete(&id)?;
                    }
                    None => self.note(&format!("\0{}", self.at.report.failed)),
                }
            }
            Item::Announced(n) => self.at.report.announced = Some(n),
            Item::Checkpoint(point) => {
                if self.last.is_none_or(|l| l.elapsed() >= CHECKPOINT_EVERY) {
                    self.at.resume = Some(point);
                    let token = serde_json::to_string(&self.at).unwrap_or_default();
                    self.reading.checkpoint(&token)?;
                    self.last = Some(Instant::now());
                }
            }
        }
        Ok(())
    }

    fn note(&mut self, id: &str) {
        use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
        let hash = BuildHasherDefault::<DefaultHasher>::default().hash_one(id);
        self.seen.insert(hash);
    }

    fn record(&mut self, mut record: SourceRecord) -> Result<(), Failure> {
        let id = record.record.id.clone();
        self.note(&id);
        let report = &mut self.at.report;
        report.read += 1;
        let count = |all: &mut BTreeMap<String, u64>, name: &str| {
            if all.len() < MAX_PATHS || all.contains_key(name) {
                *all.entry(name.to_owned()).or_default() += 1;
            }
        };
        for unread in &record.unread {
            count(&mut report.unread, &unread.path);
        }
        let words: BTreeSet<&str> = record.ties.iter().map(|t| t.word.as_str()).collect();
        for word in words {
            count(&mut report.unknown_parts, word);
        }
        let key = &self.source.key;
        let (staged, missing) =
            pictures::stage(&mut record.record, key, self.store, self.connector)?;
        report.pictures_failed += missing;
        let apply = |record| self.source.policy.apply(record, &self.context);
        let whole = (!staged.is_empty()).then(|| record.clone());
        let mut decision = apply(record);
        if let (Decision::Publish { record, .. }, Some(mut whole)) = (&decision, whole) {
            let failed = pictures::make(&staged, record, self.connector, self.reading)?;
            if !failed.is_empty() {
                report.pictures_failed += failed.len() as u64;
                pictures::forget(&mut whole.record, &failed);
                decision = apply(whole);
            }
        }
        match decision {
            Decision::Publish { record, withheld } => {
                report.published += 1;
                for name in withheld {
                    *report.withheld.entry(name).or_default() += 1;
                }
                self.reading.put(&self.links.apply(*record))?;
            }
            Decision::Refuse(why) => {
                let name = refusal_name(&why).to_owned();
                *report.refused.entry(name).or_default() += 1;
                // It may have been published before it was hidden.
                self.reading.delete(&id)?;
            }
        }
        Ok(())
    }
}

/// What a first reading will take, judged on its first records: an order of
/// magnitude. `None` where the source does not let Silene know.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Estimate {
    /// All those of the source, whatever the policy lets out.
    pub records: Option<u64>,
    pub seconds: Option<u64>,
    /// On the disk of Silene, at the most.
    pub bytes: Option<u64>,
}

/// What the store takes for a byte of a published record in JSON, its indexes
/// and the copy it makes while it applies a reading included: 3.6 for 25 801
/// records of a DSpace.
const ROOM: u64 = 4;
/// What the store takes to apply one record, in microseconds: 58 s for
/// 250 000 of them, on the machine of docs/essais/r4.
const APPLIED: u64 = 230;

impl Estimate {
    #[must_use]
    pub fn of(looked: &Looked, source: &Source, now: i64) -> Self {
        let records = if looked.whole {
            Some(looked.read)
        } else {
            looked.announced
        };
        let pictures = |r: &SourceRecord| {
            let mut media = r.record.media.iter();
            media.any(|m| m.kind == MediaKind::LocalFile)
        };
        // Copies of photographs take more than the records, and nobody knows.
        if looked.read == 0 || looked.records.iter().any(pictures) {
            return Self {
                records,
                ..Self::default()
            };
        }
        let context = today(now).map(|today| Context { today });
        let size = |r: &SourceRecord| {
            let found = placed(r.clone(), source);
            let public = source.policy.apply(found, context.as_ref()?).published()?;
            serde_json::to_vec(&public)
                .ok()
                .map(|text| text.len() as u64)
        };
        let published: u64 = looked.records.iter().filter_map(size).sum();
        let seen = looked.records.len() as u64;
        let micros = u64::try_from(looked.took.as_micros()).unwrap_or(u64::MAX);
        let scaled = |part: u64, of: u64| records.map(|all| part.saturating_mul(all) / of.max(1));
        Self {
            records,
            seconds: scaled(micros + looked.read * APPLIED, looked.read)
                .map(|t| t.div_ceil(1_000_000)),
            // Nothing of what was looked at is public: that says nothing.
            bytes: scaled(published * ROOM, seen).filter(|_| published > 0),
        }
    }
}

/// One record of a source, and what the public would see of it.
#[derive(Debug, Clone)]
pub struct Shown {
    /// As the source gives it: for the person who sets it up only.
    pub found: SourceRecord,
    pub decision: Decision,
    /// The photograph of a folder, small, if the public would see it. The
    /// decision cannot cite it: it has no address yet.
    pub thumbnail: Option<Vec<u8>>,
}

/// The first `n` records of a source. Nothing is stored.
pub fn preview(
    source: &Source,
    access: &Access<'_>,
    now: i64,
    n: usize,
) -> Result<Vec<Shown>, Failure> {
    let access = &Access {
        today: today(now),
        ..*access
    };
    let context = Context {
        today: access
            .today
            .ok_or_else(|| Failure::new(Code::BadConfiguration, "clock"))?,
    };
    let connector = open(&source.connection, source.mapping.as_ref(), access)?;
    let mut records = connector.look(n)?.records;
    let rows = connector.unmapped();
    if !rows.is_empty() {
        // As the mapping Silene would propose shows them.
        let mapping = suggest(&rows, Some(source.domain)).mapping();
        records = open(&source.connection, Some(&mapping), access)?
            .look(n)?
            .records;
    }
    Ok(records
        .into_iter()
        .map(|record| {
            let found = placed(record, source);
            let decision = source.policy.apply(found.clone(), &context);
            let thumbnail = shows_pictures(&found, source, &context)
                .then(|| pictures::thumbnail(&found.record, connector.as_ref()))
                .flatten();
            Shown {
                found,
                decision,
                thumbnail,
            }
        })
        .collect())
}

/// Whether the public would see the photographs a record names: asked of the
/// policy itself, with one that has an address.
fn shows_pictures(found: &SourceRecord, source: &Source, context: &Context) -> bool {
    let mut probe = found.clone();
    probe.record.media = vec![Media {
        url: "x".to_owned(),
        kind: MediaKind::Image,
        ..Media::default()
    }];
    let public = source.policy.apply(probe, context).published();
    public.is_some_and(|r| !r.media.is_empty())
}
