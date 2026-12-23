#![allow(clippy::unwrap_used)]
use silene_formats::names::{self, entity_id};
use silene_model::*;
use silene_policy::*;
use silene_store::*;
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    },
};
use tempfile::TempDir;

const NOON: i64 = 1_798_027_200; // 2026-12-23T12:00:00Z

struct Bench {
    folder: TempDir,
    store: Store,
    time: Arc<AtomicI64>,
}

fn open(path: &Path, time: &Arc<AtomicI64>) -> Result<Store> {
    let time = time.clone();
    Store::open_with_clock(path, Arc::new(move || time.load(Ordering::SeqCst)))
}

impl Bench {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let time = Arc::new(AtomicI64::new(NOON));
        let store = open(&folder.path().join("silene.db"), &time).unwrap();
        store.set_serving(true).unwrap();
        Self {
            folder,
            store,
            time,
        }
    }

    fn wait(&self, seconds: i64) {
        self.time.fetch_add(seconds, Ordering::SeqCst);
    }

    fn full(&self, source: &str, records: &[Record]) -> SourceState {
        let mut r = self.store.begin(source, Mode::Full, 1).unwrap();
        for record in records {
            r.put(&public(record.clone())).unwrap();
        }
        r.commit(None, true).unwrap()
    }

    fn ids(&self, query: Query) -> Vec<String> {
        let page = self.store.search(&query).unwrap();
        page.hits
            .into_iter()
            .map(|h| h.item.record.id.clone())
            .collect()
    }

    fn found(&self, text: &str) -> Vec<String> {
        self.ids(Query {
            text: Some(text.to_owned()),
            limit: 100,
            ..Query::default()
        })
    }
}

fn public(record: Record) -> PublicRecord {
    let policy = Policy {
        fields: Field::all().into_iter().collect(),
        ..Policy::default()
    };
    let context = Context {
        today: Point::year(2026),
    };
    policy
        .apply(SourceRecord::new(record, Visibility::Public), &context)
        .published()
        .unwrap()
}

fn titled(id: &str, title: &str) -> Record {
    Record {
        id: id.to_owned(),
        titles: vec![Title {
            text: title.into(),
            ..Title::default()
        }],
        ..Record::default()
    }
}

fn painting(id: &str, title: &str, maker: &str, date: &str, material: &str) -> Record {
    let mut r = titled(id, title);
    r.kind = Kind::HumanMadeObject;
    r.domain = Domain::Museum;
    r.materials = vec![Concept::label(material)];
    let making = r.event_mut(EventKind::Production);
    making.date = Some(DateSpan::parse(date));
    making.participations.push(Participation {
        agent: Agent::named(maker),
        role: Role::Creator,
        ..Participation::default()
    });
    r
}

fn note(mut r: Record, text: &str) -> Record {
    r.notes.push(Note {
        text: text.into(),
        ..Note::default()
    });
    r
}

#[test]
fn what_is_unchanged_keeps_its_date() {
    let b = Bench::new();
    b.full("musee", &[titled("1", "Un"), titled("2", "Deux")]);
    let first = b.store.get("musee_1").unwrap().unwrap().updated;
    assert_eq!(first, rfc3339(NOON + 1));
    b.wait(60);
    let state = b.full("musee", &[titled("1", "Un"), titled("2", "Deux bis")]);
    assert_eq!(state.records, 2);
    assert_eq!(state.last_success, Some(rfc3339(NOON + 60)));
    assert_eq!(b.store.get("musee_1").unwrap().unwrap().updated, first);
    let two = b.store.get("musee_2").unwrap().unwrap();
    assert_eq!(two.updated, rfc3339(NOON + 61));
    assert_eq!(two.record.title().unwrap().value, "Deux bis");
}

#[test]
fn a_reading_that_stops_changes_nothing() {
    let b = Bench::new();
    b.full("a", &[titled("1", "Un")]);
    let mut r = b.store.begin("a", Mode::Full, 1).unwrap();
    r.put(&public(titled("9", "Neuf"))).unwrap();
    assert!(matches!(
        b.store.begin("a", Mode::Full, 1),
        Err(Error::Busy)
    ));
    b.store.begin("b", Mode::Full, 1).unwrap();
    drop(r);
    assert_eq!(b.found("neuf"), [""; 0]);
    assert_eq!(b.found("un"), ["1"]);
    // Nothing is left beside the store, even after a crash.
    let path = b.folder.path().join("silene.db");
    std::fs::write(b.folder.path().join("silene.db.reading-a"), "cut short").unwrap();
    assert!(matches!(open(&path, &b.time), Err(Error::InUse)));
    let Bench {
        folder,
        store,
        time,
    } = b;
    drop(store);
    let again = open(&path, &time).unwrap();
    assert!(!folder.path().join("silene.db.reading-a").exists());
    assert_eq!(again.source_state("a").unwrap().unwrap().records, 1);
}

/// A program being started holds, for a moment, a copy of every file open here.
#[test]
fn a_closed_store_opens_again_while_programs_start() {
    let b = Bench::new();
    let path = b.folder.path().join("silene.db");
    let mut store = b.store;
    let over = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|threads| {
        for _ in 0..3 {
            threads.spawn(|| {
                while !over.load(Ordering::SeqCst) {
                    std::process::Command::new(std::env::current_exe().unwrap())
                        .arg("--list")
                        .output()
                        .unwrap();
                }
            });
        }
        let mut refused = 0;
        for _ in 0..300 {
            assert!(matches!(open(&path, &b.time), Err(Error::InUse)));
            drop(store);
            store = loop {
                match open(&path, &b.time) {
                    Ok(store) => break store,
                    Err(_) => refused += 1,
                }
            };
        }
        over.store(true, Ordering::SeqCst);
        assert_eq!(refused, 0);
    });
}

#[test]
fn a_newer_store_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("silene.db");
    drop(Store::open(&path).unwrap());
    let db = rusqlite::Connection::open(&path).unwrap();
    db.pragma_update(None, "user_version", 99).unwrap();
    drop(db);
    assert!(matches!(
        Store::open(&path),
        Err(Error::TooNew { found: 99, .. })
    ));
}

#[test]
fn losing_most_records_asks_for_a_word() {
    let b = Bench::new();
    let many: Vec<Record> = (0..40).map(|i| titled(&i.to_string(), "Vue")).collect();
    b.full("a", &many);
    let mut r = b.store.begin("a", Mode::Full, 1).unwrap();
    r.put(&public(many[0].clone())).unwrap();
    assert!(matches!(
        r.commit(None, false),
        Err(Error::Shrunk { old: 40, new: 1 })
    ));
    assert_eq!(b.found("vue").len(), 40);
    assert_eq!(r.commit(None, true).unwrap().records, 1);
    assert!(r.commit(None, true).is_err());
    assert_eq!(b.found("vue").len(), 1);
}

#[test]
fn only_what_was_served_leaves_a_trace() {
    let b = Bench::new();
    b.store.set_serving(false).unwrap();
    b.full("a", &[titled("1", "Un"), titled("2", "Deux")]);
    b.full("a", &[titled("1", "Un")]);
    assert_eq!(b.store.change("a_2").unwrap(), None);
    b.store.set_serving(true).unwrap();
    b.wait(10);
    b.store.forget_source("a").unwrap();
    assert_eq!(b.store.source_state("a").unwrap(), None);
    let gone = b.store.change("a_1").unwrap();
    assert!(matches!(gone, Some(Change::Deleted { ref at, .. }) if *at == rfc3339(NOON + 11)));
    assert_eq!(b.store.get("a_1").unwrap(), None);
    // It comes back: no longer deleted.
    b.full("a", &[titled("1", "Un")]);
    let all = b
        .store
        .changes(None, None, &Among::default(), None, 100)
        .unwrap();
    assert!(matches!(all.changes[..], [Change::Present(_)]));
}

#[test]
fn a_closed_source_shows_nothing_and_tells_no_deletion() {
    let b = Bench::new();
    let three = [
        titled("1", "Zqphare"),
        titled("2", "Zqquai"),
        titled("3", "Zqport"),
    ];
    b.full("a", &three);
    b.full("b", &[titled("1", "Autre")]);
    b.wait(100);
    let before = b.store.withdrawals();
    b.store.close_source("a").unwrap();
    // Again, it changes nothing.
    b.store.close_source("a").unwrap();
    b.store.close_source("never").unwrap();
    assert!(b.store.withdrawals() > before);
    let state = b.store.source_state("a").unwrap().unwrap();
    assert_eq!((state.records, state.closed), (0, Some(3)));
    assert_eq!(state.last_success, Some(rfc3339(NOON)));
    assert_eq!(state.cursor, None);
    let traces = |b: &Bench| {
        // Windows lets nobody read the locks, which hold no text.
        let bytes = std::fs::read_dir(b.folder.path())
            .unwrap()
            .map(|f| f.unwrap().path())
            .filter(|p| {
                let name = p.to_string_lossy();
                !name.ends_with("-shm") && !name.ends_with(".lock")
            })
            .flat_map(|p| std::fs::read(p).unwrap());
        let text = String::from_utf8_lossy(&bytes.collect::<Vec<_>>()).to_lowercase();
        text.contains("zqphare")
    };
    assert!(!traces(&b), "nothing of the records stays in the files");
    assert_eq!(b.found("zqphare"), [""; 0]);
    assert_eq!(b.store.sources().unwrap(), [("b".to_owned(), 1)]);
    // Whether there was such a record is not said.
    for id in ["a_1", "a_99"] {
        assert!(matches!(b.store.change(id), Err(Error::SourceClosed)));
        assert_eq!(b.store.get(id).unwrap(), None);
    }
    let list = |from: Option<&str>, set: Option<&Set>| {
        let among = Among {
            set,
            ..Among::default()
        };
        let page = b.store.changes(from, None, &among, None, 100)?;
        Ok::<_, Error>(page.changes.iter().map(told).collect::<Vec<_>>())
    };
    assert_eq!(list(None, None).unwrap(), ["b_1"]);
    let alone = Set::Source("a".to_owned());
    assert!(matches!(list(None, Some(&alone)), Err(Error::SourceClosed)));

    b.wait(100);
    let since = rfc3339(b.store.now());
    assert!(matches!(
        b.store.begin("a", Mode::Incremental, 1),
        Err(Error::FullNeeded)
    ));
    // A list that lost everything asks for a word, and opens nothing.
    let mut r = b.store.begin("a", Mode::Full, 1).unwrap();
    let nothing = r.commit(None, false);
    assert!(matches!(nothing, Err(Error::Shrunk { old: 3, new: 0 })));
    drop(r);
    assert!(matches!(b.store.change("a_1"), Err(Error::SourceClosed)));

    // Read again, it opens; only what is really gone is told as deleted.
    let state = b.full("a", &three[..2]);
    assert_eq!((state.records, state.closed), (2, None));
    assert_eq!(b.found("zqphare"), ["1"]);
    // Whoever listed the changes in the meantime receives them all.
    assert_eq!(list(Some(&since), None).unwrap(), ["a_1", "a_2", "-a_3"]);
    assert_eq!(b.store.change("a_99").unwrap(), None);
}

#[test]
fn a_store_made_before_sources_could_be_closed_still_opens() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("silene.db");
    let old = rusqlite::Connection::open(&path).unwrap();
    old.execute_batch(include_str!("../src/schema.sql"))
        .unwrap();
    old.execute_batch(
        "INSERT INTO sources VALUES ('a', 0, 5, 'here', 1); PRAGMA user_version = 1;",
    )
    .unwrap();
    drop(old);
    let store = Store::open(&path).unwrap();
    let state = store.source_state("a").unwrap().unwrap();
    assert_eq!(
        (state.closed, state.cursor.as_deref()),
        (None, Some("here"))
    );
    store.close_source("a").unwrap();
    assert_eq!(store.source_state("a").unwrap().unwrap().closed, Some(0));
}

#[test]
fn a_closed_source_that_is_removed_is_told_as_deleted() {
    let b = Bench::new();
    b.full("a", &[titled("1", "Un")]);
    b.store.close_source("a").unwrap();
    let all = || b.store.changes(None, None, &Among::default(), None, 100);
    assert!(matches!(all(), Err(Error::SourceClosed)), "nothing is left");
    // Closed to the public meanwhile, it is still told: the public saw it.
    b.store.set_serving(false).unwrap();
    b.full("a", &[titled("1", "Un")]);
    b.store.close_source("a").unwrap();
    b.store.forget_source("a").unwrap();
    assert_eq!(b.store.source_state("a").unwrap(), None);
    let told: Vec<_> = all().unwrap().changes.iter().map(told).collect();
    assert_eq!(told, ["-a_1"]);
}

#[test]
fn a_hidden_record_is_brought_back_by_no_reading() {
    let b = Bench::new();
    let three = || {
        [
            titled("1", "Zqphare"),
            titled("2", "Zqquai"),
            titled("3", "Zqport"),
        ]
    };
    b.full("a", &three());
    b.wait(100);
    // One is under way, and holds it already.
    let mut under_way = b.store.begin("a", Mode::Full, 1).unwrap();
    for record in three() {
        under_way.put(&public(record)).unwrap();
    }
    let before = b.store.withdrawals();
    b.store.hide("a", "1", Some("A family asks")).unwrap();
    assert!(b.store.withdrawals() > before);
    let gone = |b: &Bench| {
        assert_eq!(b.found("zqphare"), [""; 0]);
        assert_eq!(b.store.get("a_1").unwrap(), None);
        assert_eq!(b.store.source_state("a").unwrap().unwrap().records, 2);
        let told = b.store.change("a_1").unwrap().map(|c| told(&c));
        assert_eq!(told.as_deref(), Some("-a_1"));
    };
    gone(&b);
    let telling = telling(&b, "zqphare");
    assert!(telling.iter().all(|f| f.contains("reading")), "{telling:?}");
    assert_eq!(under_way.commit(None, false).unwrap().records, 2);
    drop(under_way);
    gone(&b);

    // Neither one that was interrupted, nor a change of the record.
    let mut kept = b.store.begin("a", Mode::Incremental, 1).unwrap();
    kept.put(&public(titled("1", "Zqphare again"))).unwrap();
    kept.checkpoint("here").unwrap();
    kept.keep();
    let resumed = b.store.resume("a", Mode::Incremental, 1).unwrap();
    let (mut resumed, _) = resumed.unwrap();
    resumed.commit(Some("cursor".to_owned()), false).unwrap();
    drop(resumed);
    gone(&b);
    // Hidden twice, it keeps its date, and its reason unless another is given.
    b.wait(100);
    b.store.hide("a", "1", None).unwrap();
    let [hidden] = &b.store.hidden().unwrap()[..] else {
        panic!("one")
    };
    assert_eq!(
        (&*hidden.id, &*hidden.record, hidden.reason.as_deref()),
        ("a_1", "1", Some("A family asks"))
    );
    assert_eq!(hidden.since, rfc3339(NOON + 100));

    // Shown again, everything has to be read for it to come back.
    b.store.show("a_1").unwrap();
    assert_eq!(b.store.hidden().unwrap(), []);
    let state = b.store.source_state("a").unwrap().unwrap();
    assert_eq!((state.records, state.cursor), (2, None));
    b.full("a", &three());
    assert_eq!(b.found("zqphare"), ["1"]);
}

#[test]
fn a_record_can_be_hidden_whatever_the_state_of_its_source() {
    let b = Bench::new();
    // Before it was ever read.
    b.store.hide("a", "1", None).unwrap();
    assert_eq!(b.store.change("a_1").unwrap(), None);
    b.full("a", &[titled("1", "Un"), titled("2", "Deux")]);
    assert_eq!(b.found("un"), [""; 0]);
    assert_eq!(b.store.change("a_1").unwrap(), None, "nobody saw it");
    // While it is closed.
    b.store.close_source("a").unwrap();
    b.store.hide("a", "2", None).unwrap();
    let told = b.store.change("a_2").unwrap().map(|c| told(&c));
    assert_eq!(told.as_deref(), Some("-a_2"));
    let all = [titled("1", "Un"), titled("2", "Deux"), titled("3", "Trois")];
    assert_eq!(b.full("a", &all).records, 1);
    // Its source removed, then given again under the same name.
    b.store.forget_source("a").unwrap();
    assert_eq!(b.full("a", &all).records, 1);

    assert!(matches!(
        b.store.hide("a", " ", None),
        Err(Error::BadRequest(_))
    ));
    for n in 0..silene_store::MAX_HIDDEN - 2 {
        b.store.hide("a", &format!("x{n}"), None).unwrap();
    }
    assert!(matches!(
        b.store.hide("a", "3", None),
        Err(Error::TooManyHidden)
    ));
    b.store.hide("a", "2", Some("known")).unwrap();
    b.store.hide("b", "3", None).unwrap();
}

#[test]
fn a_hidden_record_remembers_whether_its_source_held_it() {
    let b = Bench::new();
    b.full("a", &[titled("1", "Un"), titled("2", "Deux")]);
    for record in ["1", "2", "ahead"] {
        b.store.hide("a", record, None).unwrap();
        b.store.hide("a", record, None).unwrap();
    }
    let met = |b: &Bench| {
        let hidden = b.store.hidden().unwrap().into_iter();
        let mut met: Vec<_> = hidden.filter(|h| h.met).map(|h| h.record).collect();
        met.sort();
        met
    };
    assert_eq!(met(&b), ["1", "2"]);
    b.store
        .set_met("a", &["1".to_owned()].into(), false)
        .unwrap();
    assert_eq!(met(&b), ["2"]);
    b.store.close_source("a").unwrap();
    b.store.hide("a", "3", None).unwrap();
    assert_eq!(met(&b), ["2", "3"]);

    // Written by a Silene that did not know.
    let old =
        r#"{"id":"a_1","source":"a","record":"1","since":"2026-12-22T10:00:00Z","reason":null}"#;
    let old: silene_store::Hidden = serde_json::from_str(old).unwrap();
    assert!(old.met);
}

#[test]
fn what_was_hidden_is_read_from_a_store_that_cannot_be_opened() {
    let b = Bench::new();
    b.full("a", &[titled("1", "Un"), titled("2", "Deux")]);
    b.store.hide("a", "1", Some("A family asks")).unwrap();
    let path = b.folder.path().join("copy.db");
    b.store.backup_to(&path).unwrap();
    let kept = b.store.hidden().unwrap();
    assert_eq!(silene_store::hidden_in(&path).unwrap(), kept);

    let db = rusqlite::Connection::open(&path).unwrap();
    let sql = "SELECT rootpage FROM sqlite_schema WHERE type = 'index' AND rootpage > 0 LIMIT 1";
    let page: usize = db.query_row(sql, [], |r| r.get(0)).unwrap();
    let size: usize = db.query_row("PRAGMA page_size", [], |r| r.get(0)).unwrap();
    // As the version before wrote it.
    db.execute_batch("ALTER TABLE hidden DROP COLUMN met")
        .unwrap();
    drop(db);
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[(page - 1) * size..page * size].fill(0xff);
    std::fs::write(&path, bytes).unwrap();
    assert_eq!(silene_store::hidden_in(&path).unwrap(), kept);

    std::fs::write(&path, "a disk that dies".repeat(1000)).unwrap();
    assert!(silene_store::hidden_in(&path).is_err());
    std::fs::write(&path, "").unwrap();
    assert!(silene_store::hidden_in(&path).is_err());
}

/// The identifier, after a dash when it is said to be deleted.
fn told(change: &Change) -> String {
    match change {
        Change::Present(item) => item.id.clone(),
        Change::Deleted { id, .. } => format!("-{id}"),
    }
}

#[test]
fn incremental_readings_add_and_remove() {
    let b = Bench::new();
    b.full(
        "a",
        &[titled("1", "Un"), titled("2", "Deux"), titled("3", "Trois")],
    );
    let mut r = b.store.begin("a", Mode::Incremental, 1).unwrap();
    r.delete("1").unwrap();
    r.delete("absent").unwrap();
    r.put(&public(titled("2", "Deux"))).unwrap();
    r.put(&public(titled("4", "Quatre"))).unwrap();
    r.put(&public(titled("5", "Cinq"))).unwrap();
    r.delete("5").unwrap();
    let state = r.commit(Some("2026-12-23".to_owned()), false).unwrap();
    assert_eq!(state.records, 3);
    assert_eq!(state.cursor.as_deref(), Some("2026-12-23"));
    drop(r);
    let all = b.ids(Query {
        limit: 10,
        ..Query::default()
    });
    assert_eq!(all, ["2", "4", "3"]);
    // Records an older policy let through are only corrected by a full reading.
    assert!(matches!(
        b.store.begin("a", Mode::Incremental, 2),
        Err(Error::FullNeeded)
    ));
    assert!(b.store.begin("a", Mode::Full, 2).is_ok());
}

#[test]
fn words_match_whatever_their_case_and_accents() {
    let b = Bench::new();
    b.full(
        "a",
        &[
            note(titled("1", "Nature morte"), "Une étude d’après Chardin"),
            note(titled("2", "Étude de nu"), "Fusain"),
            titled("3", "L'Œuvre au noir"),
            titled("4", "富士山 赤富士"),
            {
                let mut r = titled("5", "Vase");
                r.identifiers.push(Identifier {
                    value: "1987.12.3".to_owned(),
                    ..Identifier::default()
                });
                r
            },
            {
                let mut r = titled("6", "Coupe");
                r.identifiers.push(Identifier {
                    value: "1987.3.12".to_owned(),
                    ..Identifier::default()
                });
                r
            },
        ],
    );
    assert_eq!(b.found("ETUDE"), ["2", "1"], "the title weighs more");
    assert_eq!(b.found("étude chardin"), ["1"], "all words must match");
    assert_eq!(b.found("etude OR fusain"), [""; 0], "no operator");
    assert_eq!(b.found("l’étude"), ["2", "1"]);
    assert_eq!(b.found("oeuvre"), ["3"]);
    assert_eq!(b.found("ŒUVRE"), ["3"]);
    assert_eq!(b.found("富士"), ["4"]);
    assert_eq!(b.found("1987.12.3"), ["5"]);
    assert_eq!(b.found("\"*()"), [""; 0]);
    let title = |t: &str| {
        b.ids(Query {
            title: Some(t.to_owned()),
            limit: 10,
            ..Query::default()
        })
    };
    assert_eq!(title("etude"), ["2"]);
    let page = b
        .store
        .search(&Query {
            text: Some("etude".to_owned()),
            limit: 10,
            ..Query::default()
        })
        .unwrap();
    let (text, marks) = page.hits[1].snippet.clone().unwrap();
    assert_eq!(&text[marks[0].0..marks[0].1], "étude");
}

fn gallery(b: &Bench) {
    b.full(
        "a",
        &[
            painting("1", "Marine", "Eugène Boudin", "1865", "huile"),
            painting("2", "Plage", "Eugène Boudin", "1870-1875", "Huile"),
            painting("3", "Iris", "Claude Monet", "1914", "huile"),
            painting("4", "Buste", "Auguste Rodin", "vers 1880", "bronze"),
            painting("5", "Amphore", "Anonyme", "500 av. J.-C.", "terre cuite"),
        ],
    );
}

#[test]
fn facets_count_what_each_choice_would_give() {
    let b = Bench::new();
    gallery(&b);
    let query = Query {
        filters: vec![(Facet::Material, vec!["HUILE".to_owned()])],
        from_year: Some(1800),
        facets: vec![Facet::Material, Facet::Maker, Facet::Domain],
        facet_size: 10,
        limit: 10,
        sort: Sort::Oldest,
        ..Query::default()
    };
    let page = b.store.search(&query).unwrap();
    assert_eq!(page.total, 3);
    let shown = |f: Facet| -> Vec<(&str, u64)> {
        page.facets[&f]
            .iter()
            .map(|v| (v.label.as_str(), v.count))
            .collect()
    };
    assert_eq!(shown(Facet::Material), [("huile", 3), ("bronze", 1)]);
    assert_eq!(
        shown(Facet::Maker),
        [("Eugène Boudin", 2), ("Claude Monet", 1)]
    );
    assert_eq!(shown(Facet::Domain), [("museum", 3)]);
    assert_eq!(b.ids(query.clone()), ["1", "2", "3"]);
    let newest = Query {
        sort: Sort::Newest,
        filters: Vec::new(),
        from_year: None,
        ..query.clone()
    };
    assert_eq!(b.ids(newest.clone()), ["3", "4", "2", "1", "5"]);
    // The same numbers without any condition, from the running counts.
    let all = b.store.search(&newest).unwrap();
    assert_eq!(all.total, 5);
    assert_eq!(all.facets[&Facet::Material][0].count, 3);
    let between = |from, to| {
        b.ids(Query {
            from_year: Some(from),
            to_year: Some(to),
            limit: 10,
            ..Query::default()
        })
    };
    assert_eq!(between(1872, 1880), ["4", "2"]);
    assert_eq!(between(-600, 0), ["5"]);
    let nothing = b.store.search(&Query {
        offset: MAX_DEPTH,
        limit: 1,
        ..Query::default()
    });
    assert!(matches!(nothing, Err(Error::BadRequest(_))));
}

#[test]
fn pages_follow_each_other() {
    let b = Bench::new();
    let many: Vec<Record> = (0..250)
        .map(|i| titled(&format!("{i:03}"), &format!("Vue {}", i % 7)))
        .collect();
    b.full("a", &many);
    for sort in [
        Sort::Relevance,
        Sort::Title,
        Sort::Oldest,
        Sort::Newest,
        Sort::RecentlyUpdated,
    ] {
        for text in [None, Some("vue".to_owned())] {
            let mut seen = std::collections::BTreeSet::new();
            for offset in (0..250).step_by(40) {
                seen.extend(b.ids(Query {
                    text: text.clone(),
                    sort,
                    offset,
                    limit: 40,
                    ..Query::default()
                }));
            }
            assert_eq!(seen.len(), 250, "{sort:?}");
        }
    }
}

#[test]
fn entities_join_the_records_that_cite_them() {
    let b = Bench::new();
    let viaf = "http://viaf.org/viaf/9847974";
    let mut one = painting("1", "Ruy Blas", "Hugo, Victor", "1838", "encre");
    one.events[0].participations[0].agent.ids = vec![viaf.to_owned()];
    let mut two = titled("2", "Portrait de Victor Hugo");
    two.subjects.push(Subject {
        kind: SubjectKind::Agent {
            agent: Agent {
                ids: vec!["https://viaf.org/viaf/9847974/".to_owned()],
                ..Agent::named("Victor Hugo (1802-1885)")
            },
        },
        depicted: true,
    });
    b.full("a", &[one, two.clone()]);
    let id = entity_id(EntityKind::Agent, &[viaf.to_owned()], None).unwrap();
    let hugo = b.store.entity(&id).unwrap().unwrap();
    assert_eq!(hugo.count, 2);
    assert_eq!(hugo.labels.len(), 2);
    let citing = b.store.citing(&id, 0, 10).unwrap();
    assert_eq!(citing.total, 2);
    assert_eq!(citing.hits[0].item.id, "a_2");
    // The spelling of a record that goes, goes with it.
    b.full("a", &[two]);
    let hugo = b.store.entity(&id).unwrap().unwrap();
    assert_eq!(
        (hugo.count, hugo.labels),
        (1, vec!["Victor Hugo (1802-1885)".to_owned()])
    );
    b.full("a", &[]);
    assert_eq!(b.store.entity(&id).unwrap(), None);
    assert_eq!(b.store.suggest("hug", 10).unwrap(), []);
}

#[test]
fn suggestions_complete_any_word_of_a_name() {
    let b = Bench::new();
    gallery(&b);
    let say = |typed: &str| -> Vec<(Facet, String, u64)> {
        b.store
            .suggest(typed, 10)
            .unwrap()
            .into_iter()
            .filter_map(|s| match s {
                Suggestion::Value { facet, value } => Some((facet, value.label, value.count)),
                Suggestion::Record { .. } => None,
            })
            .collect()
    };
    assert_eq!(say("BOU"), [(Facet::Maker, "Eugène Boudin".to_owned(), 2)]);
    assert_eq!(say("eugene b").len(), 1);
    assert_eq!(say("hui"), [(Facet::Material, "huile".to_owned(), 3)]);
    assert_eq!(say("museu"), []);
    assert_eq!(say("*"), []);
}

#[test]
fn suggestions_complete_titles() {
    let b = Bench::new();
    b.full(
        "a",
        &[
            titled("1", "Vue du port de Brest"),
            titled("2", "Port de pêche"),
            titled("3", "PORT DE PÊCHE"),
            note(titled("4", "Brume"), "Un port"),
            painting("5", "Barques", "Portail, Jacques", "1740", "sanguine"),
        ],
    );
    let say = |typed: &str, limit| -> Vec<String> {
        let found = b.store.suggest(typed, limit).unwrap().into_iter();
        found
            .map(|s| match s {
                Suggestion::Value { value, .. } => value.label,
                Suggestion::Record { id, title } => format!("{id} {title}"),
            })
            .collect()
    };
    // Those that start so come first, and one title stands for its equals.
    assert_eq!(
        say("por", 10),
        [
            "Portail, Jacques",
            "a_2 Port de pêche",
            "a_1 Vue du port de Brest"
        ]
    );
    assert_eq!(say("por", 2), ["Portail, Jacques", "a_2 Port de pêche"]);
    assert_eq!(say("brest", 1), ["a_1 Vue du port de Brest"]);
    assert_eq!(say("port de pe", 10), ["a_2 Port de pêche"]);
}

#[test]
fn singular_and_plural_answer_each_other_the_word_typed_first() {
    let b = Bench::new();
    b.full(
        "a",
        &[
            titled("1", "Peintures murales"),
            note(titled("2", "Coupe"), "Fragments de peinture"),
            titled("3", "Peinture sur verre"),
            titled("4", "Tableaux flamands"),
            titled("5", "Un tableau flamand"),
            titled("6", "Cour de ferme"),
            titled("7", "Cours de dessin"),
            titled("8", "Arts-et-métiers"),
        ],
    );
    assert_eq!(b.found("peinture"), ["3", "2", "1"]);
    assert_eq!(b.found("PEINTURES"), ["1", "3", "2"]);
    assert_eq!(b.found("tableau flamand"), ["5", "4"]);
    // Words that both change, or only one of them.
    assert_eq!(b.found("tableaux flamand").len(), 2);
    assert_eq!(b.found("cours"), ["7"]);
    assert_eq!(b.found("cour"), ["6"]);
    // In one piece, as it is written.
    assert_eq!(b.found("arts-et-métiers"), ["8"]);
    assert_eq!(b.found("arts-et-métier"), [""; 0]);
    let query = |title: bool, sort| Query {
        text: (!title).then(|| "peintures".to_owned()),
        title: title.then(|| "peintures".to_owned()),
        sort,
        limit: 10,
        ..Query::default()
    };
    assert_eq!(b.ids(query(true, Sort::Relevance)), ["1", "3"]);
    assert_eq!(b.ids(query(false, Sort::Title)).len(), 3);
    let page = b.store.search(&query(false, Sort::Relevance)).unwrap();
    let (text, marks) = page.hits[2].snippet.clone().unwrap();
    assert_eq!(&text[marks[0].0..marks[0].1], "peinture");
    // Both forms leave the index with their record.
    b.full("a", &[titled("9", "Vase")]);
    assert_eq!(b.found("peinture"), [""; 0]);
}

/// Many records share a word: what is kept in memory for them must follow the
/// store, and give what a plain reading gives.
#[test]
fn answers_kept_in_memory_follow_every_change() {
    let b = Bench::new();
    let many = |maker: &str| -> Vec<Record> {
        (0..6_000)
            .map(|n| {
                let material = if n % 3 == 0 { "huile" } else { "encre" };
                let title = format!("Vue numéro {n}");
                painting(&n.to_string(), &title, maker, "1838", material)
            })
            .collect()
    };
    b.full("a", &many("Hugo"));
    let ask = |offset| {
        let page = b.store.search(&Query {
            text: Some("vues".to_owned()),
            offset,
            limit: 100,
            facets: vec![Facet::Material, Facet::Maker],
            facet_size: 10,
            ..Query::default()
        });
        page.unwrap()
    };
    let values = |page: &Page, facet| -> Vec<(String, u64)> {
        let values = page.facets[&facet].iter();
        values.map(|v| (v.label.clone(), v.count)).collect()
    };
    let mut seen = std::collections::BTreeSet::new();
    for offset in (0..6_000).step_by(100) {
        let page = ask(offset);
        assert_eq!(page.total, 6_000);
        seen.extend(page.hits.into_iter().map(|h| h.item.id));
    }
    assert_eq!(seen.len(), 6_000);
    let page = ask(0);
    assert_eq!(
        values(&page, Facet::Material),
        [("encre".to_owned(), 4_000), ("huile".to_owned(), 2_000)]
    );
    let mut r = b.store.begin("a", Mode::Incremental, 1).unwrap();
    r.delete("0").unwrap();
    r.put(&public(painting("1", "Vue", "Sand", "1838", "huile")))
        .unwrap();
    r.commit(None, false).unwrap();
    drop(r);
    let page = ask(0);
    assert_eq!(page.total, 5_999);
    assert_eq!(
        values(&page, Facet::Material),
        [("encre".to_owned(), 3_999), ("huile".to_owned(), 2_000)]
    );
    assert_eq!(
        values(&page, Facet::Maker),
        [("Hugo".to_owned(), 5_998), ("Sand".to_owned(), 1)]
    );
    b.store.forget_source("a").unwrap();
    assert_eq!(ask(0).total, 0);
}

fn harvest(b: &Bench, from: Option<&str>, until: Option<&str>, set: Option<&Set>) -> Vec<String> {
    let among = Among {
        set,
        ..Among::default()
    };
    listed(b, from, until, &among)
}

fn listed(b: &Bench, from: Option<&str>, until: Option<&str>, among: &Among) -> Vec<String> {
    let (mut out, mut resume) = (Vec::new(), None);
    loop {
        let page = b
            .store
            .changes(from, until, among, resume.as_deref(), 7)
            .unwrap();
        for change in page.changes {
            out.push(match change {
                Change::Present(p) => p.id,
                Change::Deleted { id, .. } => format!("-{id}"),
            });
        }
        match page.next {
            Some(next) => resume = Some(next),
            None => return out,
        }
    }
}

#[test]
fn the_change_list_is_whole_and_ordered() {
    let b = Bench::new();
    let of = |ids: std::ops::Range<u32>, title: &str| -> Vec<Record> {
        ids.map(|i| {
            let mut r = titled(&i.to_string(), title);
            r.collections = vec![Concept::label(if i % 2 == 0 { "Pairs" } else { "Impairs" })];
            r
        })
        .collect()
    };
    b.full("a", &of(0..20, "A"));
    b.wait(100);
    b.full("b", &of(0..10, "B"));
    b.wait(100);
    b.full("a", &of(0..14, "A"));
    assert_eq!(harvest(&b, None, None, None).len(), 30);
    let second = rfc3339(NOON + 101);
    let third = rfc3339(NOON + 201);
    let recent = harvest(&b, Some(&second), None, None);
    assert_eq!(recent.len(), 16);
    assert_eq!(
        recent[10..],
        ["-a_14", "-a_15", "-a_16", "-a_17", "-a_18", "-a_19"]
    );
    assert_eq!(harvest(&b, Some(&second), Some(&second), None).len(), 10);
    assert_eq!(
        harvest(&b, Some(&third), None, Some(&Set::Source("b".into()))),
        [""; 0]
    );
    let odd = Set::Collection("impairs".to_owned());
    assert_eq!(harvest(&b, None, None, Some(&odd)).len(), 15);
    assert_eq!(
        harvest(&b, Some(&third), None, Some(&odd)),
        ["-a_15", "-a_17", "-a_19"]
    );
    assert_eq!(b.store.earliest_change().unwrap(), Some(rfc3339(NOON + 1)));
    for bad in ["x", "1.r", "-1.r.0", "1.z.1", "1.r.-2"] {
        assert!(
            b.store
                .changes(None, None, &Among::default(), Some(bad), 5)
                .is_err(),
            "{bad}"
        );
    }
    let sets = b.store.collections().unwrap();
    assert_eq!(sets[0].slug, "impairs");
    assert_eq!(sets[0].count, 12);
}

#[test]
fn an_archive_keeps_its_order() {
    let b = Bench::new();
    let part = |id: &str, title: &str, of: &str| {
        let mut r = titled(id, title);
        r.relations.push(Relation::PartOf {
            link: Link {
                record_id: Some(of.to_owned()),
                ..Link::default()
            },
        });
        r
    };
    let all = |second: &str| {
        vec![
            titled("fonds/1", "Fonds"),
            part("z", "Correspondance", "fonds/1"),
            part("b", second, "fonds/1"),
            part("a", "Comptes", "fonds/1"),
        ]
    };
    b.full("arch", &all("Plans"));
    b.full("arch", &all("Plans et cartes"));
    let top = public_id("arch", "fonds/1");
    let parts = b.store.children(&top, 0, 10).unwrap();
    let ids: Vec<&str> = parts
        .hits
        .iter()
        .map(|h| h.item.record.id.as_str())
        .collect();
    assert_eq!((parts.total, ids), (3, vec!["z", "b", "a"]));
    let links = b.store.resolve("arch", &["fonds/1", "hidden"]).unwrap();
    assert_eq!(links, [Some((top, "Fonds".to_owned())), None]);
}

#[test]
fn what_is_withdrawn_leaves_the_file() {
    let b = Bench::new();
    b.full(
        "a",
        &[
            note(
                painting("1", "Zanzibarite", "Quokkaforme", "1900", "xylotruc"),
                "yttriumesque",
            ),
            titled("2", "Reste"),
        ],
    );
    b.full("a", &[titled("2", "Reste")]);
    assert_eq!(b.store.integrity_check().unwrap(), [""; 0]);
    let copy = b.folder.path().join("copy.db");
    b.store.backup_to(&copy).unwrap();
    let path = b.folder.path().join("silene.db");
    let Bench { folder, store, .. } = b;
    drop(store);
    for path in [path, copy] {
        let bytes = std::fs::read(&path).unwrap().to_ascii_lowercase();
        for word in ["zanzibarite", "quokkaforme", "xylotruc", "yttriumesque"] {
            assert!(
                !bytes.windows(word.len()).any(|w| w == word.as_bytes()),
                "{word} in {path:?}"
            );
        }
    }
    let copied = Store::open(folder.path().join("copy.db")).unwrap();
    assert_eq!(copied.source_state("a").unwrap().unwrap().records, 1);
}

#[test]
fn readers_see_one_state_while_a_reading_is_applied() {
    let b = Bench::new();
    let set =
        |title: &str| -> Vec<Record> { (0..300).map(|i| titled(&i.to_string(), title)).collect() };
    b.full("a", &set("rouge"));
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let readers: Vec<_> = (0..12)
        .map(|_| {
            let (store, stop) = (b.store.clone(), stop.clone());
            std::thread::spawn(move || {
                let query = |t: &str| Query {
                    text: Some(t.to_owned()),
                    limit: 1,
                    facets: vec![Facet::Source],
                    facet_size: 5,
                    ..Query::default()
                };
                while !stop.load(Ordering::SeqCst) {
                    for colour in ["rouge", "bleu"] {
                        let page = store.search(&query(colour)).unwrap();
                        assert!(page.total == 0 || page.total == 300, "{}", page.total);
                    }
                }
            })
        })
        .collect();
    for i in 0..6 {
        b.full("a", &set(if i % 2 == 0 { "bleu" } else { "rouge" }));
    }
    stop.store(true, Ordering::SeqCst);
    for r in readers {
        r.join().unwrap();
    }
    assert_eq!(b.store.integrity_check().unwrap(), [""; 0]);
}

#[test]
fn other_modules_keep_their_state() {
    let b = Bench::new();
    b.store.state_set("jobs", "a", &vec![1, 2]).unwrap();
    b.store.state_set("jobs", "a", &vec![3]).unwrap();
    assert_eq!(
        b.store.state_get::<Vec<i32>>("jobs", "a").unwrap(),
        Some(vec![3])
    );
    assert_eq!(b.store.state_list::<Vec<i32>>("jobs").unwrap().len(), 1);
    b.store.state_delete("jobs", "a").unwrap();
    assert_eq!(b.store.state_get::<Vec<i32>>("jobs", "a").unwrap(), None);
}

fn staged_files(folder: &Path) -> usize {
    std::fs::read_dir(folder)
        .unwrap()
        .filter(|e| {
            let name = e.as_ref().unwrap().file_name();
            name.to_string_lossy().contains(".reading-")
        })
        .count()
}

/// Run by the next test in a process of its own, which it kills.
#[test]
fn stopped_program() {
    let Some(folder) = std::env::var_os("SILENE_STOP_IN") else {
        return;
    };
    let time = Arc::new(AtomicI64::new(NOON));
    let store = open(&Path::new(&folder).join("silene.db"), &time).unwrap();
    let filler = "remplissage ".repeat(200);
    let mut r = store.begin("a", Mode::Full, 1).unwrap();
    r.put(&public(titled("1", "Un"))).unwrap();
    r.put(&public(titled("2", "Deux bis"))).unwrap();
    r.checkpoint("page 1").unwrap();
    r.delete("2").unwrap();
    // Enough to reach the disk before the next checkpoint.
    for i in 100..15_000 {
        r.put(&public(titled(&i.to_string(), &filler))).unwrap();
    }
    let mut other = store.begin("b", Mode::Full, 1).unwrap();
    other.put(&public(titled("1", "Sans repère"))).unwrap();
    std::process::abort();
}

#[test]
fn a_stopped_reading_resumes_at_its_last_checkpoint() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("silene.db");
    let time = Arc::new(AtomicI64::new(NOON));
    let store = open(&path, &time).unwrap();
    let mut r = store.begin("a", Mode::Full, 1).unwrap();
    for (id, title) in [("1", "Un"), ("2", "Deux")] {
        r.put(&public(titled(id, title))).unwrap();
    }
    r.commit(None, false).unwrap();
    drop((r, store));

    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "stopped_program"])
        .env("SILENE_STOP_IN", folder.path())
        .stderr(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(!status.success());

    let store = open(&path, &time).unwrap();
    assert!(store.resume("b", Mode::Full, 1).unwrap().is_none());
    assert_eq!(
        store
            .get("a_2")
            .unwrap()
            .unwrap()
            .record
            .title()
            .unwrap()
            .value,
        "Deux"
    );
    let (mut r, token) = store.resume("a", Mode::Full, 1).unwrap().unwrap();
    assert_eq!(token, "page 1");
    assert!(matches!(store.resume("a", Mode::Full, 1), Err(Error::Busy)));
    r.put(&public(titled("3", "Trois"))).unwrap();
    assert_eq!(r.commit(None, false).unwrap().records, 3);
    drop(r);
    assert_eq!(
        store
            .get("a_2")
            .unwrap()
            .unwrap()
            .record
            .title()
            .unwrap()
            .value,
        "Deux bis"
    );
    assert_eq!(
        store.get("a_1").unwrap().unwrap().updated,
        rfc3339(NOON + 1)
    );
    assert_eq!(staged_files(folder.path()), 0);
}

#[test]
fn a_reading_is_kept_only_when_asked_and_while_it_makes_sense() {
    let b = Bench::new();
    b.full("a", &[titled("1", "Un")]);
    let start = |keep: bool, checkpoint: bool| {
        let mut r = b.store.begin("a", Mode::Full, 1).unwrap();
        r.put(&public(titled("1", "Un"))).unwrap();
        if checkpoint {
            r.checkpoint("p1").unwrap();
        }
        r.put(&public(titled("2", "Deux"))).unwrap();
        if keep { r.keep() } else { drop(r) }
    };
    let resumed = |mode, revision| b.store.resume("a", mode, revision).unwrap();
    for (keep, checkpoint) in [(false, true), (true, false)] {
        start(keep, checkpoint);
        assert_eq!(staged_files(b.folder.path()), 0);
        assert!(resumed(Mode::Full, 1).is_none());
    }
    start(true, true);
    let (r, token) = resumed(Mode::Full, 1).unwrap();
    assert_eq!(token, "p1");
    r.keep();
    assert_eq!(
        resumed(Mode::Full, 1)
            .unwrap()
            .0
            .commit(None, false)
            .unwrap()
            .records,
        1
    );
    for (mode, revision) in [(Mode::Incremental, 1), (Mode::Full, 2)] {
        start(true, true);
        assert!(resumed(mode, revision).is_none());
        assert_eq!(staged_files(b.folder.path()), 0);
    }
    start(true, true);
    b.store.forget_source("a").unwrap();
    assert!(resumed(Mode::Full, 1).is_none());

    // A reading too small to be applied without a word can wait for it.
    let many: Vec<Record> = (0..40).map(|i| titled(&i.to_string(), "Vue")).collect();
    b.full("a", &many);
    let mut r = b.store.begin("a", Mode::Full, 1).unwrap();
    r.put(&public(many[0].clone())).unwrap();
    r.checkpoint("end").unwrap();
    assert!(matches!(r.commit(None, false), Err(Error::Shrunk { .. })));
    r.keep();
    assert_eq!(
        resumed(Mode::Full, 1)
            .unwrap()
            .0
            .commit(None, true)
            .unwrap()
            .records,
        1
    );

    start(true, true);
    b.wait(8 * 86_400);
    let Bench {
        folder,
        store,
        time,
    } = b;
    drop(store);
    open(&folder.path().join("silene.db"), &time).unwrap();
    assert_eq!(staged_files(folder.path()), 0);
}

const JPEG: [u8; 6] = [0xFF, 0xD8, 0xFF, 0xE0, 1, 2];

/// A record that cites its two derived pictures.
fn pictured(id: &str, picture: &str) -> Record {
    let media = |kind, size: Picture| Media {
        url: size.url(picture),
        kind,
        ..Media::default()
    };
    Record {
        media: vec![
            media(MediaKind::Image, Picture::Preview),
            media(MediaKind::Thumbnail, Picture::Thumbnail),
        ],
        ..titled(id, "Vue")
    }
}

fn pictures(store: &Store) -> usize {
    let Ok(folders) = std::fs::read_dir(store.media_dir()) else {
        return 0;
    };
    folders
        .map(|f| std::fs::read_dir(f.unwrap().path()).unwrap().count())
        .sum()
}

/// Reads a source of photographs as a connector does.
fn photographs(r: &mut Reading, store: &Store, source: &str, ids: &[&str]) -> usize {
    let mut made = 0;
    for id in ids {
        let picture = store.media_id(source, id, 0, id.as_bytes()).unwrap();
        if !r.has_media(&picture).unwrap() {
            r.put_media(&picture, &JPEG, &JPEG).unwrap();
            made += 1;
        }
        r.put(&public(pictured(id, &picture))).unwrap();
    }
    made
}

#[test]
fn a_picture_lives_as_long_as_a_record_cites_it() {
    let b = Bench::new();
    let name = |id: &str| b.store.media_id("p", id, 0, id.as_bytes()).unwrap();
    let seen = |id: &str| {
        let sizes = Picture::ALL.map(|p| b.store.media(&name(id), p).unwrap());
        assert_eq!(sizes[0], sizes[1]);
        sizes[0].is_some()
    };
    let mut r = b.store.begin("p", Mode::Full, 1).unwrap();
    assert_eq!(photographs(&mut r, &b.store, "p", &["1", "2", "3"]), 3);
    assert!(!seen("1"), "not before the commit");
    r.commit(None, true).unwrap();
    drop(r);
    assert!(seen("1") && seen("2") && seen("3"));

    // A second reading makes nothing again.
    let mut r = b.store.begin("p", Mode::Full, 1).unwrap();
    assert_eq!(photographs(&mut r, &b.store, "p", &["1", "2", "3"]), 0);
    // One that is dropped leaves neither its new pictures nor a hole.
    assert_eq!(photographs(&mut r, &b.store, "p", &["4"]), 1);
    drop(r);
    assert_eq!(pictures(&b.store), 6);
    assert!(seen("1") && !seen("4"));

    // A picture made for a record the policy then refused, or without its
    // images, is not kept.
    let mut r = b.store.begin("p", Mode::Full, 2).unwrap();
    photographs(&mut r, &b.store, "p", &["1", "5"]);
    r.put_media(&name("6"), &JPEG, &JPEG).unwrap();
    r.put(&public(titled("5", "Sans image"))).unwrap();
    r.commit(None, true).unwrap();
    drop(r);
    assert!(seen("1") && !seen("2") && !seen("5") && !seen("6"));
    assert_eq!(pictures(&b.store), 2);

    // Another source cannot keep it alive.
    b.full("q", &[pictured("x", &name("1"))]);
    assert!(seen("1"));
    b.store.forget_source("p").unwrap();
    assert!(!seen("1"));
    assert_eq!(pictures(&b.store), 0);
}

#[test]
fn picture_names_say_nothing_and_are_checked() {
    let (a, b) = (Bench::new(), Bench::new());
    let name = |s: &Bench, record: &str, position, content: &[u8]| {
        s.store.media_id("p", record, position, content).unwrap()
    };
    let one = name(&a, "1", 0, b"content");
    assert_eq!(one, name(&a, "1", 0, b"content"));
    for other in [
        name(&a, "1", 0, b"other"),
        name(&a, "1", 1, b"content"),
        name(&a, "2", 0, b"content"),
        name(&b, "1", 0, b"content"),
    ] {
        assert_ne!(one, other);
    }
    // The key goes with the database: a catalogue that moves keeps its names.
    let copy = b.folder.path().join("copy.db");
    a.store.backup_to(&copy).unwrap();
    let moved = open(&copy, &a.time).unwrap();
    assert_eq!(moved.media_id("p", "1", 0, b"content").unwrap(), one);

    let mut r = a.store.begin("p", Mode::Full, 1).unwrap();
    let png = b"\x89PNG";
    for (id, bytes) in [("../../x", &JPEG[..]), (&one, png), ("", &JPEG)] {
        assert!(r.put_media(id, bytes, &JPEG).is_err(), "{id}");
        assert!(!r.has_media(id).unwrap());
        assert_eq!(a.store.media(id, Picture::Preview).unwrap(), None);
    }
}

/// Run by the next test in a process of its own, which it kills.
#[test]
fn stopped_photographs() {
    let Some(folder) = std::env::var_os("SILENE_STOP_PICTURES_IN") else {
        return;
    };
    let time = Arc::new(AtomicI64::new(NOON));
    let store = open(&Path::new(&folder).join("silene.db"), &time).unwrap();
    let mut r = store.begin("p", Mode::Full, 1).unwrap();
    photographs(&mut r, &store, "p", &["1", "2"]);
    r.checkpoint("two").unwrap();
    photographs(&mut r, &store, "p", &["3"]);
    let mut other = store.begin("q", Mode::Full, 1).unwrap();
    photographs(&mut other, &store, "q", &["1"]);
    std::process::abort();
}

#[test]
fn pictures_of_a_stopped_reading_wait_for_it() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("silene.db");
    let time = Arc::new(AtomicI64::new(NOON));
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "stopped_photographs"])
        .env("SILENE_STOP_PICTURES_IN", folder.path())
        .stderr(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(!status.success());

    let store = open(&path, &time).unwrap();
    assert_eq!(pictures(&store), 4, "what no checkpoint covers is gone");
    let (mut r, token) = store.resume("p", Mode::Full, 1).unwrap().unwrap();
    assert_eq!(token, "two");
    assert_eq!(photographs(&mut r, &store, "p", &["3"]), 1);
    // Kept once more: only what follows the checkpoint goes.
    r.keep();
    assert_eq!(pictures(&store), 4);
    let (mut r, _) = store.resume("p", Mode::Full, 1).unwrap().unwrap();
    r.commit(None, true).unwrap();
    drop(r);
    for id in ["1", "2"] {
        let name = store.media_id("p", id, 0, id.as_bytes()).unwrap();
        assert!(store.media(&name, Picture::Preview).unwrap().is_some());
    }

    // Another reading instead of the kept one takes its pictures away.
    let mut r = store.begin("p", Mode::Incremental, 1).unwrap();
    photographs(&mut r, &store, "p", &["9"]);
    r.checkpoint("nine").unwrap();
    r.keep();
    assert_eq!(pictures(&store), 6);
    drop(store.begin("p", Mode::Full, 1).unwrap());
    assert_eq!(pictures(&store), 4);
    drop(store);
    std::fs::remove_file(&path).unwrap();
    let store = open(&path, &time).unwrap();
    assert_eq!(pictures(&store), 0, "nothing cites them any more");
}

fn unit(id: &str, above: &[&str]) -> Record {
    let link = |id: &&str| Link {
        record_id: Some((*id).to_owned()),
        ..Link::default()
    };
    let mut r = titled(id, &format!("Unit {id}"));
    r.kind = Kind::ArchivalUnit;
    r.archival = Some(Archival {
        ancestors: above.iter().map(link).collect(),
        ..Archival::default()
    });
    r
}

#[test]
fn a_tree_stands_on_the_levels_that_are_published() {
    let b = Bench::new();
    let whole = [
        unit("file", &["fonds", "series"]),
        unit("fonds", &[]),
        unit("series", &["fonds"]),
        unit("last", &["fonds"]),
        titled("else", "Vase"),
    ];
    b.full("a", &whole);
    let tree = || -> Vec<(usize, String)> {
        let top = b.store.get("a_fonds").unwrap().unwrap();
        let all = b.store.tree(top).map(Result::unwrap);
        all.map(|(depth, p)| (depth, p.record.id.clone())).collect()
    };
    let at = |depth, id: &str| (depth, id.to_owned());
    assert_eq!(
        tree(),
        [
            at(0, "fonds"),
            at(1, "series"),
            at(2, "file"),
            at(1, "last")
        ]
    );
    let tops = Among {
        kinds: &[Kind::ArchivalUnit],
        tops: true,
        ..Among::default()
    };
    let since = |time: i64| listed(&b, Some(&rfc3339(time)), None, &tops);
    assert_eq!(since(0), ["a_fonds"]);
    // The series is withheld: its file moves up, and the fonds has changed.
    b.wait(100);
    let without: Vec<Record> = whole.iter().filter(|r| r.id != "series").cloned().collect();
    b.full("a", &without);
    assert_eq!(tree(), [at(0, "fonds"), at(1, "file"), at(1, "last")]);
    assert_eq!(since(NOON + 100), ["a_fonds", "-a_series"]);
    // A change two levels down, then one elsewhere.
    b.full("a", &whole);
    b.wait(100);
    let mut r = b.store.begin("a", Mode::Incremental, 1).unwrap();
    let mut file = whole[0].clone();
    file.titles[0].text.value = "Changed".to_owned();
    r.put(&public(file)).unwrap();
    r.commit(None, false).unwrap();
    drop(r);
    assert_eq!(since(NOON + 200), ["a_fonds"]);
    assert_eq!(tree().len(), 4);
    b.wait(100);
    let mut r = b.store.begin("a", Mode::Incremental, 1).unwrap();
    r.put(&public(titled("else", "Coupe"))).unwrap();
    r.commit(None, false).unwrap();
    drop(r);
    assert!(
        b.store
            .changes(Some(&rfc3339(NOON + 300)), None, &tops, None, 9)
            .unwrap()
            .changes
            .is_empty()
    );
    // Without its top, each part is one.
    b.full("a", &whole[2..]);
    assert_eq!(
        since(NOON + 300),
        ["a_last", "a_series", "-a_file", "-a_fonds"]
    );
}

/// A record whose links name others, as each kind of link does.
fn linking(to: &[(&str, &str)]) -> Record {
    let mut r = titled("1", "Le registre");
    for (id, label) in to {
        r.relations.push(Relation::Related {
            link: Link {
                record_id: Some((*id).to_owned()),
                label: Some(Text::new(*label)),
                uri: Some(format!("https://old.example.org/{label}")),
            },
            label: Some(Text::new("voir aussi")),
        });
    }
    r
}

/// The files that hold the word: the store, its journal, what a reading
/// prepares, and a backup made now.
fn telling(b: &Bench, word: &str) -> Vec<String> {
    let copy = b.folder.path().join("copy.db");
    b.store.backup_to(&copy).unwrap();
    let files = std::fs::read_dir(b.folder.path()).unwrap();
    let mut out = Vec::new();
    for file in files.map(|f| f.unwrap().path()) {
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        // Windows lets nobody read these; they hold no text.
        if name.ends_with(".lock") || name.ends_with("-shm") {
            continue;
        }
        let bytes = std::fs::read(&file).unwrap().to_ascii_lowercase();
        if bytes.windows(word.len()).any(|w| w == word.as_bytes()) {
            out.push(name);
        }
    }
    out
}

#[test]
fn a_link_is_public_as_long_as_what_it_names_is() {
    let b = Bench::new();
    let all = |hidden: bool| {
        let mut plain = linking(&[("2", "Zanzibarite")]);
        plain.relations.push(Relation::Related {
            link: Link {
                label: Some(Text::new("Quokka")),
                ..Link::default()
            },
            label: None,
        });
        let mut out = vec![plain, titled("3", "Autre")];
        if !hidden {
            out.push(titled("2", "Le secret"));
        }
        out
    };
    // What the source calls the other is in no file, whatever happens.
    let shown = || {
        assert_eq!(telling(&b, "zanzibarite"), [""; 0]);
        let item = b.store.get("a_1").unwrap().unwrap();
        let named = item.record.relations.iter().map(|r| {
            assert_eq!(r.link().uri, None);
            r.link().label.as_ref().unwrap().value.clone()
        });
        (named.collect::<Vec<_>>().join(", "), item.updated)
    };
    let since = |time| listed(&b, Some(&rfc3339(time)), None, &Among::default());
    b.full("a", &all(true));
    assert_eq!(shown(), ("Quokka".to_owned(), rfc3339(NOON + 1)));
    assert_eq!(b.found("quokka").len(), 1, "said in words, it stays");
    assert_eq!(b.store.with_held_links("a").unwrap(), 1);
    // The same again changes nothing.
    b.wait(100);
    b.full("a", &all(true));
    assert_eq!(since(NOON + 100), [""; 0]);
    // It appears alone, in a reading that does not give the first again.
    let mut r = b.store.begin("a", Mode::Incremental, 1).unwrap();
    r.put(&public(titled("2", "Tungsténoïde"))).unwrap();
    r.commit(None, false).unwrap();
    drop(r);
    assert_eq!(shown().0, "Tungsténoïde, Quokka");
    assert_eq!(shown().1, rfc3339(NOON + 101));
    assert_eq!(b.store.with_held_links("a").unwrap(), 0);
    assert_eq!(since(NOON + 100), ["a_1", "a_2"]);
    assert_eq!(b.found("tungstenoide"), ["2", "1"]);
    // The link follows its title, and lets the old one go.
    b.wait(100);
    let mut r = b.store.begin("a", Mode::Incremental, 1).unwrap();
    r.put(&public(titled("2", "Le secret"))).unwrap();
    r.commit(None, false).unwrap();
    drop(r);
    assert_eq!(
        shown(),
        ("Le secret, Quokka".to_owned(), rfc3339(NOON + 201))
    );
    assert_eq!(b.found("tungstenoide"), [""; 0]);
    assert_eq!(telling(&b, "tungst"), [""; 0]);
    assert_eq!(b.found("secret").len(), 2);
    // Read again in the same words, nothing changes.
    b.wait(1);
    b.full("a", &all(false));
    assert_eq!(since(NOON + 202), [""; 0]);
    // Taken out, then back, then out by a whole reading.
    b.wait(100);
    let mut r = b.store.begin("a", Mode::Incremental, 1).unwrap();
    r.delete("2").unwrap();
    r.commit(None, false).unwrap();
    drop(r);
    assert_eq!(shown(), ("Quokka".to_owned(), rfc3339(NOON + 302)));
    assert_eq!(since(NOON + 301), ["a_1", "-a_2"]);
    assert_eq!(telling(&b, "le secret"), [""; 0]);
    b.full("a", &all(false));
    assert_eq!(shown().0, "Le secret, Quokka");
    b.full("a", &all(true));
    assert_eq!(shown().0, "Quokka");
    assert_eq!(b.store.integrity_check().unwrap(), [""; 0]);
    // A revision does not lose what is held.
    let same = |r: PublicRecord| r.matched(&|_| Vec::new());
    assert_eq!(b.store.revise(Scope::Source("a"), &same).unwrap(), 0);
    // Nor what a stopped reading leaves for later.
    let mut r = b.store.begin("a", Mode::Full, 1).unwrap();
    for record in all(false) {
        r.put(&public(record)).unwrap();
    }
    r.checkpoint("page 2").unwrap();
    r.keep();
    assert_eq!(shown().0, "Quokka");
    b.full("a", &all(false));
    assert_eq!(shown().0, "Le secret, Quokka");
    // The other source has a "2" too: it is not the one named.
    b.full("b", &[linking(&[("3", "Autre")]), titled("2", "Le leur")]);
    assert_eq!(b.store.get("b_1").unwrap().unwrap().record.relations, []);
    b.store.forget_source("a").unwrap();
    b.store.forget_source("b").unwrap();
    assert_eq!(telling(&b, "secret"), [""; 0]);
    assert_eq!(b.store.integrity_check().unwrap(), [""; 0]);
}

#[test]
fn links_follow_whatever_the_order_and_the_number() {
    let b = Bench::new();
    let many = |of: u32| -> Vec<Record> {
        let one = |i: u32| {
            let mut r = linking(&[("top", "Zanzibarite")]);
            r.id = i.to_string();
            // Itself, and one that comes later.
            for id in [i, i + 1] {
                r.relations.push(Relation::Related {
                    link: Link {
                        record_id: Some(id.to_string()),
                        ..Link::default()
                    },
                    label: None,
                });
            }
            r
        };
        (0..of).map(one).collect()
    };
    let mut all = many(2_100);
    b.full("a", &all);
    let links = |id: &str| {
        let item = b.store.get(id).unwrap().unwrap();
        item.record.relations.len()
    };
    assert_eq!((links("a_0"), links("a_2099")), (2, 1));
    all.push(titled("top", "Le sommet"));
    b.full("a", &all);
    assert_eq!((links("a_0"), links("a_2099")), (3, 2));
    let found = b.store.search(&Query {
        text: Some("sommet".to_owned()),
        ..Query::default()
    });
    assert_eq!(found.unwrap().total, 2_101);
    all.pop();
    b.full("a", &all);
    assert_eq!((links("a_0"), links("a_2099")), (2, 1));
    assert_eq!(b.found("sommet").len(), 0);
    assert_eq!(b.store.integrity_check().unwrap(), [""; 0]);
}

#[test]
fn under_nothing_published_a_record_is_a_root() {
    let b = Bench::new();
    let mut file = unit("file", &["fonds", "series"]);
    file.relations.push(Relation::PartOf {
        link: Link {
            record_id: Some("series".to_owned()),
            label: Some(Text::new("Zanzibarite")),
            uri: None,
        },
    });
    let at = |above: &[&str]| {
        let item = b.store.get("a_file").unwrap().unwrap();
        let named = item.record.links().map(|l| l.record_id.clone().unwrap());
        assert_eq!(named.collect::<Vec<_>>(), above);
        item.record.archival.is_some()
    };
    let level = |ids: &[&str]| -> Vec<Record> { ids.iter().map(|id| unit(id, &[])).collect() };
    b.full("a", std::slice::from_ref(&file));
    assert!(!at(&[]), "not even an empty place in an archive");
    let mut all = level(&["fonds"]);
    all.push(file.clone());
    b.full("a", &all);
    at(&["fonds"]);
    assert_eq!(b.store.children("a_fonds", 0, 9).unwrap().total, 1);
    all.push(unit("series", &["fonds"]));
    b.full("a", &all);
    at(&["fonds", "series", "series"]);
}

#[test]
fn units_that_hold_each_other_do_not_turn_round() {
    let b = Bench::new();
    b.full(
        "a",
        &[unit("1", &["2"]), unit("2", &["1"]), unit("3", &["3"])],
    );
    let top = b.store.get("a_1").unwrap().unwrap();
    assert_eq!(b.store.tree(top).count(), 2);
}

#[test]
fn every_record_is_walked_once_while_others_change() {
    let b = Bench::new();
    let of = |title: &str| -> Vec<Record> {
        let one = |i: u32| {
            let mut r = titled(&i.to_string(), title);
            r.collections = vec![Concept::label(if i.is_multiple_of(2) {
                "Pairs"
            } else {
                "Impairs"
            })];
            r
        };
        (0..500).map(one).collect()
    };
    b.full("a", &of("A"));
    let mut all = b.store.records();
    let mut ids: Vec<String> = all.by_ref().take(250).map(|r| r.unwrap().id).collect();
    b.full("a", &of("B"));
    ids.extend(all.map(|r| r.unwrap().id));
    assert_eq!(ids, (0..500).map(|i| format!("a_{i}")).collect::<Vec<_>>());
    assert_eq!(b.store.records_in(&collection_slug("Pairs")).count(), 250);
    assert_eq!(b.store.records_in("none").count(), 0);
}

#[test]
fn records_are_revised_where_they_stand() {
    let b = Bench::new();
    let oil = |id: &str| painting(id, "Sunset", "Ana Lopez", "1890", "Oil on canvas");
    b.full(
        "a",
        &[oil("1"), painting("2", "Dawn", "Bo", "1900", "Bronze")],
    );
    b.full("b", &[oil("1")]);
    let material = TermKind::Facet(Facet::Material);
    let terms = b.store.terms(material, 0, 10).unwrap();
    let told: Vec<_> = terms.iter().map(|t| (t.label.as_str(), t.count)).collect();
    assert_eq!(told, [("Oil on canvas", 2), ("Bronze", 1)]);
    assert_eq!(b.store.terms(material, 1, 10).unwrap(), terms[1..]);
    assert_eq!(b.store.records_of(material, "bronze", 9).unwrap().len(), 1);
    assert_eq!(b.store.term(material, "wood").unwrap(), None);

    let link = |r: PublicRecord| {
        r.matched(&|cited| match cited {
            Cited::Material(_) => vec![Match {
                iri: "http://vocab.getty.edu/aat/300015050".into(),
                ..Match::default()
            }],
            _ => Vec::new(),
        })
    };
    b.wait(60);
    let scope = [(material, "oil on canvas".to_owned())];
    assert_eq!(b.store.revise(Scope::Citing(&scope), &link).unwrap(), 2);
    assert_eq!(b.store.revise(Scope::Citing(&scope), &link).unwrap(), 0);
    // Found, counted and dated as if they had been read again.
    assert_eq!(b.found("sunset").len(), 2);
    assert_eq!(b.store.terms(material, 0, 10).unwrap(), terms);
    let id = names::concept_id(&Concept::label("Oil on canvas")).unwrap();
    let entity = b.store.entity(&id).unwrap().unwrap();
    assert_eq!(entity.validated, ["http://vocab.getty.edu/aat/300015050"]);
    assert_eq!((entity.iris.len(), entity.count), (0, 2));
    let revised = b.store.get(&public_id("a", "1")).unwrap().unwrap();
    let other = b.store.get(&public_id("a", "2")).unwrap().unwrap();
    assert!(revised.updated > other.updated);
    assert_eq!(b.store.revise(Scope::Source("a"), &link).unwrap(), 1);
}

#[test]
fn a_collection_with_a_tilde_in_its_name_has_a_name_like_the_others() {
    let b = Bench::new();
    let mut r = titled("1", "Un");
    r.collections = vec![Concept::label("Fonds Léger ~ 1900")];
    b.full("a", &[r]);
    let slug = collection_slug("Fonds Léger ~ 1900");
    assert_eq!(b.store.collections().unwrap()[0].slug, slug);
    for asked in ["fonds leger ~ 1900", &slug] {
        let query = Query {
            filters: vec![(Facet::Collection, vec![asked.to_owned()])],
            limit: 9,
            ..Query::default()
        };
        assert_eq!(b.ids(query), ["1"], "{asked}");
    }
}
