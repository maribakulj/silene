//! Looking at a source before anything is published: what it is, then its
//! first records. It takes seconds or a minute, on a thread of its own; the
//! records stay in memory and are read again when they are missing.

use super::{
    draft::{Draft, Found, Shelf},
    finder,
    state::AdminState,
    values,
};
use silene_formats::table::Row;
use silene_model::{Domain, MediaKind, Point, SourceRecord, Visibility};
use silene_policy::{Context, Field, Policy};
use silene_sources::{
    config::{Kind, Source},
    failure::{Code, Failure},
    http::{Cancel, Network},
    profiles::Access,
    sync::{self, Estimate},
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// Enough to judge by; a catalogue on the web is not asked for more.
const FROM_WEB: usize = 60;
/// A file is there: most are read whole, and then the counts are exact.
const FROM_FILE: usize = 5000;
/// The records looked at to list the fields.
const LISTED: usize = 500;
const EXAMPLES: usize = 3;
/// Records whose own pictures are shown.
const PICTURED: usize = 5;

/// One field that the records hold.
#[derive(Debug, Clone)]
pub struct Present {
    pub field: Field,
    pub count: usize,
    pub examples: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Sample {
    pub records: Vec<SourceRecord>,
    /// These are all the records of the source.
    pub whole: bool,
    /// What reading them all will take.
    pub estimate: Estimate,
    pub fields: Vec<Present>,
    /// The collections the records name.
    pub shelves: Vec<Shelf>,
    /// How many records do not say whether the public may see them.
    pub unknown: usize,
    /// The people held back, by the word that ties them.
    pub ties: BTreeMap<String, Tied>,
    /// For a table: its first rows.
    pub rows: Vec<Row>,
    /// Photographs of the first records, small, by their identifier. They are
    /// shown on the private pages only.
    pub pictures: BTreeMap<String, Vec<u8>>,
}

/// People held back until someone says what the word that ties them means.
#[derive(Debug, Clone, Default)]
pub struct Tied {
    pub records: u64,
    /// Some of them, for the person who has to say.
    pub names: Vec<String>,
}

fn ties(records: &[SourceRecord]) -> BTreeMap<String, Tied> {
    let mut out: BTreeMap<String, Tied> = BTreeMap::new();
    for record in records {
        let words: BTreeSet<&String> = record.ties.iter().map(|t| &t.word).collect();
        for word in words {
            out.entry(word.clone()).or_default().records += 1;
        }
        for tie in &record.ties {
            let names = &mut out.entry(tie.word.clone()).or_default().names;
            let name = tie.agent.names.first().map(|n| &n.value);
            if let Some(name) = name.filter(|n| names.len() < EXAMPLES && !names.contains(n)) {
                names.push(name.clone());
            }
        }
    }
    out
}

impl Sample {
    fn new(records: Vec<SourceRecord>, whole: bool, rows: Vec<Row>, today: Point) -> Self {
        let context = Context { today };
        let mut names = Field::all();
        let own: BTreeSet<&String> = records.iter().flat_map(|r| r.record.extra.keys()).collect();
        names.extend(own.into_iter().cloned().map(Field::Extra));
        let mut fields = Vec::new();
        for field in names {
            let mut present = Present {
                field,
                count: 0,
                examples: Vec::new(),
            };
            for record in records.iter().take(LISTED) {
                let held = values::of_field(&record.record, &present.field, &context);
                let pictured = present.field == Field::Images && has_photograph(record);
                present.count += usize::from(pictured || !held.is_empty());
                for text in held {
                    if present.examples.len() < EXAMPLES && !present.examples.contains(&text) {
                        present.examples.push(text);
                    }
                }
            }
            if present.count > 0 {
                fields.push(present);
            }
        }
        let mut shelves: BTreeMap<String, u64> = BTreeMap::new();
        for record in &records {
            for label in record
                .record
                .collections
                .iter()
                .filter_map(|c| c.first_label())
            {
                *shelves.entry(label.to_owned()).or_default() += 1;
            }
        }
        let shelves = shelves.into_iter().map(|(label, n)| Shelf {
            key: None,
            label,
            count: Some(n),
        });
        Self {
            unknown: records
                .iter()
                .filter(|r| r.visibility == Visibility::Unknown)
                .count(),
            shelves: shelves.collect(),
            ties: ties(&records),
            whole,
            estimate: Estimate::default(),
            fields,
            rows,
            records,
            pictures: BTreeMap::new(),
        }
    }
}

/// Whether a record comes with a photograph kept beside it.
pub fn has_photograph(record: &SourceRecord) -> bool {
    let media = &record.record.media;
    media.iter().any(|m| m.kind == MediaKind::LocalFile)
}

pub enum Look {
    Waiting(Duration),
    Failed(Failure),
    Ready(Arc<Sample>),
    /// The draft is not at a point where there are records to look at.
    Nothing,
}

enum State {
    Working,
    Failed(Failure),
    Ready(Arc<Sample>),
}

struct Slot {
    /// What is looked at: another address or another reading of the columns
    /// makes it worthless.
    of: String,
    since: Instant,
    cancel: Cancel,
    state: State,
}

#[derive(Default)]
pub struct Looks {
    slots: Mutex<HashMap<String, Slot>>,
    changed: Condvar,
}

impl Looks {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Slot>> {
        self.slots.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Stops looking, and forgets what was seen.
    pub fn forget(&self, key: &str) {
        if let Some(slot) = self.lock().remove(key) {
            slot.cancel.cancel();
        }
    }

    pub fn stop(&self) {
        for slot in self.lock().values() {
            slot.cancel.cancel();
        }
    }
}

/// What the records depend on.
fn identity(draft: &Draft) -> String {
    match &draft.source {
        Some(s) if draft.is_ready() => {
            serde_json::to_string(&(&s.connection, &s.mapping, s.domain)).unwrap_or_default()
        }
        _ => format!("{} {}", draft.typed, draft.internal),
    }
}

impl AdminState {
    pub(super) fn today(&self) -> Point {
        let now = silene_store::rfc3339(self.store().now());
        now.get(..10)
            .and_then(Point::parse_iso)
            .unwrap_or(Point::year(1970))
    }

    /// What is known of the source of a draft; starts looking if nobody does.
    pub(super) fn look(&self, key: &str, draft: &Draft) -> Look {
        if draft.found.is_some() && !draft.is_ready() {
            return Look::Nothing;
        }
        let of = identity(draft);
        let mut slots = self.0.looks.lock();
        if let Some(slot) = slots.get(key).filter(|s| s.of == of) {
            return match &slot.state {
                State::Working => Look::Waiting(slot.since.elapsed()),
                State::Failed(failure) => Look::Failed(failure.clone()),
                State::Ready(sample) => Look::Ready(sample.clone()),
            };
        }
        let cancel = Cancel::default();
        let slot = Slot {
            of,
            since: Instant::now(),
            cancel: cancel.clone(),
            state: State::Working,
        };
        if let Some(old) = slots.insert(key.to_owned(), slot) {
            old.cancel.cancel();
        }
        drop(slots);
        let (admin, name) = (self.clone(), key.to_owned());
        std::thread::spawn(move || admin.work(&name, &cancel));
        Look::Waiting(Duration::ZERO)
    }

    /// The same, giving a quick answer the time to come: fewer screens.
    pub(super) fn look_a_while(
        &self,
        key: &str,
        limit: Duration,
    ) -> silene_store::Result<Option<(Draft, Look)>> {
        let end = Instant::now() + limit;
        loop {
            let Some(draft) = self.draft(key)? else {
                return Ok(None);
            };
            let look = self.look(key, &draft);
            let left = end.saturating_duration_since(Instant::now());
            if !matches!(look, Look::Waiting(_)) || left.is_zero() {
                return Ok(Some((draft, look)));
            }
            let slots = self.0.looks.lock();
            // Woken at the end of the work, or soon enough if it just ended.
            drop(
                self.0
                    .looks
                    .changed
                    .wait_timeout(slots, left.min(Duration::from_millis(300))),
            );
        }
    }

    fn work(&self, key: &str, cancel: &Cancel) {
        let result = self.find_then_sample(key, cancel);
        let mut slots = self.0.looks.lock();
        if cancel.check().is_ok()
            && let Ok(Some(draft)) = self.draft(key)
            && let Some(slot) = slots.get_mut(key)
        {
            slot.of = identity(&draft);
            slot.state = match result {
                Ok(sample) => State::Ready(Arc::new(sample.unwrap_or_default())),
                Err(failure) => State::Failed(failure),
            };
        }
        self.0.looks.changed.notify_all();
    }

    fn find_then_sample(&self, key: &str, cancel: &Cancel) -> Result<Option<Sample>, Failure> {
        let Some(mut draft) = self.draft(key)? else {
            return Ok(None);
        };
        let network = self.prefs().network;
        let access = self.access(&network, cancel);
        let mut rows = Vec::new();
        let new = draft.found.is_none();
        if new {
            rows = finder::find(key, &mut draft, &access);
            self.keep_rules(key, &mut draft, &rows)?;
            cancel.check()?;
            self.set_draft(key, &draft)?;
        }
        if !draft.is_ready() {
            return Ok(None);
        }
        let mapped = draft.source.as_ref().is_some_and(|s| s.mapping.is_some());
        if !new && (mapped || !draft.examined) {
            let examined = draft.examined;
            rows = finder::examine(&mut draft, &access)?;
            if !examined {
                self.keep_rules(key, &mut draft, &rows)?;
                cancel.check()?;
                self.set_draft(key, &draft)?;
            }
        }
        let Some(source) = &draft.source else {
            return Ok(None);
        };
        let wanted = match source.connection.kind {
            Kind::File | Kind::Folder => FROM_FILE,
            _ => FROM_WEB,
        };
        let connector =
            silene_sources::profiles::open(&source.connection, source.mapping.as_ref(), &access)?;
        let looked = connector.look(wanted)?;
        // At the most: what is public is still being chosen.
        let mut widest = source.clone();
        widest.policy.unknown_visibility_is_public = true;
        let estimate = Estimate::of(&looked, &widest, self.store().now());
        let mut records = looked.records;
        for record in &mut records {
            placed(record, source);
        }
        if records.is_empty() {
            return Err(Code::NothingFound.into());
        }
        let whole = records.len() < wanted;
        let mut sample = Sample::new(records, whole, rows, self.today());
        sample.estimate = estimate;
        sample.pictures = self.pictures(source, &sample.records, &access)?;
        Ok(Some(sample))
    }

    /// The catalogue of a source in force has moved: what was chosen stays.
    fn keep_rules(&self, key: &str, draft: &mut Draft, rows: &[Row]) -> Result<(), Failure> {
        if draft.is_ready()
            && let Some(kept) = self.source(key)?
        {
            draft.keep_rules(&kept.source, rows);
        }
        Ok(())
    }

    fn pictures(
        &self,
        source: &Source,
        records: &[SourceRecord],
        access: &Access<'_>,
    ) -> Result<BTreeMap<String, Vec<u8>>, Failure> {
        if !records.iter().take(PICTURED).any(has_photograph) {
            return Ok(BTreeMap::new());
        }
        // For the eyes of the person who decides, whatever they decide.
        let mut open = source.clone();
        open.policy = Policy {
            fields: [Field::Images].into(),
            unknown_visibility_is_public: true,
            ..Policy::default()
        };
        let shown = sync::preview(&open, access, self.store().now(), PICTURED)?;
        Ok(shown
            .into_iter()
            .filter_map(|s| Some((s.found.record.id, s.thumbnail?)))
            .collect())
    }

    pub(super) fn access<'a>(&'a self, network: &'a Network, cancel: &'a Cancel) -> Access<'a> {
        Access {
            network,
            secrets: &self.0.secrets,
            cancel,
            today: Some(self.today()),
            folders: self.folders(),
            own: Some(&self.0.data),
        }
    }
}

/// A format does not always know its trade.
fn placed(record: &mut SourceRecord, source: &Source) {
    if record.record.domain == Domain::General {
        record.record.domain = source.domain;
    }
}

impl Draft {
    /// The source did not lead to its records.
    pub fn is_lost(&self) -> bool {
        !matches!(self.found, None | Some(Found::Ready))
    }
}
