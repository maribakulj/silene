//! Against the real software, installed and filled by the scripts of
//! `tools/qualification`: three records anybody may see, and one that nobody
//! may. `SILENE_Q_URL` is the address a person would type.
#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/works.rs"]
mod works;
use common::{CANARY, quietly};
use silene_formats::mapping::{Mapping, Proposal, Target};
use silene_model::Domain;
use silene_policy::Policy;
use silene_sources::config::{Credential, Kind, Source};
use silene_sources::detect::{Public, State, detect, examine};
use silene_sources::http::Network;
use silene_sources::profiles::Access;
use silene_sources::schedule::Schedule;
use silene_sources::sync::{Request, sync};
use silene_store::Store;
use std::collections::BTreeMap;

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
            mapping
                .columns
                .insert(column.path, Target::Visibility.into());
        }
    }
    mapping
}

/// Finds the software from its address, reads all of it, then its changes.
fn qualify(software: &str, kind: Kind, domain: Domain, public: Public) {
    let url = env("URL").expect("SILENE_Q_URL");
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
        let found = detect(&url, false, access);
        println!("{} {:?}: {:?}", software, found.version, found.state);
        assert_eq!(found.software.map(|s| s.id), Some(software), "{found:?}");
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
    let source = Source {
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
    let store = Store::open(folder.join("silene.db")).unwrap();
    store.set_serving(true).unwrap();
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
        let again = sync(&store, &source, access, Request::default(), &mut |_| ()).unwrap();
        assert_eq!(again.records, 3);
    });
    // Whatever the store holds, the hidden record left no trace in it.
    drop(store);
    let mut titles = 0;
    for file in std::fs::read_dir(&folder).unwrap() {
        let bytes = std::fs::read(file.unwrap().path()).unwrap();
        let has = |what: &str| {
            bytes
                .windows(what.len())
                .filter(|w| *w == what.as_bytes())
                .count()
        };
        assert_eq!(has(CANARY), 0);
        titles += usize::from(has("Silene visible") > 0);
    }
    assert!(titles > 0);
    std::fs::remove_dir_all(&folder).unwrap();
}

macro_rules! software {
    ($($name:ident: $id:literal, $kind:ident, $domain:ident, $public:ident;)*) => {$(
        #[test]
        #[ignore = "needs the software: see .github/workflows/qualification.yml"]
        fn $name() {
            qualify($id, Kind::$kind, Domain::$domain, Public::$public);
        }
    )*};
}

/// The same engine, filled again, then asked at each visit.
macro_rules! asked_directly {
    ($($name:ident: $id:literal, $kind:ident;)*) => {$(
        #[test]
        #[ignore = "needs the software: see .github/workflows/qualification.yml"]
        fn $name() {
            qualify($id, Kind::$kind, Domain::Library, Public::Ask);
            works::ask_directly(Kind::$kind, &env("URL").expect("SILENE_Q_URL"));
        }
    )*};
}

asked_directly! {
    elasticsearch: "elasticsearch", Elasticsearch;
    opensearch: "opensearch", Opensearch;
    solr: "solr", Solr;
}

software! {
    koha: "koha", Koha, Library, Yes;
    pmb: "pmb", Pmb, Library, Ask;
    atom: "atom", Atom, Archive, Yes;
    archivesspace: "archivesspace", Archivesspace, Archive, Yes;
    collectiveaccess: "collectiveaccess", Collectiveaccess, Museum, Yes;
    omeka_s: "omeka_s", OmekaS, Museum, Yes;
    omeka_classic: "omeka_classic", OmekaClassic, Museum, Yes;
    dspace: "dspace", Dspace, Library, Yes;
    piwigo: "piwigo", Piwigo, Photo, Yes;
    resourcespace: "resourcespace", Resourcespace, Photo, Ask;
}
