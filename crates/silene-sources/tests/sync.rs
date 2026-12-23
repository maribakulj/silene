//! From a source to the store. The records are constructed.

#![allow(clippy::unwrap_used)]

mod common;
use common::{Reply, Request as Asked, Server, ok, quick, quietly, status};
use silene_model::Domain;
use silene_policy::Policy;
use silene_sources::config::{Connection, Kind, NoSecrets, Source};
use silene_sources::connector::Start;
use silene_sources::failure::{Code, Failure};
use silene_sources::http::Cancel;
use silene_sources::profiles::{Access, open};
use silene_sources::schedule::Schedule;
use silene_sources::sync::{Estimate, Report, Request, preview, sync};
use silene_store::Store;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

const CANARY: &str = "CANARY-7731";

/// An OAI-PMH server with what it holds: a title, or `None` once deleted.
#[derive(Default)]
struct Shelf {
    records: BTreeMap<String, (String, Option<String>)>,
    /// What it says the list holds, if it says.
    size: Option<u64>,
    /// Answers with errors from this page on.
    breaks_at: Option<usize>,
    /// Forgets the next token it is given.
    forgets: std::cell::Cell<bool>,
}

impl Shelf {
    fn put(&mut self, id: &str, day: &str, title: Option<&str>) {
        let record = (day.to_owned(), title.map(str::to_owned));
        self.records.insert(id.to_owned(), record);
    }

    fn answer(&self, r: &Asked) -> Reply {
        let body = match r.param("verb").unwrap().as_str() {
            "Identify" => "<Identify><repositoryName>T</repositoryName><granularity>YYYY-MM-DDThh:mm:ssZ</granularity><deletedRecord>persistent</deletedRecord></Identify>".to_owned(),
            "ListMetadataFormats" => "<ListMetadataFormats><metadataFormat><metadataPrefix>oai_dc</metadataPrefix><metadataNamespace>http://www.openarchives.org/OAI/2.0/oai_dc/</metadataNamespace></metadataFormat></ListMetadataFormats>".to_owned(),
            _ => {
                let token = r.param("resumptionToken");
                let from = r.param("from").unwrap_or_default();
                let page: usize = token.map_or(0, |t| t.parse().unwrap());
                if self.breaks_at.is_some_and(|b| page >= b) {
                    return status(500);
                }
                if page > 0 && self.forgets.take() {
                    return ok("text/xml", "<OAI-PMH><error code=\"badResumptionToken\"/></OAI-PMH>");
                }
                let all: Vec<String> = self
                    .records
                    .iter()
                    .filter(|(_, (day, _))| *day >= from)
                    .map(|(id, (day, title))| match title {
                        Some(t) => format!("<record><header><identifier>{id}</identifier><datestamp>{day}</datestamp></header><metadata><dc xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns=\"http://www.openarchives.org/OAI/2.0/oai_dc/\"><dc:title>{t}</dc:title><dc:contributor>{CANARY}</dc:contributor></dc></metadata></record>"),
                        None => format!("<record><header status=\"deleted\"><identifier>{id}</identifier><datestamp>{day}</datestamp></header></record>"),
                    })
                    .collect();
                let shown: String = all.iter().skip(page * 5).take(5).cloned().collect();
                let next = if (page + 1) * 5 < all.len() { (page + 1).to_string() } else { String::new() };
                let size = self.size.map(|n| format!(" completeListSize=\"{n}\"")).unwrap_or_default();
                if all.is_empty() {
                    "<error code=\"noRecordsMatch\"/>".to_owned()
                } else {
                    format!("<ListRecords>{shown}<resumptionToken{size}>{next}</resumptionToken></ListRecords>")
                }
            }
        };
        ok(
            "text/xml",
            format!("<OAI-PMH><responseDate>2026-12-22T10:00:00Z</responseDate>{body}</OAI-PMH>"),
        )
    }
}

struct Bench {
    shelf: Arc<Mutex<Shelf>>,
    server: Server,
    store: Store,
    source: Source,
    clock: Arc<AtomicI64>,
    _folder: Folder,
}

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicI64 = AtomicI64::new(0);
        let name = format!(
            "silene-sync-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        );
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Bench {
    fn new(records: usize) -> Self {
        let shelf: Arc<Mutex<Shelf>> = Arc::default();
        for n in 0..records {
            shelf.lock().unwrap().put(
                &format!("oai:t:{n:02}"),
                "2026-01-01T00:00:00Z",
                Some(&format!("Title {n}")),
            );
        }
        let shown = shelf.clone();
        let server = Server::start(move |r| shown.lock().unwrap().answer(r));
        let folder = Folder::new();
        let clock = Arc::new(AtomicI64::new(1_797_000_000));
        let hands = clock.clone();
        let store = Store::open_with_clock(
            folder.0.join("silene.db"),
            Arc::new(move || hands.load(Ordering::SeqCst)),
        )
        .unwrap();
        store.set_serving(true).unwrap();
        let mut policy = Policy::proposed(Domain::Library);
        policy.unknown_visibility_is_public = true;
        policy.fields.remove(&silene_policy::Field::Makers);
        let source = Source {
            key: "test".into(),
            name: "Test".into(),
            domain: Domain::Library,
            connection: Connection::new(Kind::OaiPmh, format!("{}/oai", server.address)),
            mapping: None,
            policy,
            schedule: Schedule::default(),
        };
        Self {
            shelf,
            server,
            store,
            source,
            clock,
            _folder: folder,
        }
    }

    fn run(&self, request: Request) -> Result<Report, Failure> {
        let network = quick();
        let access = Access {
            network: &network,
            secrets: &NoSecrets,
            cancel: &Cancel::default(),
            today: None,
            folders: None,
            own: None,
        };
        sync(&self.store, &self.source, &access, request, &mut |_| ())
    }

    fn sync(&self) -> Report {
        self.run(Request::default()).unwrap()
    }

    fn later(&self, hours: i64) {
        self.clock.fetch_add(hours * 3600, Ordering::SeqCst);
    }
}

#[test]
fn changes_deletions_and_hidden_records_follow() {
    let mut bench = Bench::new(12);
    let first = bench.sync();
    assert!(first.full);
    assert_eq!((first.read, first.published, first.records), (12, 12, 12));
    assert_eq!(first.withheld.get("makers"), Some(&12));
    let told = serde_json::to_string(&first).unwrap();
    assert!(!told.contains(CANARY) && !told.contains("Title"));

    {
        let mut shelf = bench.shelf.lock().unwrap();
        shelf.put("oai:t:00", "2026-12-22T11:00:00Z", Some("Changed"));
        shelf.put("oai:t:01", "2026-12-22T11:00:00Z", None);
        // Gone without a word: an incremental reading cannot see it.
        shelf.records.remove("oai:t:02");
    }
    bench.later(6);
    let second = bench.sync();
    assert!(!second.full);
    assert_eq!((second.read, second.gone, second.records), (1, 1, 11));
    // At 18 h, the reading after this one could come later than 24 h.
    bench.later(12);
    let third = bench.sync();
    assert!(third.full, "the last reading of the day");
    assert_eq!(third.records, 10);

    // Another set of rules: everything is read again.
    bench.source.policy.revision += 1;
    bench.source.policy.unknown_visibility_is_public = false;
    let refused = bench.run(Request::default());
    assert_eq!(
        refused.unwrap_err().code,
        Code::Shrunk,
        "nothing would be left"
    );
    let agreed = bench
        .run(Request {
            allow_shrink: Some(0),
            ..Request::default()
        })
        .unwrap();
    assert_eq!(agreed.records, 0);
    assert_eq!(agreed.refused.get("visibility_unknown"), Some(&10));
}

#[test]
fn a_source_no_longer_copied_leaves_the_store() {
    let mut bench = Bench::new(3);
    assert_eq!(bench.sync().records, 3);
    bench.source.connection.options.direct = true;
    for _ in 0..2 {
        assert_eq!(bench.sync().records, 0);
        assert!(bench.store.sources().unwrap().is_empty());
    }
}

#[test]
fn a_partial_or_broken_list_changes_nothing() {
    let bench = Bench::new(12);
    bench.sync();
    let whole = Request {
        full: true,
        ..Request::default()
    };

    bench.shelf.lock().unwrap().size = Some(40);
    assert_eq!(bench.run(whole.clone()).unwrap_err().code, Code::Incomplete);
    assert_eq!(
        bench.store.source_state("test").unwrap().unwrap().records,
        12
    );
    bench.shelf.lock().unwrap().size = Some(12);
    bench.run(whole.clone()).unwrap();

    // Interrupted at the second page, then resumed there.
    bench.shelf.lock().unwrap().breaks_at = Some(1);
    assert_eq!(
        bench.run(whole.clone()).unwrap_err().code,
        Code::ServerError
    );
    assert_eq!(
        bench.store.source_state("test").unwrap().unwrap().records,
        12
    );
    bench.shelf.lock().unwrap().breaks_at = None;
    let before = bench.server.requests().len();
    let resumed = bench.run(whole).unwrap();
    assert_eq!((resumed.read, resumed.records), (12, 12));
    let asked: Vec<_> = bench.server.requests()[before..]
        .iter()
        .filter(|r| r.param("verb").unwrap() == "ListRecords")
        .map(|r| r.param("resumptionToken"))
        .collect();
    assert_eq!(asked, [Some("1".to_owned()), Some("2".to_owned())]);
}

#[test]
fn most_of_a_catalogue_does_not_vanish_without_a_word() {
    let bench = Bench::new(12);
    bench.sync();
    bench
        .shelf
        .lock()
        .unwrap()
        .records
        .retain(|id, _| id.as_str() < "oai:t:03");
    let whole = Request {
        full: true,
        allow_shrink: None,
        ..Request::default()
    };
    assert_eq!(bench.run(whole).unwrap_err().code, Code::Shrunk);
    // The operator was shown that four were left: this is not that.
    let agreed_to_four = Request {
        full: true,
        allow_shrink: Some(4),
        ..Request::default()
    };
    assert_eq!(bench.run(agreed_to_four).unwrap_err().code, Code::Shrunk);
    let before = bench.server.requests().len();
    let agreed = bench
        .run(Request {
            full: true,
            allow_shrink: Some(0),
            ..Request::default()
        })
        .unwrap();
    assert_eq!(agreed.records, 3);
    let list = bench.server.requests()[before..]
        .iter()
        .any(|r| r.param("verb").as_deref() == Some("ListRecords"));
    assert!(!list, "what was read is published, not read again");
}

#[test]
fn a_preview_stores_nothing() {
    let bench = Bench::new(12);
    let network = quick();
    let access = Access {
        network: &network,
        secrets: &NoSecrets,
        cancel: &Cancel::default(),
        today: None,
        folders: None,
        own: None,
    };
    let shown = preview(&bench.source, &access, bench.store.now(), 3).unwrap();
    assert_eq!(shown.len(), 3);
    assert_eq!(shown[0].found.record.title().unwrap().value, "Title 0");
    let public = shown[0].decision.clone().published().unwrap();
    assert!(!serde_json::to_string(&public).unwrap().contains(CANARY));
    assert!(bench.store.source_state("test").unwrap().is_none());
}

#[test]
fn what_a_reading_takes_is_estimated_or_unknown() {
    let bench = Bench::new(12);
    let estimate = |n: usize| {
        let network = quick();
        let access = Access {
            network: &network,
            secrets: &NoSecrets,
            cancel: &Cancel::default(),
            today: None,
            folders: None,
            own: None,
        };
        let connector = open(&bench.source.connection, None, &access).unwrap();
        let looked = connector.look(n).unwrap();
        let now = bench.clock.load(Ordering::SeqCst);
        (looked.read, Estimate::of(&looked, &bench.source, now))
    };
    // The page is read to its end, and no other is asked for. Nothing says
    // how many there are.
    assert_eq!(estimate(3), (5, Estimate::default()));

    // Said by the source.
    bench.shelf.lock().unwrap().size = Some(12_000);
    let (read, large) = estimate(3);
    assert_eq!((read, large.records), (5, Some(12_000)));
    let (seconds, bytes) = (large.seconds.unwrap(), large.bytes.unwrap());
    assert!((1..600).contains(&seconds), "{seconds}");
    assert!((1_000_000..100_000_000).contains(&bytes), "{bytes}");

    // Seen to the end, whatever the source says.
    let (read, whole) = estimate(50);
    assert_eq!((read, whole.records), (12, Some(12)));
}

#[test]
fn a_folder_is_read_when_it_changes_and_never_left() {
    let mut bench = Bench::new(0);
    let folder = Folder::new();
    let export = |name: &str, titles: &[&str]| {
        let records: String = titles.iter().map(|t| format!("<oai_dc:dc xmlns:oai_dc=\"http://www.openarchives.org/OAI/2.0/oai_dc/\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:identifier>{t}</dc:identifier><dc:title>{t}</dc:title></oai_dc:dc>")).collect();
        let path = folder.0.join(name);
        std::fs::write(&path, format!("<records>{records}</records>")).unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(old)
            .unwrap();
    };
    bench.source.connection = Connection::new(Kind::Folder, folder.0.to_str().unwrap());
    assert_eq!(
        bench.run(Request::default()).unwrap_err().code,
        Code::FileMissing
    );
    export("a.xml", &["One", "Two"]);
    assert_eq!(bench.sync().records, 2);
    bench.later(1);
    let same = bench.sync();
    assert!(same.unchanged && same.records == 2);
    export("sub.xml", &["Three"]);
    std::fs::write(folder.0.join("b.xml.part"), "<records>").unwrap();
    assert_eq!(bench.sync().records, 3);

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("/etc/hosts", folder.0.join("c.xml")).unwrap();
        bench.later(1);
        assert_eq!(
            bench
                .run(Request {
                    full: true,
                    ..Request::default()
                })
                .unwrap_err()
                .code,
            Code::OutsideFolder
        );
    }
}

#[test]
fn a_collection_no_longer_published_is_not_named_by_what_is_deleted() {
    use silene_policy::Field;
    let name = "Bequest of Mrs Hidden";
    let mut bench = Bench::new(3);
    let row = |n: u32| format!("{n};Title {n};{name}\n");
    let head = "Inventory number;Title;Collection\n";
    let file = bench._folder.0.join("list.csv");
    std::fs::write(&file, format!("{head}{}{}", row(1), row(2))).unwrap();
    bench.source.connection = Connection::new(Kind::File, file.to_string_lossy());
    let rows = "Inventory number;Title;Collection".split(';');
    use silene_formats::mapping::Target::{Collection, Id, Title};
    bench.source.mapping = Some(silene_formats::mapping::Mapping {
        columns: rows
            .map(str::to_owned)
            .zip([Id.into(), Title.into(), Collection.into()])
            .collect(),
        ..Default::default()
    });
    bench.source.policy.fields.insert(Field::Collections);
    let all = Request {
        full: true,
        allow_shrink: Some(0),
        ..Request::default()
    };
    assert_eq!(bench.run(all.clone()).unwrap().records, 2);
    std::fs::write(&file, format!("{head}{}", row(1))).unwrap();
    assert_eq!(bench.run(all.clone()).unwrap().records, 1);
    let named = |bench: &Bench| {
        let list = bench
            .store
            .changes(None, None, &silene_store::Among::default(), None, 10)
            .unwrap();
        format!("{:?}", list.changes).to_lowercase()
    };
    assert!(named(&bench).contains("bequest"), "{}", named(&bench));

    bench.source.policy.fields.remove(&Field::Collections);
    bench.source.policy.revision += 1;
    assert_eq!(bench.run(all).unwrap().records, 1);
    let left = named(&bench);
    assert!(left.contains("deleted"), "{left}");
    assert!(!left.contains("bequest"), "{left}");
}

/// A table read under a mapping, as a person answered for it.
struct Table(Bench);

impl Table {
    fn new() -> Self {
        use silene_formats::mapping::{Column, Mapping, Target};
        let mut bench = Bench::new(0);
        let file = bench._folder.0.join("list.csv");
        bench.source.connection = Connection::new(Kind::File, file.to_string_lossy());
        bench.source.policy.unknown_visibility_is_public = false;
        let web = Column {
            public_values: vec!["yes".to_owned()],
            closed_values: vec!["no".to_owned()],
            ..Target::Visibility.into()
        };
        bench.source.mapping = Some(Mapping {
            columns: [
                ("Number".to_owned(), Target::Id.into()),
                ("Title".to_owned(), Target::Title.into()),
                ("Web".to_owned(), web),
            ]
            .into(),
            ..Mapping::default()
        });
        Self(bench)
    }

    fn write(&self, text: &str) {
        let file = std::fs::File::create(&self.0.source.connection.address).unwrap();
        std::io::Write::write_all(&mut &file, text.as_bytes()).unwrap();
        // Written long enough ago not to be looked at twice.
        let before = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        file.set_modified(before).unwrap();
        self.0.later(24);
    }

    /// As the administration does, with the records hidden by now.
    fn read(&mut self, request: Request) -> (Result<Report, Failure>, Report) {
        self.0.source.policy.hidden = self.0.store.hidden_of("test").unwrap();
        let network = quick();
        let access = Access {
            network: &network,
            secrets: &NoSecrets,
            cancel: &Cancel::default(),
            today: None,
            folders: None,
            own: None,
        };
        let mut told = Report::default();
        let (store, source) = (&self.0.store, &self.0.source);
        let ended = sync(store, source, &access, request, &mut |r| told = r.clone());
        (ended, told)
    }

    fn public(&self) -> Vec<String> {
        let all = silene_store::Among::default();
        let page = self.0.store.changes(None, None, &all, None, 50).unwrap();
        let of = |c: &silene_store::Change| match c {
            silene_store::Change::Present(item) => Some(item.id.clone()),
            silene_store::Change::Deleted { .. } => None,
        };
        let mut ids: Vec<String> = page.changes.iter().filter_map(of).collect();
        ids.sort();
        ids
    }
}

#[test]
fn a_column_that_may_say_who_sees_a_record_is_not_passed_over() {
    let mut table = Table::new();
    table.write("Number;Title;Web\n1;One;yes\n2;Two;no\n3;Three;yes\n");
    assert_eq!(table.read(Request::default()).0.unwrap().records, 2);

    // One that nobody was asked about.
    table.write("Number;Title;Web;Confidential\n1;One;yes;yes\n3;Three;yes;no\n4;Four;yes;no\n");
    let (ended, told) = table.read(Request::default());
    let failure = ended.unwrap_err();
    assert_eq!(
        (failure.code, &*failure.detail),
        (Code::NewColumn, "Confidential")
    );
    assert_eq!(told.unanswered["Confidential"], ["yes", "no"]);
    assert_eq!(
        table.public(),
        ["test_1", "test_3"],
        "what was public stays"
    );
    // Something else new is only counted.
    table.write("Number;Title;Web;Remarks\n1;One;yes;a long story\n3;Three;yes;\n");
    let report = table.read(Request::default()).0.unwrap();
    assert_eq!((report.records, report.unread["Remarks"]), (2, 1));

    // The one that decided is gone, or says nothing.
    for gone in [
        "Number;Title\n1;One\n3;Three\n",
        "Number;Title;Web\n1;One;\n3;Three;\n",
    ] {
        table.write(gone);
        let (ended, told) = table.read(Request::default());
        assert_eq!(ended.unwrap_err().code, Code::ColumnGone);
        assert_eq!(told.unanswered["Web"], [""; 0]);
        assert_eq!(table.public(), ["test_1", "test_3"]);
    }

    // A new answer hides its record, and is told.
    table.write("Number;Title;Web\n1;One;yes\n3;Three;later\n5;Five;No\n6;Six;yes\n");
    let report = table.read(Request::default()).0.unwrap();
    assert_eq!(table.public(), ["test_1", "test_6"]);
    assert_eq!(report.unanswered["Web"], ["later"]);
    assert_eq!(report.unanswered.len(), 1);
}

#[test]
fn a_hidden_record_does_not_come_back_under_another_number() {
    let mut table = Table::new();
    let rows = |rows: &[(u32, &str)]| {
        let row = |(n, title): &(u32, &str)| format!("{n};{title};yes\n");
        let rows: String = rows.iter().map(row).collect();
        format!("Number;Title;Web\n{rows}")
    };
    table.write(&rows(&[(1, "One"), (2, "Two"), (3, "Three")]));
    assert_eq!(table.read(Request::default()).0.unwrap().records, 3);
    table.0.later(1);
    table.0.store.hide("test", "2", None).unwrap();
    // Nothing is asked while it is there, nor when it is gone and nothing
    // came that could be it.
    table.write(&rows(&[(1, "One"), (2, "Two"), (3, "Three"), (4, "Four")]));
    assert_eq!(table.read(Request::default()).0.unwrap().records, 3);
    table.write(&rows(&[(1, "One"), (3, "Three"), (4, "Four")]));
    assert_eq!(table.read(Request::default()).0.unwrap().records, 3);

    table.write(&rows(&[
        (11, "One"),
        (12, "Two"),
        (13, "Three"),
        (4, "Four"),
    ]));
    let (ended, told) = table.read(Request::default());
    assert_eq!(ended.unwrap_err().code, Code::HiddenLost);
    assert_eq!(told.lost, ["2"]);
    assert_eq!(table.public(), ["test_1", "test_3", "test_4"]);

    // The person hides it again, and says so.
    table.0.store.hide("test", "12", None).unwrap();
    let known = |id: &str| Request {
        allow_lost: [id.to_owned()].into(),
        ..Request::default()
    };
    // Of another one, they said nothing about this one.
    let (ended, _) = table.read(known("9"));
    assert_eq!(ended.unwrap_err().code, Code::HiddenLost);
    assert_eq!(table.read(known("2")).0.unwrap().records, 3);
    assert_eq!(table.public(), ["test_11", "test_13", "test_4"]);
    // Asked once.
    table.write(&rows(&[
        (11, "One"),
        (12, "Two"),
        (13, "Three"),
        (5, "Five"),
    ]));
    assert_eq!(table.read(Request::default()).0.unwrap().records, 3);
}

/// PMB may give for a day the copy it made of a record that has changed since.
#[test]
fn pmb_is_asked_again_for_the_changes_of_a_day() {
    let server = Server::start(|r| Shelf::default().answer(r));
    let address = format!("{}/ws/connector_out.php?source_id=1", server.address);
    let from = |kind: Kind| {
        let connection = Connection::new(kind, address.clone());
        let start = Start {
            since: Some("2026-12-20T10:00:00Z".to_owned()),
            resume: None,
        };
        quietly(&NoSecrets, |access| {
            let source = open(&connection, None, access).unwrap();
            source.read(&start, &mut |_| Ok(())).unwrap();
        });
        server.requests().last().unwrap().param("from")
    };
    assert_eq!(from(Kind::OaiPmh).as_deref(), Some("2026-12-20T09:55:00Z"));
    assert_eq!(from(Kind::Pmb).as_deref(), Some("2026-12-19T09:55:00Z"));
}

#[test]
fn what_was_read_twice_does_not_make_up_for_what_is_missing() {
    let bench = Bench::new(12);
    bench.sync();
    {
        let mut shelf = bench.shelf.lock().unwrap();
        (shelf.size, shelf.breaks_at) = (Some(12), Some(1));
    }
    let full = Request {
        full: true,
        ..Request::default()
    };
    assert_eq!(bench.run(full.clone()).unwrap_err().code, Code::ServerError);
    {
        // The list starts again, and gives 8 of the 12 records it announces.
        let mut shelf = bench.shelf.lock().unwrap();
        shelf.breaks_at = None;
        shelf.forgets.set(true);
        shelf.records.retain(|id, _| id.as_str() < "oai:t:08");
    }
    assert_eq!(bench.run(full).unwrap_err().code, Code::Incomplete);
    assert_eq!(bench.store.records().count(), 12);
}

#[test]
fn a_file_someone_is_writing_waits_and_one_that_was_sent_does_not() {
    use std::io::Write as _;
    use std::time::{Duration, Instant};
    let folder = Folder::new();
    let path = folder.0.join("export.csv");
    std::fs::write(&path, "Number;Title\n1;One\n").unwrap();
    let connection = Connection::new(Kind::File, path.to_string_lossy());
    let look = |own: Option<&std::path::Path>| {
        quietly(&NoSecrets, |access| {
            let access = Access { own, ..*access };
            let source = open(&connection, None, &access).unwrap();
            source.look(5).map(|_| ()).map_err(|f| f.code)
        })
    };

    let ended = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let writer = std::thread::spawn({
        let (ended, path) = (ended.clone(), path.clone());
        move || {
            while !ended.load(Ordering::Relaxed) {
                let file = std::fs::OpenOptions::new().append(true).open(&path);
                file.unwrap().write_all(b"2;Two\n").unwrap();
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    });
    assert_eq!(look(None), Err(Code::FileChanging));
    // The folder of someone else tells nothing of this one.
    let other = Folder::new();
    assert_eq!(look(Some(&other.0)), Err(Code::FileChanging));
    ended.store(true, Ordering::Relaxed);
    writer.join().unwrap();

    assert_eq!(look(None), Ok(()));
    let begun = Instant::now();
    assert_eq!(look(Some(&folder.0)), Ok(()));
    assert!(begun.elapsed() < Duration::from_secs(1));
}
