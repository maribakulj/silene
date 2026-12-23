//! Against the real software, installed and filled by the scripts of
//! `tools/qualification`: three records anybody may see, and one that nobody
//! may. `SILENE_Q_URL` is the address a person would type.
#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/tap.rs"]
mod tap;
#[path = "common/works.rs"]
mod works;
use common::{CANARY, quietly};
use silene_formats::mapping::{Column, Mapping, Proposal, Target};
use silene_model::{Domain, Event, Participation, Record};
use silene_policy::Policy;
use silene_sources::config::{Credential, Kind, Part, Source};
use silene_sources::detect::{Public, State, detect, examine};
use silene_sources::http::Network;
use silene_sources::profiles::Access;
use silene_sources::schedule::Schedule;
use silene_sources::sync::{Request, sync};
use silene_store::{Change, Query, Store, system_clock};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use tap::Tap;

fn env(name: &str) -> Option<String> {
    let value = std::env::var(format!("SILENE_Q_{name}")).ok();
    value.filter(|v| !v.is_empty())
}

fn secrets() -> BTreeMap<String, Credential> {
    let user = env("USER");
    let credential = match (env("PASSWORD"), env("KEY")) {
        (Some(password), _) => Credential::Password {
            user: user.unwrap(),
            password,
        },
        (None, Some(key)) => Credential::Key { user, key },
        (None, None) => return BTreeMap::new(),
    };
    BTreeMap::from([("q".to_owned(), credential)])
}

/// The proposal as a person confirms it: this column does say who may see.
fn confirmed(proposal: Proposal) -> Mapping {
    let mut mapping = proposal.mapping();
    for column in proposal.columns {
        if column.target == Target::Visibility {
            let answered = Column {
                public_values: column.public_values,
                ..Target::Visibility.into()
            };
            mapping.columns.insert(column.path, answered);
        }
    }
    mapping
}

/// The three records of `tools/qualification/common.sh`. Later the first
/// becomes the fourth, the second is hidden and the third deleted.
const ONE: &str = "Silene visible violon";
const TWO: &str = "Silene visible hautbois";
const THREE: &str = "Silene visible clavecin";
const CHANGED: &str = "Silene visible basson";

/// When Silene learns that a record was hidden or deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Learns {
    /// At its next reading.
    Next,
    /// When it reads everything again: within a day.
    Day,
}
use Learns::{Day, Next};

/// What a record says beside its title.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Says {
    Author,
    Date,
    Number,
    Rights,
}
use Says::{Author, Date, Number, Rights};
const ALL: &[Says] = &[Author, Date, Number, Rights];

/// Which of the values of `tools/qualification/common.sh` for the record `n`
/// this one has, each where it belongs.
fn said(record: &Record, n: usize) -> Vec<Says> {
    let author = format!("Martin{n}, Anne");
    let number = format!("Q.{n}");
    let rights = format!("Droits Q.{n}");
    let year = 1900 + i32::try_from(n).unwrap();
    let named = |p: &Participation| p.agent.names.iter().any(|name| name.value == author);
    let dated = |e: &Event| {
        let span = e.date.as_ref();
        let years = span.and_then(|d| Some((d.begin?.year, d.end?.year)));
        years == Some((year, year))
    };
    let has = |what: &Says| match what {
        Author => record.makers().any(named),
        Date => record.events.iter().any(dated),
        Number => record.identifiers.iter().any(|i| i.value == number),
        Rights => {
            let mut texts = record
                .rights
                .iter()
                .flat_map(|r| [&r.statement, &r.credit])
                .flatten();
            texts.any(|t| t.value == rights)
        }
    };
    ALL.iter().copied().filter(has).collect()
}

/// Public identifiers by title, as a visitor finds them.
fn found(store: &Store) -> BTreeMap<String, String> {
    let page = store.search(&Query {
        limit: 100,
        ..Query::default()
    });
    let hits = page.unwrap().hits.into_iter().map(|h| h.item);
    hits.map(|i| (i.record.title().unwrap().value.clone(), i.id))
        .collect()
}

/// Nothing the store answers knows this record any more.
fn assert_gone(store: &Store, title: &str, id: &str) {
    let word = title.rsplit(' ').next().unwrap();
    let query = Query {
        text: Some(word.to_owned()),
        ..Query::default()
    };
    assert_eq!(store.search(&query).unwrap().total, 0, "{title}");
    assert!(store.get(id).unwrap().is_none(), "{title}");
    let change = store.change(id).unwrap();
    assert!(!matches!(change, Some(Change::Present(_))), "{title}");
    assert!(store.suggest(word, 10).unwrap().is_empty(), "{title}");
}

/// Finds the software from its address, reads all of it, then its changes:
/// `hidden` and `deleted` say how late it learns of them.
fn qualify(
    software: &str,
    kind: Kind,
    domain: Domain,
    public: Public,
    says: &[Says],
    hidden: Learns,
    deleted: Learns,
) -> Tap {
    let tap = Tap::on(&env("URL").expect("SILENE_Q_URL"));
    let url = &tap.url;
    let secrets = secrets();
    let (mut connection, mapping) = quietly(&secrets, |access| {
        let network = Network {
            timeout_s: 30,
            answer_s: 60,
            ..access.network.clone()
        };
        let access = &Access {
            network: &network,
            ..*access
        };
        let found = detect(url, false, access);
        println!("{} {:?}: {:?}", software, found.version, found.state);
        // SRU is a protocol: no software is named.
        let named = found.software.map_or("sru", |s| s.id);
        assert_eq!(named, software, "{found:?}");
        let mut connection = found.connection.expect("a connection");
        assert_eq!(connection.kind, kind);
        let mapping = match found.state {
            State::Ready => {
                assert_eq!(found.public, public);
                found.findings.mapping
            }
            State::NeedsAccount(_) => {
                connection.credential = Some("q".to_owned());
                examine(&connection, None, access).unwrap().mapping
            }
            other => panic!("{other:?}: {:?}", found.failures),
        };
        (connection, mapping.map(confirmed))
    });
    if let Some(set) = env("SET") {
        connection.options.sets.push(set);
    }

    let mut policy = Policy::proposed(domain);
    // What a person answers when the source says nothing.
    let told = mapping.as_ref().is_some_and(|m: &Mapping| {
        let mut targets = m.columns.values();
        targets.any(|c| c.target == Target::Visibility)
    });
    policy.unknown_visibility_is_public = public == Public::Ask && !told;
    let mut source = Source {
        key: "q".to_owned(),
        name: "Q".to_owned(),
        domain,
        connection,
        mapping,
        policy,
        schedule: Schedule::default(),
    };
    let folder = std::env::temp_dir().join(format!("silene-q-{software}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let ahead = Arc::new(AtomicI64::new(0));
    let hands = ahead.clone();
    let system = system_clock();
    let clock = Arc::new(move || system() + hands.load(Ordering::SeqCst));
    let store = Store::open_with_clock(folder.join("silene.db"), clock).unwrap();
    store.set_serving(true).unwrap();
    let mut address = String::new();
    quietly(&secrets, |access| {
        let network = Network {
            timeout_s: 30,
            answer_s: 60,
            ..access.network.clone()
        };
        let access = &Access {
            network: &network,
            ..*access
        };
        let first = sync(&store, &source, access, Request::default(), &mut |_| ()).unwrap();
        println!("{}", serde_json::to_string(&first).unwrap());
        assert_eq!(first.records, 3, "the public records and no other");
        // The person says what the institution's own word means.
        let words: Vec<_> = first.unknown_parts.into_iter().collect();
        if software == "collectiveaccess" {
            assert_eq!(words, [("peintre".to_owned(), 1)]);
            assert!(store.suggest("Martin1", 10).unwrap().is_empty());
            let author = ("peintre".to_owned(), Part::Author);
            source.connection.options.parts = [author].into();
        } else {
            assert_eq!(words, []);
        }
        let read = || sync(&store, &source, access, Request::default(), &mut |_| ()).unwrap();
        assert_eq!(read().records, 3);

        let before = found(&store);
        assert_eq!(Vec::from_iter(before.keys()), [THREE, TWO, ONE]);
        for (n, title) in [ONE, TWO, THREE].into_iter().enumerate() {
            let record = store.get(&before[title]).unwrap().unwrap().record;
            assert_eq!(said(&record, n + 1), says, "{record:#?}");
        }
        let later = env("LATER").expect("SILENE_Q_LATER");
        let done = std::process::Command::new("bash")
            .arg(later)
            .stdout(std::process::Stdio::null())
            .status();
        assert!(done.unwrap().success(), "the changes were not made");
        let next = read();
        println!("{}", serde_json::to_string(&next).unwrap());
        let after = found(&store);
        assert_eq!(after.get(CHANGED), before.get(ONE), "changed in place");
        assert!(!after.contains_key(ONE));
        let learnt = |title| if after.contains_key(title) { Day } else { Next };
        assert_eq!((learnt(TWO), learnt(THREE)), (hidden, deleted));

        // The last ordinary reading of the day.
        ahead.fetch_add(18 * 3600, Ordering::SeqCst);
        assert!(read().full);
        assert_eq!(Vec::from_iter(found(&store).keys()), [CHANGED]);
        for title in [ONE, TWO, THREE] {
            let id = &before[title];
            if title == ONE {
                let record = store.get(id).unwrap().unwrap().record;
                assert_eq!(record.titles.len(), 1);
                address = record.media.iter().map(|m| m.url.as_str()).collect();
            } else {
                assert_gone(&store, title, id);
            }
        }
    });
    tap.only_read(kind);
    // Whatever the store holds, what is hidden left no trace in it. Words are
    // kept without their beginning when the one before has the same.
    drop(store);
    let mut titles = 0;
    for file in std::fs::read_dir(&folder).unwrap() {
        let bytes = std::fs::read(file.unwrap().path()).unwrap();
        let has = |what: &str| bytes.windows(what.len()).any(|w| w == what.as_bytes());
        for gone in [
            CANARY, "canary", "iolon", "utbois", "avecin", "artin2", "artin3", "artin4",
        ] {
            // AtoM never changes an address, and makes it of the first title.
            assert!(!has(gone) || address.contains(gone), "{gone}");
        }
        titles += usize::from(has(CHANGED));
    }
    assert!(titles > 0);
    std::fs::remove_dir_all(&folder).unwrap();
    tap
}

macro_rules! software {
    ($($name:ident: $id:literal, $kind:ident, $domain:ident, $public:ident, $says:expr, $hidden:ident, $deleted:ident;)*) => {$(
        #[test]
        #[ignore = "needs the software: see .github/workflows/qualification.yml"]
        fn $name() {
            qualify($id, Kind::$kind, Domain::$domain, Public::$public, $says, $hidden, $deleted);
        }
    )*};
}

/// The same engine, filled again, then asked at each visit.
macro_rules! asked_directly {
    ($($name:ident: $id:literal, $kind:ident;)*) => {$(
        #[test]
        #[ignore = "needs the software: see .github/workflows/qualification.yml"]
        fn $name() {
            let tap = qualify($id, Kind::$kind, Domain::Library, Public::Ask, ALL, Next, Next);
            works::ask_directly(Kind::$kind, &env("URL").unwrap(), &tap.url);
            tap.only_read(Kind::$kind);
        }
    )*};
}

asked_directly! {
    elasticsearch: "elasticsearch", Elasticsearch;
    opensearch: "opensearch", Opensearch;
    solr: "solr", Solr;
}

// Those that say Day list what changed, and nothing of what went.
software! {
    koha: "koha", Koha, Library, Yes, &[Author, Date, Rights], Next, Next;
    pmb: "pmb", Pmb, Library, Ask, &[Author, Date], Next, Next;
    atom: "atom", Atom, Archive, Yes, ALL, Day, Day;
    archivesspace: "archivesspace", Archivesspace, Archive, Yes, ALL, Next, Next;
    collectiveaccess: "collectiveaccess", Collectiveaccess, Museum, Yes, ALL, Next, Next;
    collectionspace: "collectionspace", Collectionspace, Museum, Yes, ALL, Day, Day;
    phraseanet: "phraseanet", Phraseanet, Photo, Ask, ALL, Next, Next;
    zebra: "sru", Sru, Library, Ask, ALL, Next, Next;
    omeka_s: "omeka_s", OmekaS, Museum, Yes, ALL, Day, Day;
    omeka_classic: "omeka_classic", OmekaClassic, Museum, Yes, ALL, Day, Day;
    dspace: "dspace", Dspace, Library, Yes, ALL, Day, Day;
    piwigo: "piwigo", Piwigo, Photo, Yes, &[Author, Date], Next, Next;
    resourcespace: "resourcespace", Resourcespace, Photo, Ask, &[Date], Next, Next;
}
