//! Links to the authorities, from the question to the published record. The
//! answers are those of `fixtures/authorities`; the catalogues are constructed.
#![allow(clippy::unwrap_used)]

mod common;
use common::{CANARY, Reply, Request as Asked, Server, json, ok, quick, status};
use silene_model::{Domain, Match, Point, Record, SourceRecord, Visibility};
use silene_policy::{Context, Decision, Field, Policy};
use silene_sources::config::{Connection, Kind, NoSecrets, Source};
use silene_sources::failure::Code;
use silene_sources::http::Cancel;
use silene_sources::profiles::Access;
use silene_sources::reconcile::{
    Authority, Online, Proposal, Reason, Reconciler, Show, Slot, Standing, Topic, Verdict,
};
use silene_sources::schedule::Schedule;
use silene_sources::sync::{Request, sync};
use silene_store::{Mode, Store};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use url::Url;

struct Bench {
    folder: PathBuf,
    store: Store,
    links: Reconciler,
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn empty() -> Bench {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::SeqCst);
    let folder = std::env::temp_dir().join(format!("silene-links-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let store = Store::open(folder.join("silene.db")).unwrap();
    let links = Reconciler::new(store.clone());
    links.allow(&Authority::ALL.into()).unwrap();
    Bench {
        folder,
        store,
        links,
    }
}

fn policy() -> Policy {
    let mut policy = Policy::proposed(Domain::Museum);
    policy.unknown_visibility_is_public = true;
    policy.fields.remove(&Field::Subjects);
    policy.fields.insert(Field::Coordinates);
    policy
}

fn fill(bench: &Bench, records: &[serde_json::Value]) {
    fill_under(&policy(), bench, records);
}

fn fill_under(policy: &Policy, bench: &Bench, records: &[serde_json::Value]) {
    let context = Context {
        today: Point::parse_iso("2026-12-22").unwrap(),
    };
    let mut reading = bench.store.begin("m", Mode::Full, 1).unwrap();
    for r in records {
        let record: Record = serde_json::from_value(r.clone()).unwrap();
        let given = SourceRecord::new(record, Visibility::Public);
        match policy.apply(given, &context) {
            Decision::Publish { record, .. } => {
                reading.put(&record).unwrap();
            }
            Decision::Refuse(why) => panic!("{why:?}"),
        }
    }
    reading.commit(None, true).unwrap();
}

fn work(id: &str, maker: serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "id": id,
        "domain": "museum",
        "kind": "object",
        "titles": [{"text": {"value": format!("Work {id}")}}],
        "events": [{
            "kind": "production",
            "date": {"display": {"value": "1822"}, "begin": {"year": 1822}, "end": {"year": 1822}},
            "participations": [{"agent": maker, "role": "creator"}],
        }],
    })
}

fn person(name: &str, born: Option<&str>, died: Option<&str>) -> serde_json::Value {
    let mut out = serde_json::json!({"names": [{"value": name}], "kind": "person"});
    let year = |y: &str| y.parse::<i32>().unwrap();
    for (key, given) in [("birth", born), ("death", died)] {
        if let Some(y) = given.map(year) {
            out[key] = serde_json::json!({"begin": {"year": y}, "end": {"year": y}});
        }
    }
    out
}

fn fixture(name: &str) -> String {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/authorities/");
    std::fs::read_to_string(format!("{folder}{name}")).unwrap()
}

/// All the authorities on one machine, with their recorded answers.
fn authorities() -> Server {
    Server::start(|r| {
        let form = r.body.starts_with("queries=");
        let step = if form { "queries" } else { "extend" };
        let ulan = r.body.contains("%2Fulan");
        match r.path() {
            "/vocab/reconcile/" if ulan => json(fixture(&format!("ulan-{step}.json"))),
            "/vocab/reconcile/" => json(fixture(&format!("aat-{step}.json"))),
            "/fr/api" => {
                let place = r.body.contains("Q56061") || r.body.contains("P1566");
                let of = if place { "place" } else { "agent" };
                let recorded = fixture(&format!("wikidata-{of}-{step}.json"));
                // No group of this name, when one was asked about too.
                json(match r.body.contains("Q43229") {
                    true => recorded.replacen('{', "{\"q1\":{\"result\":[]},", 1),
                    false => recorded,
                })
            }
            "/viaf/AutoSuggest" => json(fixture("viaf.json")),
            "/Sru/Solr" => json(fixture("idref.json")),
            "/sru/authorities" if r.param("query").unwrap().contains("ller") => {
                ok("text/xml", fixture("gnd-homonyms.xml"))
            }
            "/sru/authorities" => ok("text/xml", fixture("gnd-one.xml")),
            "/searchJSON" => json(fixture("geonames-refused.json")),
            _ => status(404),
        }
    })
}

fn ask(
    bench: &Bench,
    server: &Url,
    topic: &Topic,
    authority: Authority,
) -> Result<Proposal, silene_sources::failure::Failure> {
    let online = Online {
        network: &quick(),
        cancel: &Cancel::default(),
        geonames: Some("somebody"),
        lang: "fr",
        instead: Some(server),
    };
    bench.links.ask(topic, authority, &online, false)
}

fn first(bench: &Bench, slot: Slot, authority: Authority) -> Topic {
    let list = bench.links.list(slot, authority, Show::Undecided, 0, 10);
    list.unwrap().items[0].topic.clone()
}

#[test]
fn every_authority_finds_the_painter_and_says_why() {
    let server = authorities();
    let bench = empty();
    let friedrich = person("Caspar David Friedrich", Some("1774"), Some("1840"));
    fill(&bench, &[work("1", friedrich)]);
    let topic = first(&bench, Slot::Agent, Authority::Gnd);
    for (authority, iri) in [
        (Authority::Ulan, "http://vocab.getty.edu/ulan/500116242"),
        (Authority::Gnd, "https://d-nb.info/gnd/118535889"),
        (Authority::Idref, "http://www.idref.fr/031876129/id"),
        (Authority::Viaf, "http://viaf.org/viaf/12145857793223021180"),
        (
            Authority::Wikidata,
            "http://www.wikidata.org/entity/Q104884",
        ),
    ] {
        let found = ask(&bench, &server.url("/"), &topic, authority).unwrap();
        assert_eq!(found.standing, Standing::Strong, "{authority:?} {found:?}");
        let best = &found.candidates[0];
        assert_eq!(best.matches[0].iri, iri);
        let exact = best.reasons.iter().filter(|r| {
            let years = silene_sources::reconcile::Agreement::Exact;
            matches!(r, Reason::Birth { fit, .. } | Reason::Death { fit, .. } if *fit == years)
        });
        assert_eq!(exact.count(), 2, "{best:?}");
    }
}

/// "Épopées" is in one index of IdRef only. The shape of the answer is that of
/// the service, asked on 2026-12-22.
#[test]
fn a_kind_of_work_is_sought_among_the_subjects_of_idref() {
    let server = Server::start(|r| {
        let asked = r.param("q").unwrap();
        let docs = match asked.contains("formgenreheading_t:(epopees)") {
            true => serde_json::json!([{"ppn_z": "027247538", "recordtype_z": "v",
                "affcourt_z": "Épopées"}]),
            false => serde_json::json!([]),
        };
        json(serde_json::json!({"response": {"numFound": 1, "docs": docs}}).to_string())
    });
    let bench = empty();
    let mut record = work("1", person("X", None, None));
    record["subjects"] = serde_json::json!([
        {"type": "concept", "concept": {"labels": [{"value": "Épopées"}]}}
    ]);
    let mut open = policy();
    open.fields.insert(Field::Subjects);
    fill_under(&open, &bench, &[record]);
    let topic = first(&bench, Slot::Subject, Authority::Idref);
    let found = ask(&bench, &server.url("/"), &topic, Authority::Idref).unwrap();
    assert_eq!(found.standing, Standing::Possible, "{found:?}");
    assert_eq!(
        found.candidates[0].entry.iri,
        "http://www.idref.fr/027247538/id"
    );
}

#[test]
fn without_dates_or_with_homonyms_nothing_is_sure() {
    let server = authorities();
    let bench = empty();
    let records = [
        work("1", person("Caspar David Friedrich", None, None)),
        work("2", person("Johann Müller", None, None)),
    ];
    fill(&bench, &records);
    let list = bench
        .links
        .list(Slot::Agent, Authority::Gnd, Show::Undecided, 0, 10);
    for item in list.unwrap().items {
        let found = ask(&bench, &server.url("/"), &item.topic, Authority::Gnd).unwrap();
        match item.label.as_str() {
            "Johann Müller" => {
                // Born in 1888, 1902 and 1913: too late for a work of 1822.
                assert_eq!(found.standing, Standing::Nothing);
                assert_eq!(found.excluded.len(), 3, "{found:?}");
                assert!(found.more);
            }
            _ => assert_eq!(found.standing, Standing::Possible),
        }
    }
    let bench = empty();
    let mut undated = work("3", person("Johann Müller", None, None));
    undated["events"][0].as_object_mut().unwrap().remove("date");
    fill(&bench, &[undated]);
    let topic = first(&bench, Slot::Agent, Authority::Gnd);
    let found = ask(&bench, &server.url("/"), &topic, Authority::Gnd).unwrap();
    assert_eq!(found.standing, Standing::Ambiguous);
    assert_eq!(found.candidates.len(), 3);
}

#[test]
fn a_life_that_contradicts_is_no_candidate() {
    let server = authorities();
    let bench = empty();
    let other = person("Caspar David Friedrich", Some("1901"), Some("1970"));
    fill(&bench, &[work("1", other)]);
    let topic = first(&bench, Slot::Agent, Authority::Gnd);
    let found = ask(&bench, &server.url("/"), &topic, Authority::Gnd).unwrap();
    assert_eq!(found.standing, Standing::Nothing);
    assert_eq!(found.excluded.len(), 1);
}

#[test]
fn a_disputed_birth_is_to_be_checked() {
    let server = authorities();
    let bench = empty();
    // The painter died in 1840; this catalogue has him born in 1770.
    let friedrich = person(
        "Dr. \"Caspar\" David * Friedrich",
        Some("1770"),
        Some("1840"),
    );
    fill(&bench, &[work("1", friedrich)]);
    let topic = first(&bench, Slot::Agent, Authority::Gnd);
    let found = ask(&bench, &server.url("/"), &topic, Authority::Gnd).unwrap();
    assert_eq!(found.standing, Standing::Possible);
    let asked = server.requests()[0].param("query").unwrap();
    assert_eq!(asked, "(PER all \"Caspar David Friedrich\" and BBG=Tp*)");
}

#[test]
fn one_entry_the_getty_cannot_write_does_not_hide_the_others() {
    let bad = "aat%2F300041402";
    let server = Server::start(move |r| {
        if r.body.starts_with("queries=") {
            json(fixture("aat-queries.json"))
        } else if r.body.contains(bad) {
            status(422)
        } else {
            json(fixture("aat-extend.json"))
        }
    });
    let bench = empty();
    let mut record = work("1", person("X", None, None));
    record["techniques"] = serde_json::json!([{"labels": [{"value": "Xylography"}]}]);
    fill(&bench, &[record]);
    let topic = first(&bench, Slot::Technique, Authority::Aat);
    let found = ask(&bench, &server.url("/"), &topic, Authority::Aat).unwrap();
    assert_eq!(found.standing, Standing::Possible);
    let entry = &found.candidates[0].entry;
    assert_eq!(entry.label, "xylography");
    assert!(
        entry.within.contains(&"Activities Facet".into()),
        "{entry:?}"
    );
}

#[test]
fn places_are_sure_only_inside_what_the_catalogue_says() {
    let server = authorities();
    let bench = empty();
    let mut records = Vec::new();
    for (id, name) in [
        ("1", "Leipzig"),
        ("2", "Leipzig (Allemagne)"),
        ("3", "Leipzig, Canada"),
    ] {
        let mut record = work(id, person("X", None, None));
        record["events"][0]["places"] = serde_json::json!([{"names": [{"value": name}]}]);
        records.push(record);
    }
    fill(&bench, &records);
    let list = bench
        .links
        .list(Slot::Place, Authority::Wikidata, Show::Undecided, 0, 10);
    for item in list.unwrap().items {
        let found = ask(&bench, &server.url("/"), &item.topic, Authority::Wikidata).unwrap();
        // In Germany, the city and the district around it.
        let (city, village) = ("Q2079", "Q6520140");
        let (standing, first) = match item.label.as_str() {
            "Leipzig, Canada" => (Standing::Strong, village),
            _ => (Standing::Ambiguous, city),
        };
        assert_eq!(found.standing, standing, "{} {found:?}", item.label);
        assert!(found.candidates[0].entry.iri.ends_with(first));
        assert_eq!(
            ask(&bench, &server.url("/"), &item.topic, Authority::Geonames)
                .unwrap_err()
                .code,
            Code::RateLimited
        );
    }
}

fn painting(id: &str, material: &str) -> serde_json::Value {
    let mut record = work(id, person("X", None, None));
    record["materials"] = serde_json::json!([{"labels": [{"value": material, "lang": "fr"}]}]);
    record
}

#[test]
fn a_term_is_decided_once_for_all_its_records() {
    let bench = empty();
    let mut records: Vec<_> = (0..4)
        .map(|n| painting(&n.to_string(), "Huile sur toile"))
        .collect();
    records.push(painting("4", "huile sur TOILE"));
    records.push(painting("5", "Bronze"));
    records.push(painting("6", "matière inconnue"));
    fill(&bench, &records);
    let links = &bench.links;
    let of = |show| {
        let list = links.list(Slot::Material, Authority::Aat, show, 0, 10);
        list.unwrap().items
    };
    let todo = of(Show::Undecided);
    let said: Vec<_> = todo
        .iter()
        .map(|i| {
            (
                i.label.as_str(),
                i.records,
                i.proposal.as_ref().map(|p| p.standing),
            )
        })
        .collect();
    assert_eq!(
        said,
        [
            ("Huile sur toile", 5, Some(Standing::Possible)),
            ("Bronze", 1, Some(Standing::Strong)),
            ("matière inconnue", 1, None),
        ]
    );
    let oil = &todo[0];
    let detail = links.detail(&oil.topic, Authority::Aat).unwrap().unwrap();
    assert_eq!(detail.known.examples.len(), 5);
    assert_eq!(detail.known.examples[0].1, "Work 0");
    let matches = oil.proposal.as_ref().unwrap().candidates[0].matches.clone();
    assert_eq!(matches.len(), 2);
    assert!(matches.iter().all(|m| m.part));

    // Nothing is public before the decision is.
    let shown = |id: &str| bench.store.get(id).unwrap().unwrap().record.materials[0].clone();
    let id = &detail.known.examples[0].0;
    assert!(shown(id).matches.is_empty());
    let accept = Verdict::Accepted {
        matches: matches.clone(),
    };
    links.decide(&oil.topic, Authority::Aat, accept).unwrap();
    assert!(links.is_pending().unwrap());
    assert_eq!(links.publish().unwrap(), 5);
    assert_eq!(links.publish().unwrap(), 0);
    assert_eq!(shown(id).matches, matches);
    assert!(
        shown(id).ids.is_empty(),
        "the source still says what it said"
    );
    assert_eq!(of(Show::Accepted)[0].records, 5);
    assert_eq!(of(Show::Undecided).len(), 2);
    let progress = links.progress(Slot::Material, Authority::Aat).unwrap();
    assert_eq!((progress.terms, progress.accepted), (3, 1));
    assert_eq!((progress.citations, progress.citations_linked), (7, 5));

    links.undo(&oil.topic, Authority::Aat).unwrap();
    assert_eq!(links.publish().unwrap(), 5);
    assert!(shown(id).matches.is_empty());
    assert_eq!(of(Show::Undecided).len(), 3);

    for (n, verdict) in [Verdict::Refused, Verdict::Postponed]
        .into_iter()
        .enumerate()
    {
        links
            .decide(&todo[n].topic, Authority::Aat, verdict)
            .unwrap();
    }
    assert_eq!(links.publish().unwrap(), 0);
    assert_eq!(of(Show::Refused)[0].label, "Huile sur toile");
    assert_eq!(of(Show::Postponed)[0].label, "Bronze");
    assert_eq!(of(Show::Undecided).len(), 1);
}

#[test]
fn the_page_of_an_entity_does_not_move_when_its_link_is_accepted() {
    let bench = empty();
    let hugo = person("Hugo, Victor", Some("1802"), Some("1885"));
    fill(&bench, &[work("1", hugo)]);
    let topic = first(&bench, Slot::Agent, Authority::Idref);
    assert!(bench.store.entity(&topic.key).unwrap().is_some());
    let accept = Verdict::Accepted {
        matches: vec![Match {
            iri: "https://www.idref.fr/026927608".into(),
            label: Some("Hugo, Victor (1802-1885)".into()),
            part: false,
        }],
    };
    let ruling = bench
        .links
        .decide(&topic, Authority::Idref, accept)
        .unwrap();
    assert_eq!(bench.links.publish().unwrap(), 1);
    let entity = bench.store.entity(&topic.key).unwrap().unwrap();
    assert!(entity.iris.is_empty(), "the source gives none");
    assert_eq!(entity.validated, ["http://www.idref.fr/026927608/id"]);
    let item = bench
        .links
        .detail(&topic, Authority::Idref)
        .unwrap()
        .unwrap()
        .item;
    assert_eq!(item.ruling, Some(ruling));

    // What is not of the authority, or not one person, is not taken.
    for iris in [
        vec!["https://evil.example/026927608"],
        vec!["javascript:alert(1)"],
        vec![
            "http://www.idref.fr/026927608/id",
            "http://www.idref.fr/02732976X/id",
        ],
        vec![],
    ] {
        let matches = iris
            .iter()
            .map(|iri| Match {
                iri: (*iri).into(),
                ..Match::default()
            })
            .collect();
        let verdict = Verdict::Accepted { matches };
        let taken = bench.links.decide(&topic, Authority::Idref, verdict);
        assert!(taken.is_err(), "{iris:?}");
    }
}

/// An OAI-PMH server of Dublin Core, all of it each time.
fn catalogue(makers: Arc<Mutex<Vec<String>>>) -> Server {
    Server::start(move |r| {
        let body = match r.param("verb").unwrap().as_str() {
            "Identify" => "<Identify><repositoryName>T</repositoryName><granularity>YYYY-MM-DD</granularity><deletedRecord>no</deletedRecord></Identify>".to_owned(),
            "ListMetadataFormats" => "<ListMetadataFormats><metadataFormat><metadataPrefix>oai_dc</metadataPrefix><metadataNamespace>http://www.openarchives.org/OAI/2.0/oai_dc/</metadataNamespace></metadataFormat></ListMetadataFormats>".to_owned(),
            _ => {
                let makers = makers.lock().unwrap();
                let records: String = makers.iter().enumerate().map(|(n, maker)| format!("<record><header><identifier>{CANARY}:{n}</identifier><datestamp>2026-01-01</datestamp></header><metadata><dc xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns=\"http://www.openarchives.org/OAI/2.0/oai_dc/\"><dc:title>T{n}</dc:title><dc:creator>{maker}</dc:creator><dc:subject>{CANARY} withheld</dc:subject></dc></metadata></record>")).collect();
                format!("<ListRecords>{records}</ListRecords>")
            }
        };
        ok(
            "text/xml",
            format!("<OAI-PMH><responseDate>2026-12-22T10:00:00Z</responseDate>{body}</OAI-PMH>"),
        )
    })
}

fn source(server: &Server) -> Source {
    Source {
        key: "test".into(),
        name: "Test".into(),
        domain: Domain::Museum,
        connection: Connection::new(Kind::OaiPmh, format!("{}/oai", server.address)),
        mapping: None,
        policy: policy(),
        schedule: Schedule::default(),
    }
}

fn read(bench: &Bench, source: &Source, heard: &mut dyn FnMut()) {
    let network = quick();
    let access = Access {
        network: &network,
        secrets: &NoSecrets,
        cancel: &Cancel::default(),
        today: None,
        folders: None,
        own: None,
    };
    let request = Request {
        full: true,
        allow_shrink: Some(0),
        ..Request::default()
    };
    sync(&bench.store, source, &access, request, &mut |_| heard()).unwrap();
}

fn linked(bench: &Bench, topic: &Topic) -> Vec<usize> {
    let kind = silene_store::TermKind::Entity(silene_store::EntityKind::Agent);
    let records = bench.store.records_of(kind, &topic.key, 10).unwrap();
    let agents = records.iter().map(|r| {
        let events = r.record.events.iter();
        let mut agents = events.flat_map(|e| &e.participations).map(|p| &p.agent);
        agents.next().unwrap().matches.len()
    });
    agents.collect()
}

#[test]
fn decisions_outlive_every_reading() {
    let makers = Arc::new(Mutex::new(vec!["Hugo, Victor (1802-1885)".to_owned(); 3]));
    let server = catalogue(makers.clone());
    let source = source(&server);
    let bench = empty();
    read(&bench, &source, &mut || ());
    let topic = first(&bench, Slot::Agent, Authority::Viaf);
    let accept = || Verdict::Accepted {
        matches: vec![Match {
            iri: "http://viaf.org/viaf/9847974".into(),
            ..Match::default()
        }],
    };
    bench
        .links
        .decide(&topic, Authority::Viaf, accept())
        .unwrap();
    bench.links.publish().unwrap();
    assert_eq!(linked(&bench, &topic), [1, 1, 1]);

    read(&bench, &source, &mut || ());
    assert_eq!(linked(&bench, &topic), [1, 1, 1]);
    // The term leaves the catalogue, then comes back.
    let gone = std::mem::replace(&mut *makers.lock().unwrap(), vec!["Other".into()]);
    read(&bench, &source, &mut || ());
    assert!(linked(&bench, &topic).is_empty());
    *makers.lock().unwrap() = gone;
    read(&bench, &source, &mut || ());
    assert_eq!(linked(&bench, &topic), [1, 1, 1]);

    // Undone while the source is being read: the reading does not bring it back.
    let mut once = Some(());
    read(&bench, &source, &mut || {
        if once.take().is_some() {
            bench.links.undo(&topic, Authority::Viaf).unwrap();
            bench.links.publish().unwrap();
        }
    });
    assert_eq!(linked(&bench, &topic), [0, 0, 0]);
}

#[test]
fn decisions_travel_as_a_file() {
    let bench = empty();
    let hugo = person("=Hugo, Victor", Some("1802"), Some("1885"));
    fill(&bench, &[work("1", hugo), painting("2", "Huile sur toile")]);
    let agent = first(&bench, Slot::Agent, Authority::Viaf);
    let links = &bench.links;
    let one = Match {
        iri: "http://viaf.org/viaf/9847974".into(),
        label: Some("Hugo, \"Victor\"".into()),
        part: false,
    };
    let accept = |matches| Verdict::Accepted { matches };
    links
        .decide(&agent, Authority::Viaf, accept(vec![one]))
        .unwrap();
    links
        .decide(&agent, Authority::Ulan, Verdict::Refused)
        .unwrap();
    let oil = links
        .list(Slot::Material, Authority::Aat, Show::Undecided, 0, 1)
        .unwrap()
        .items
        .remove(0);
    let parts = oil.proposal.unwrap().candidates[0].matches.clone();
    links
        .decide(&oil.topic, Authority::Aat, accept(parts))
        .unwrap();

    let (csv, json) = (links.export_csv().unwrap(), links.export_json().unwrap());
    assert!(csv.contains("'=Hugo"), "{csv}");
    for text in [&csv, &json, &csv.replace("\r\n", "\n")] {
        let other = empty();
        let hugo = person("=Hugo, Victor", Some("1802"), Some("1885"));
        fill(&other, &[work("1", hugo), painting("2", "Huile sur toile")]);
        let done = other.links.import(text).unwrap();
        assert_eq!((done.taken, done.same, done.refused.len()), (3, 0, 0));
        assert_eq!(other.links.export_json().unwrap(), json);
        assert_eq!(other.links.publish().unwrap(), 2);
        assert_eq!(other.links.import(text).unwrap().same, 3);
    }

    let other = empty();
    assert!(other.links.import("title,maker\nA,B\n").is_err());
    assert!(other.links.import("{\"silene\": \"backup\"}").is_err());
    let hostile = csv.replace("http://viaf.org/viaf/9847974", "https://evil.example/1");
    let done = other.links.import(&hostile).unwrap();
    assert_eq!((done.taken, done.refused.len()), (2, 1));
}

#[test]
fn only_the_name_leaves_and_only_when_allowed() {
    let server = authorities();
    let makers = Arc::new(Mutex::new(vec![
        "Friedrich, Caspar David (1774-1840)".into(),
    ]));
    let catalogue = catalogue(makers);
    let bench = empty();
    read(&bench, &source(&catalogue), &mut || ());
    let topic = first(&bench, Slot::Agent, Authority::Gnd);

    bench.links.allow(&BTreeSet::new()).unwrap();
    let refused = ask(&bench, &server.url("/"), &topic, Authority::Gnd);
    assert_eq!(refused.unwrap_err().code, Code::BadConfiguration);
    assert!(server.requests().is_empty());

    bench.links.allow(&Authority::ALL.into()).unwrap();
    for authority in Authority::ALL {
        let detail = bench.links.detail(&topic, authority).unwrap().unwrap();
        let Some(question) = detail.question else {
            assert!(!authority.answers(Slot::Agent));
            continue;
        };
        assert_eq!(question.words, "Friedrich, Caspar David");
        ask(&bench, &server.url("/"), &topic, authority).unwrap();
        let sent = server.requests().len();
        ask(&bench, &server.url("/"), &topic, authority).unwrap();
        assert_eq!(server.requests().len(), sent, "kept: {authority:?}");
    }
    assert!(!server.requests().is_empty());
    for r in server.requests() {
        let all = format!("{} {:?} {}", r.target, r.headers, r.body);
        for word in [CANARY, "1774", "1840", "T0", "withheld", &topic.key] {
            assert!(!all.contains(word), "{word} in {all}");
        }
        let agent = r.header("user-agent").unwrap();
        assert!(agent.starts_with("Silene"), "{agent}");
    }
    // Nor is it kept.
    for space in ["reconcile", "reconcile.answer", "reconcile.ruling"] {
        let kept: Vec<(String, serde_json::Value)> = bench.store.state_list(space).unwrap();
        assert!(!format!("{kept:?}").contains(CANARY));
    }
}

fn hostile(answer: impl Fn(&Asked) -> Reply + Send + Sync + 'static) {
    let server = Server::start(answer);
    let bench = empty();
    let friedrich = person("Caspar David Friedrich", Some("1774"), Some("1840"));
    let mut record = work("1", friedrich);
    record["events"][0]["places"] = serde_json::json!([{"names": [{"value": "Leipzig"}]}]);
    fill(&bench, &[record]);
    for slot in [Slot::Agent, Slot::Place] {
        let topic = first(&bench, slot, Authority::Wikidata);
        for authority in Authority::ALL.into_iter().filter(|a| a.answers(slot)) {
            // A failure or nothing; never a candidate, a panic or a wait.
            if let Ok(found) = ask(&bench, &server.url("/"), &topic, authority) {
                assert_eq!(found.standing, Standing::Nothing, "{authority:?} {found:?}");
                assert!(found.candidates.is_empty() && found.excluded.is_empty());
            }
        }
    }
}

#[test]
fn hostile_answers_give_nothing() {
    hostile(|_| status(500));
    hostile(|_| {
        ok(
            "text/html",
            "<html><body>Making sure you are not a bot</body></html>",
        )
    });
    hostile(|_| json("null"));
    hostile(|_| json("[]"));
    hostile(|_| {
        json(
            "{\"q0\": {\"result\": \"x\"}, \"result\": 3, \"rows\": [], \"response\": {\"docs\": {}}, \"geonames\": 1}",
        )
    });
    // Addresses of elsewhere, in every shape.
    hostile(|r| {
        if r.path() == "/sru/authorities" {
            return ok(
                "text/xml",
                "<r><numberOfRecords>1</numberOfRecords><records><record><recordData><rdf:RDF xmlns:rdf=\"x\"><rdf:Description rdf:about=\"https://evil.example/gnd/118535889\"><preferredNameForThePerson>Friedrich, Caspar David</preferredNameForThePerson></rdf:Description></rdf:RDF></recordData></record></records></r>",
            );
        }
        json(
            "{\"q0\":{\"result\":[{\"id\":\"javascript:alert(1)\",\"name\":\"Friedrich, Caspar David\"},{\"id\":\"../../500116242?x\",\"name\":\"Leipzig\"}]},\"rows\":{},\"result\":[{\"displayForm\":\"Friedrich, Caspar David, 1774-1840\",\"nametype\":\"personal\",\"viafid\":\"1/../../evil\"}],\"response\":{\"numFound\":1,\"docs\":[{\"ppn_z\":\"x y\",\"affcourt_z\":\"Friedrich, Caspar David (1774-1840)\"}]},\"geonames\":[{\"geonameId\":\"5\",\"name\":\"Leipzig\"}]}",
        )
    });
    // More than Silene agrees to read.
    hostile(|_| json(format!("[\"{}\"]", "x".repeat(3 << 20))));
}

/// The second step answers with something else than a table of the entries.
#[test]
fn rows_that_are_no_table_are_not_understood() {
    let bench = empty();
    let friedrich = person("Caspar David Friedrich", Some("1774"), Some("1840"));
    fill(&bench, &[work("1", friedrich)]);
    let topic = first(&bench, Slot::Agent, Authority::Gnd);
    for rows in ["[]", "[{}]", "\"x\"", "3"] {
        let server = Server::start(move |r| match r.body.starts_with("queries=") {
            true => json(fixture("wikidata-agent-queries.json")),
            false => json(format!("{{\"rows\": {rows}}}")),
        });
        let found = ask(&bench, &server.url("/"), &topic, Authority::Wikidata);
        assert_eq!(found.unwrap_err().code, Code::NotUnderstood, "{rows}");
    }
}

#[test]
fn a_birth_before_our_era_is_read() {
    let server = Server::start(|r| {
        let form = r.body.starts_with("queries=");
        let step = if form { "queries" } else { "extend" };
        let recorded = fixture(&format!("wikidata-agent-{step}.json"));
        json(
            recorded
                .replace("\"1774-", "\"-0063-")
                .replace("\"1840-", "\"-0014-"),
        )
    });
    let bench = empty();
    let mut record = work("1", person("Caspar David Friedrich", None, None));
    record["events"][0].as_object_mut().unwrap().remove("date");
    fill(&bench, &[record]);
    let topic = first(&bench, Slot::Agent, Authority::Gnd);
    let found = ask(&bench, &server.url("/"), &topic, Authority::Wikidata).unwrap();
    let entry = &found.candidates[0].entry;
    assert_eq!(entry.born.map(|y| y.from), Some(-63), "{entry:?}");
    assert_eq!(entry.died.map(|y| y.from), Some(-14), "{entry:?}");
}

#[test]
fn geonames_answers_are_read() {
    // Constructed after the documentation of the service.
    let server = Server::start(|r| {
        assert_eq!(r.param("username").as_deref(), Some("somebody"));
        assert_eq!(r.param("q").as_deref(), Some("Lyon"));
        json(
            "{\"totalResultsCount\":2,\"geonames\":[
            {\"geonameId\":2996944,\"name\":\"Lyon\",\"toponymName\":\"Lyon\",\"countryName\":\"France\",\"adminName1\":\"Auvergne-Rhône-Alpes\",\"lat\":\"45.74846\",\"lng\":\"4.84671\",\"fcodeName\":\"seat of a first-order administrative division\"},
            {\"geonameId\":4435652,\"name\":\"Lyon\",\"countryName\":\"États-Unis\",\"adminName1\":\"Mississippi\",\"lat\":\"34.21761\",\"lng\":\"-90.54205\"}]}",
        )
    });
    let bench = empty();
    let mut record = work("1", person("X", None, None));
    record["events"][0]["places"] = serde_json::json!([{"names": [{"value": "Lyon, France"}]}]);
    let mut there = work("2", person("X", None, None));
    there["events"][0]["places"] =
        serde_json::json!([{"names": [{"value": "Lyon"}], "coordinates": [34.2, -90.5]}]);
    fill(&bench, &[record, there]);
    let list = bench
        .links
        .list(Slot::Place, Authority::Geonames, Show::Undecided, 0, 9);
    for item in list.unwrap().items {
        let found = ask(&bench, &server.url("/"), &item.topic, Authority::Geonames).unwrap();
        assert_eq!(found.standing, Standing::Strong, "{found:?}");
        let (want, others) = match item.label.as_str() {
            "Lyon, France" => ("2996944", 0),
            _ => ("4435652", 1),
        };
        assert_eq!(
            found.candidates[0].entry.iri,
            format!("https://sws.geonames.org/{want}/")
        );
        assert_eq!(found.excluded.len(), others);
    }
}
