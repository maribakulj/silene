//! What the policy withholds is nowhere: not in an answer, not in a word that
//! can be searched, not in the bytes of the file.

use super::*;
use silene_model::{
    Archival, Domain, Link, Point, Record, Relation, SourceRecord, Subject, SubjectKind, Text,
};
use silene_policy::{Context, Field, Policy};
use silene_store::{Mode, rfc3339};
use std::collections::BTreeSet;

/// Turns each `CANARY-some-name` into one word found nowhere else.
fn with_words(text: &str) -> (String, BTreeSet<String>) {
    let (mut out, mut words) = (String::new(), BTreeSet::new());
    let mut rest = text;
    while let Some(at) = rest.find("CANARY-") {
        out.push_str(&rest[..at]);
        let tail = &rest[at + 7..];
        let end = tail
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '-')
            .unwrap_or(tail.len());
        let word = format!("zq{}qz", tail[..end].replace('-', "").to_lowercase());
        out.push_str(&word);
        words.insert(word);
        rest = &tail[end..];
    }
    out.push_str(rest);
    (out, words)
}

fn holds(bytes: &[u8], word: &str) -> bool {
    let word = word.as_bytes();
    bytes
        .windows(word.len())
        .any(|w| w.eq_ignore_ascii_case(word))
}

fn folded(bytes: &[u8]) -> String {
    String::from_utf8_lossy(&bytes.to_ascii_lowercase()).into_owned()
}

/// The words of ours in there, whichever they are: far quicker than looking
/// for each.
fn told(text: &str) -> BTreeSet<String> {
    let starts = text.match_indices("zq").map(|(at, _)| &text[at..]);
    let words = starts.filter_map(|t| t.find("qz").map(|end| t[..end + 2].to_owned()));
    words.collect()
}

/// Our own addresses in JSON.
fn own(text: &str) -> Vec<String> {
    let quoted = format!("\"{BASE}");
    let own = text.split(&quoted).skip(1);
    let own = own.filter_map(|l| l.split('"').next());
    own.filter(|l| l.starts_with('/'))
        .map(str::to_owned)
        .collect()
}

/// Follows every address from every list, in every form.
async fn unseen(app: &App, withheld: &BTreeSet<String>) {
    let mut waiting: Vec<String> = [
        "/",
        "/v1/search?include=record",
        "/v1/facets",
        "/v1/collections",
        "/v1/suggest?q=zq&limit=50",
        "/v1/openapi.json",
        "/oai?verb=ListRecords&metadataPrefix=oai_dc",
        "/oai?verb=ListRecords&metadataPrefix=lido",
        "/oai?verb=ListRecords&metadataPrefix=ead",
        "/oai?verb=ListIdentifiers&metadataPrefix=oai_dc",
        "/v1/export/jsonl",
        "/v1/export/csv",
        "/v1/export/nt",
        "/v1/export/lido.xml",
        "/oai?verb=ListSets",
    ]
    .map(str::to_owned)
    .into();
    let (mut seen, mut shown) = (BTreeSet::new(), 0);
    while let Some(path) = waiting.pop() {
        // A canvas has an address, and no document of its own.
        let part = path.contains("/manifest/");
        if seen.len() >= 600 || part || !seen.insert(path.clone()) {
            continue;
        }
        let mut reply = app.get(&path).await;
        // What has no page has a document, or sends to its record.
        if path.starts_with("/records/") || path.starts_with("/entities/") {
            let accept = [("accept", silene_formats::linked_art::MEDIA_TYPE)];
            let document = app.with(&path, &accept).await;
            assert_eq!(document.status, StatusCode::OK, "{path} in Linked Art");
            waiting.extend(own(document.text()));
            reply.body.extend(document.body);
        }
        let known = reply.status.is_success() || reply.status == StatusCode::SEE_OTHER;
        // OAI-PMH says so when no record has a form.
        assert!(known, "{path}: {}", reply.status);
        let body = folded(&reply.body);
        let mut told = told(&body);
        told.retain(|w| withheld.contains(w));
        assert!(told.is_empty(), "{told:?} in {path}");
        assert!(!body.contains("48.123"), "coordinates in {path}");
        waiting.extend(links(reply.text()));
        waiting.extend(own(reply.text()));
        shown += usize::from(body.contains("zqtitleqz"));
    }
    assert!(seen.len() > 20, "{seen:?}");
    assert!(shown > 10, "what is published is found the same way");
    for word in withheld {
        let found = app.get(&format!("/v1/search?q={word}")).await.json();
        assert_eq!(found["total"], 0, "{word}");
        let found = app.get(&format!("/v1/suggest?q={word}")).await.json();
        assert_eq!(found["suggestions"].as_array().unwrap().len(), 0, "{word}");
    }
}

/// Not in an answer, a search or a file.
async fn nowhere(app: &App, withheld: &BTreeSet<String>) {
    unseen(app, withheld).await;
    in_no_file(app, withheld);
}

/// Those of the store, and a backup made now.
fn in_no_file(app: &App, withheld: &BTreeSet<String>) {
    app.store
        .backup_to(app.folder.path().join("copy.db"))
        .unwrap();
    for file in std::fs::read_dir(app.folder.path()).unwrap() {
        let file = file.unwrap();
        let name = file.file_name().to_string_lossy().into_owned();
        // Windows lets nobody read what is locked: the lock file, which is
        // empty, and SQLite's "-shm", which holds page numbers and no text.
        if name.ends_with(".lock") {
            assert_eq!(file.metadata().unwrap().len(), 0);
            continue;
        }
        if name.ends_with("-shm") {
            continue;
        }
        let bytes = folded(&std::fs::read(file.path()).unwrap());
        let mut told = told(&bytes);
        told.retain(|w| withheld.contains(w));
        assert!(told.is_empty(), "{told:?} in {name}");
    }
}

#[tokio::test]
async fn what_is_withheld_is_nowhere() {
    let text = serde_json::to_string(&canary::canary()).unwrap();
    let (text, words) = with_words(&text);
    let source: SourceRecord = serde_json::from_str(&text).unwrap();
    let context = Context {
        today: Point::year(2026),
    };
    let app = App::empty();
    // Publishes, and gives the words the policy withheld.
    let publish = |policy: &Policy| -> BTreeSet<String> {
        let record = policy.apply(source.clone(), &context).published().unwrap();
        let json = serde_json::to_vec(&record).unwrap();
        let mut reading = app
            .store
            .begin("musee", Mode::Full, policy.revision)
            .unwrap();
        reading.put(&record).unwrap();
        reading.commit(None, true).unwrap();
        app.wait(60);
        words.iter().filter(|w| !holds(&json, w)).cloned().collect()
    };
    let proposed = |revision, domain| Policy {
        revision,
        ..Policy::proposed(domain)
    };
    for (revision, domain) in (2..).zip([Domain::Museum, Domain::Archive, Domain::Photo]) {
        let withheld = publish(&proposed(revision, domain));
        assert!(withheld.len() > 5 && withheld.len() < words.len());
        nowhere(&app, &withheld).await;
    }
    // Approved, then taken back: a full reading erases it, file included.
    let few = publish(&Policy {
        revision: 8,
        fields: Field::all()
            .into_iter()
            .chain([Field::Extra("Remarks".into())])
            .collect(),
        ..Policy::default()
    });
    assert!(few.contains("zqnoteinternalqz"));
    let withheld = publish(&proposed(9, Domain::Museum));
    assert!(withheld.len() > few.len());
    nowhere(&app, &withheld).await;
}

/// The name of a link is often the title of what it leads to.
#[tokio::test]
async fn a_link_shows_and_hides_with_what_it_names() {
    let app = App::empty();
    let link = |id: &str, word: &str| Link {
        record_id: Some(id.to_owned()),
        label: Some(Text::new(format!("Dossier {word}"))),
        uri: Some(format!("https://old.example.org/{word}")),
    };
    let work = |id: &str, word: &str| SubjectKind::Work {
        link: link(id, word),
    };
    let mut one = catalogue::painting();
    one.id = "one".to_owned();
    one.titles[0].text.value = "zqtitleqz".to_owned();
    one.archival = Some(Archival {
        ancestors: vec![link("fonds", "zqaboveqz"), link("series", "zqlevelqz")],
        ..Archival::default()
    });
    one.relations = vec![
        Relation::PartOf {
            link: link("series", "zqpartqz"),
        },
        Relation::HasPart {
            link: link("other", "zqholdsqz"),
        },
        Relation::Reproduces {
            link: link("other", "zqcopyqz"),
        },
        Relation::ShownIn {
            link: link("other", "zqshowqz"),
        },
        Relation::Shows {
            link: link("other", "zqworkqz"),
        },
        Relation::Related {
            link: link("other", "zqnearqz"),
            label: Some(Text::new("zqsideqz")),
        },
    ];
    one.subjects = vec![Subject {
        kind: work("other", "zqsubjectqz"),
        depicted: true,
    }];
    let words = [
        "above", "level", "part", "holds", "copy", "show", "work", "near", "side", "subject",
        "fonds", "series", "other",
    ];
    let words: BTreeSet<String> = words.iter().map(|w| format!("zq{w}qz")).collect();
    // The store keeps what the links are, never what the source calls the
    // others, nor their own titles once they are hidden.
    let mut unkept = words.clone();
    unkept.remove("zqsideqz");
    let mut names = unkept.clone();
    names.retain(|w| !hidden_title(w));
    let hidden = [
        ("fonds", "zqfondsqz"),
        ("series", "zqseriesqz"),
        ("other", "zqotherqz"),
    ];
    let hidden: Vec<_> = hidden
        .map(|(id, title)| catalogue::simple(id, title))
        .into();
    catalogue::full(&app.store, "musee", [one.clone()]);
    app.wait(60);
    let id = public_id("musee", &one.id);
    unseen(&app, &words).await;
    // Published, withdrawn, published again: the record itself is not read again.
    for round in 0..2 {
        let changed = async || {
            let from = rfc3339(app.time.load(Ordering::SeqCst));
            app.wait(5);
            let path = format!("/oai?verb=ListRecords&metadataPrefix=oai_dc&from={from}");
            app.get(&path).await.text().contains(&id)
        };
        catalogue::incremental(&app.store, "musee", &hidden, &[], 1);
        assert!(changed().await, "round {round}");
        let told = app.get(&format!("/v1/records/{id}")).await;
        for word in &words {
            assert_ne!(names.contains(word), told.text().contains(word), "{word}");
        }
        in_no_file(&app, &names);
        let found = app.get("/v1/search?q=zqotherqz").await.json();
        assert_eq!(found["total"], 2);
        let page = app.get(&format!("/records/{id}")).await;
        assert!(page.text().contains("zqfondsqz") && page.text().contains("zqseriesqz"));
        app.wait(60);
        catalogue::incremental(&app.store, "musee", &[], &["fonds", "series", "other"], 1);
        assert!(changed().await, "round {round}");
        app.wait(60);
        unseen(&app, &words).await;
        in_no_file(&app, &unkept);
    }
    // A name the source gives without saying whose stays.
    one.relations = vec![Relation::Related {
        link: Link {
            label: Some(Text::new("zqfreeqz")),
            ..Link::default()
        },
        label: None,
    }];
    catalogue::incremental(&app.store, "musee", &[one], &[], 1);
    let page = app.get(&format!("/records/{id}")).await;
    assert!(page.text().contains("zqfreeqz"));
}

fn hidden_title(word: &str) -> bool {
    ["zqfondsqz", "zqseriesqz", "zqotherqz"].contains(&word)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_download_under_way_ends_when_something_is_withdrawn() {
    // A rule changes: the publication closes, what is stored is filtered, and
    // it opens again.
    cut_by(|app, records| {
        app.state.set_published(false).unwrap();
        catalogue::full(&app.store, "musee", records("zqnewqz"));
        app.state.set_published(true).unwrap();
    })
    .await;
    // The source itself hides one, or no longer gives it.
    cut_by(|app, _| catalogue::incremental(&app.store, "musee", &[], &["7"], 1)).await;
    cut_by(|app, records| {
        let mut fewer = records("zqoldqz");
        fewer.pop();
        catalogue::full(&app.store, "musee", fewer);
    })
    .await;
    cut_by(|app, _| app.store.forget_source("musee").unwrap()).await;
}

async fn cut_by(change: impl Fn(&App, &dyn Fn(&str) -> Vec<Record>)) {
    let app = App::empty();
    let long = "x".repeat(20_000);
    let records = |word: &str| {
        let title = format!("{word} {long}");
        (0..150)
            .map(|n| catalogue::simple(&n.to_string(), &title))
            .collect::<Vec<_>>()
    };
    catalogue::full(&app.store, "musee", records("zqoldqz"));
    let request = Request::get("/v1/export/jsonl")
        .body(Body::empty())
        .unwrap();
    let mut body = app.ask(request).await.into_body();
    let first = next(&mut body).await.unwrap().unwrap();
    assert!(holds(&first, "zqoldqz"));
    // The reader is slow, and all that may wait for it is made.
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    change(&app, &records);
    let mut whole = true;
    while let Some(piece) = next(&mut body).await {
        match piece {
            Ok(piece) => assert!(!holds(&piece, "zqoldqz")),
            Err(_) => whole = false,
        }
    }
    assert!(!whole, "the client knows it does not have everything");
}

/// A family asks: everything of the record goes, also from those that cite it.
#[tokio::test]
async fn a_record_hidden_by_a_person_is_nowhere() {
    let app = App::empty();
    let text = serde_json::to_string(&canary::canary()).unwrap();
    let (theirs, mut words) = with_words(&text.replace("CANARY-", "CANARY-hid"));
    // Whoever harvests a collection has to learn what left it.
    assert!(words.remove("zqhidcollectionqz"));
    let mut theirs: SourceRecord = serde_json::from_str(&theirs).unwrap();
    theirs.record.id = "theirs".to_owned();
    let (ours, _) = with_words(&text);
    let mut ours: SourceRecord = serde_json::from_str(&ours).unwrap();
    ours.record.id = "ours".to_owned();
    ours.record.relations = vec![Relation::Related {
        link: Link {
            record_id: Some("theirs".to_owned()),
            ..Link::default()
        },
        label: None,
    }];
    let context = Context {
        today: Point::year(2026),
    };
    let every = Policy {
        fields: Field::all().into_iter().collect(),
        ..Policy::default()
    };
    let mut some = Policy::proposed(Domain::Museum);
    some.fields.insert(Field::Relations);
    let publish = || {
        let mut reading = app.store.begin("musee", Mode::Full, 1).unwrap();
        for (policy, record) in [(&some, &ours), (&every, &theirs)] {
            let record = policy.apply(record.clone(), &context).published();
            reading.put(&record.unwrap()).unwrap();
        }
        reading
    };
    publish().commit(None, true).unwrap();
    app.wait(60);
    let address = "/v1/records/musee_theirs";
    assert!(told(&folded(&app.get(address).await.body)).len() > 10);
    let cited = app.get("/records/musee_ours").await;
    assert!(cited.text().contains("zqhidtitleqz"));

    // One is under way, and has it.
    let mut under_way = publish();
    app.store
        .hide("musee", "theirs", Some("zqhidreasonqz"))
        .unwrap();
    unseen(&app, &words).await;
    under_way.commit(None, false).unwrap();
    drop(under_way);
    app.wait(60);
    nowhere(&app, &words).await;
    assert_eq!(app.get(address).await.status, StatusCode::GONE);
    let named = "oai:catalogue.example.org:musee_theirs";
    let path = format!("/oai?verb=GetRecord&metadataPrefix=oai_dc&identifier={named}");
    assert!(app.get(&path).await.text().contains("status=\"deleted\""));
    // The reason is for the person alone.
    let reason = BTreeSet::from(["zqhidreasonqz".to_owned()]);
    unseen(&app, &reason).await;
}

/// Nobody could read the source for too long: nothing says what it hides now.
#[tokio::test]
async fn a_closed_source_is_nowhere_and_says_so() {
    let app = App::full();
    let search = "/v1/search?source=musee&page_size=100";
    let items = app.get(search).await.json()["items"].clone();
    let ids: Vec<String> = items
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_owned())
        .collect();
    let title = items[0]["title"].as_str().unwrap().to_owned();
    assert!(app.get("/v1/export/jsonl").await.text().contains(&title));
    app.store.close_source("musee").unwrap();
    assert_eq!(app.get(search).await.json()["total"], 0);
    let named = format!("oai:catalogue.example.org:{}", ids[0]);
    for path in [
        "/",
        "/v1/search",
        "/v1/facets",
        "/v1/collections",
        "/v1/export/jsonl",
        "/v1/export/csv",
        "/oai?verb=ListRecords&metadataPrefix=oai_dc",
        "/oai?verb=ListSets",
    ] {
        let reply = app.get(path).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}");
        let text = reply.text();
        assert!(!ids.iter().any(|id| text.contains(id)), "{path}");
        assert!(
            !text.contains(&title) && !text.contains("deleted"),
            "{path}"
        );
    }
    for path in [
        format!("/records/{}", ids[0]),
        format!("/v1/records/{}", ids[0]),
        format!("/v1/records/{}.jsonld", ids[0]),
        format!("/v1/records/{}/parts", ids[0]),
        "/v1/records/musee_never-seen".to_owned(),
        format!("/oai?verb=GetRecord&metadataPrefix=oai_dc&identifier={named}"),
        "/oai?verb=ListRecords&metadataPrefix=oai_dc&set=source.musee".to_owned(),
    ] {
        let reply = app.get(&path).await;
        assert_eq!(reply.status, StatusCode::SERVICE_UNAVAILABLE, "{path}");
        assert_eq!(reply.header("retry-after"), "86400", "{path}");
    }
}
