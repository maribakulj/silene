//! Every form a record is given in, and the whole catalogue in one file.

use super::*;
use serde_json::Value;
use silene_formats::{lido, linked_art::MEDIA_TYPE};
use silene_model::{
    Agent, Archival, Attribution, EventKind, Kind, Link, Participation, Relation, Role, Subject,
    SubjectKind, Text,
};
use silene_store::{Among, Change};
use std::collections::{BTreeMap, BTreeSet};

fn all(app: &App) -> Vec<String> {
    let page = app.store.changes(None, None, &Among::default(), None, 500);
    let changes = page.unwrap().changes.into_iter();
    let ids = changes.map(|c| match c {
        Change::Present(item) => item.id,
        Change::Deleted { id, .. } => panic!("{id}"),
    });
    ids.collect()
}

/// Every "id" of a document that is an address of ours.
fn named(value: &Value, out: &mut BTreeSet<String>) {
    match value {
        Value::Object(fields) => {
            for (name, value) in fields {
                match value.as_str().and_then(|v| v.strip_prefix(BASE)) {
                    Some(path) if matches!(name.as_str(), "id" | "href") => {
                        out.insert(path.to_owned());
                    }
                    _ => named(value, out),
                }
            }
        }
        Value::Array(many) => many.iter().for_each(|v| named(v, out)),
        _ => {}
    }
}

#[tokio::test]
async fn linked_art_documents_lead_to_each_other() {
    let app = App::full();
    app.set(|s| s.open_to_sites = true);
    let mut waiting: BTreeSet<String> = all(&app)
        .iter()
        .map(|id| format!("/records/{id}"))
        .collect();
    let (mut seen, mut kinds) = (BTreeSet::new(), BTreeSet::new());
    while let Some(path) = waiting.pop_first() {
        if !seen.insert(path.clone()) {
            continue;
        }
        let reply = app.with(&path, &[("accept", MEDIA_TYPE)]).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}");
        assert_eq!(reply.header("content-type"), MEDIA_TYPE);
        assert_eq!(reply.header("access-control-allow-origin"), "*");
        assert!(reply.header("vary").contains("accept"));
        let document = reply.json();
        assert_eq!(document["id"], format!("{BASE}{path}"));
        assert_eq!(document["_links"]["self"]["href"], document["id"]);
        named(&document, &mut waiting);
        // The same under its type, and a page for people.
        let id = path.rsplit('/').next().unwrap();
        let mut found = Vec::new();
        for kind in [
            "object", "text", "visual", "digital", "set", "person", "group", "place", "event",
            "concept",
        ] {
            let typed = app.get(&format!("/la/{kind}/{id}")).await;
            if typed.status == StatusCode::OK {
                assert_eq!(typed.body, reply.body);
                found.push(kind);
            }
        }
        assert_eq!(found.len(), 1, "{path}");
        kinds.extend(found);
        let page = app.with(&path, &[("accept", "text/html")]).await;
        let own = path.contains("/visual-") || path.contains("/digital-");
        let expected = if own {
            StatusCode::SEE_OTHER
        } else {
            StatusCode::OK
        };
        assert_eq!(page.status, expected, "{path}");
        if own {
            assert_eq!(
                app.get(page.header("location")).await.status,
                StatusCode::OK
            );
        }
    }
    for kind in [
        "object", "text", "digital", "set", "person", "place", "event", "concept",
    ] {
        assert!(kinds.contains(kind), "no {kind} in {kinds:?}");
    }
    assert!(seen.len() > 70, "{}", seen.len());
    for path in [
        "/la/object/none",
        "/la/none/musee_expo-2019",
        "/entities/visual-none",
    ] {
        let reply = app.with(path, &[("accept", MEDIA_TYPE)]).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{path}");
    }
}

#[tokio::test]
async fn every_address_of_ours_in_turtle_opens() {
    let app = App::full();
    let mut found = BTreeSet::new();
    for id in all(&app) {
        let path = format!("/records/{id}");
        let reply = app.with(&path, &[("accept", "text/turtle")]).await;
        assert_eq!(reply.header("content-type"), "text/turtle; charset=utf-8");
        assert_eq!(
            reply.body,
            app.get(&format!("/v1/records/{id}.ttl")).await.body
        );
        let triples = app.get(&format!("/v1/records/{id}.nt")).await;
        for part in triples.text().split(&format!("<{BASE}")).skip(1) {
            let address = part.split('>').next().unwrap();
            found.insert(address.split('#').next().unwrap().to_owned());
        }
    }
    assert!(found.len() > 50, "{}", found.len());
    for path in found {
        let status = app.get(&path).await.status;
        assert!(
            status == StatusCode::OK || status == StatusCode::SEE_OTHER,
            "{path}: {status}"
        );
    }
}

#[tokio::test]
async fn no_form_names_a_record_that_is_not_published() {
    let app = App::empty();
    let link = |id: &str, label: Option<&str>| Link {
        record_id: Some(id.to_owned()),
        label: label.map(Text::new),
        uri: None,
    };
    let mut one = catalogue::painting();
    one.relations = vec![
        Relation::PartOf {
            link: link("hidden-1", None),
        },
        Relation::Reproduces {
            link: link("hidden-2", Some("Une gravure")),
        },
        Relation::Related {
            link: link("shown", None),
            label: None,
        },
    ];
    one.subjects.push(Subject {
        kind: SubjectKind::Work {
            link: link("hidden-3", None),
        },
        depicted: false,
    });
    let mut file = catalogue::simple("file", "Un dossier");
    file.kind = Kind::ArchivalUnit;
    file.archival = Some(Archival {
        ancestors: vec![link("hidden-4", None)],
        ..Archival::default()
    });
    catalogue::full(
        &app.store,
        "a",
        [one, catalogue::simple("shown", "Une autre"), file],
    );
    app.wait(5);
    let mut paths = vec![
        "/v1/search?include=record".to_owned(),
        "/v1/export/jsonl".to_owned(),
        "/v1/export/csv".to_owned(),
        "/v1/export/nt".to_owned(),
        "/v1/export/lido.xml".to_owned(),
        "/oai?verb=ListRecords&metadataPrefix=oai_dc".to_owned(),
        "/oai?verb=ListRecords&metadataPrefix=lido".to_owned(),
        "/oai?verb=ListRecords&metadataPrefix=ead".to_owned(),
    ];
    let ids = all(&app);
    assert_eq!(ids.len(), 3);
    for id in ids {
        paths.push(format!("/records/{id}"));
        let body = app.get(&format!("/v1/records/{id}")).await.json();
        let formats = body["links"]["formats"].as_object().unwrap();
        // Under nothing that is published, a file is the top of its archive.
        assert_eq!(formats.contains_key("ead.xml"), id == "a_file");
        let urls = formats.values().map(|u| u.as_str().unwrap());
        paths.extend(urls.map(|u| u.strip_prefix(BASE).unwrap().to_owned()));
    }
    assert!(paths.len() > 25);
    for path in paths {
        let reply = app.get(&path).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}");
        assert!(!reply.text().contains("hidden"), "{path}: {}", reply.text());
    }
    let linked = app.get("/v1/search?q=kervenec&include=record").await;
    assert!(linked.text().contains("\"record_id\": \"shown\""));
    // Nor by its name, which can be its title.
    assert!(!linked.text().contains("Une gravure"));
}

#[tokio::test]
async fn a_fonds_is_one_finding_aid() {
    let app = App::full();
    let fonds = public_id("archives", "4 S");
    let reply = app.get(&format!("/v1/records/{fonds}.ead.xml")).await;
    assert_eq!(reply.header("content-type"), "application/xml");
    let units = reply.text().matches("<did>").count();
    assert_eq!(units, 28);
    let parts = app.get(&format!("/v1/records/{fonds}/parts")).await.json();
    let part = parts["items"][0]["id"].as_str().unwrap();
    for id in [part, "musee_expo-2019"] {
        let none = app.get(&format!("/v1/records/{id}.ead.xml")).await;
        assert_eq!(none.status, StatusCode::NOT_FOUND);
    }
    let harvested = app.get("/oai?verb=ListRecords&metadataPrefix=ead").await;
    let inside = reply.text().split_once("?>").unwrap().1.trim();
    assert!(harvested.text().contains(inside));
    assert_eq!(harvested.text().matches("<?xml").count(), 1);
}

#[tokio::test]
async fn harvests_one_fonds_at_a_time() {
    let app = App::empty();
    let fonds = |n: usize| {
        let mut r = catalogue::simple(&format!("f{n}"), &format!("Fonds {n}"));
        r.kind = Kind::ArchivalUnit;
        r
    };
    let mut records: Vec<_> = (0..4).map(fonds).collect();
    records.extend((0..250).map(|n| catalogue::simple(&n.to_string(), "Objet")));
    catalogue::full(&app.store, "a", records);
    app.wait(60);
    catalogue::incremental(&app.store, "a", &[], &["f2", "7"], 1);
    app.wait(60);
    let (mut query, mut pages) = ("metadataPrefix=ead".to_owned(), Vec::new());
    loop {
        let reply = app.get(&format!("/oai?verb=ListRecords&{query}")).await;
        let text = reply.text();
        pages.push((
            text.matches("<ead ").count(),
            text.matches("deleted").count(),
        ));
        let token = text.split("<resumptionToken>").nth(1);
        let Some(token) = token.and_then(|t| t.split('<').next()) else {
            break;
        };
        query = format!("resumptionToken={token}");
    }
    assert_eq!(pages, [(1, 0), (1, 0), (1, 2)]);
}

#[tokio::test]
async fn gives_everything_in_one_file() {
    let app = App::full();
    let total = app.get("/v1/search").await.json()["total"]
        .as_u64()
        .unwrap();
    let lines = app.get("/v1/export/jsonl").await;
    assert_eq!(
        lines.header("content-disposition"),
        "attachment; filename=\"records.jsonl\""
    );
    let records: Vec<Value> = lines
        .text()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(records.len() as u64, total);
    let ids: BTreeSet<&str> = records.iter().map(|r| r["id"].as_str().unwrap()).collect();
    assert_eq!(ids.len() as u64, total);
    let triples = app.get("/v1/export/nt").await;
    assert!(
        triples
            .text()
            .lines()
            .all(|l| l.starts_with(['<', '_']) && l.ends_with(" ."))
    );
    let xml = app.get("/v1/export/lido.xml").await;
    assert_eq!(lido::validate(xml.text()), [""; 0]);
    assert!(xml.text().matches("<lido:lido ").count() > 3);
    assert_eq!(
        app.get("/v1/export/xlsx").await.status,
        StatusCode::NOT_FOUND
    );
}

/// The rows of a CSV file, by column.
fn table(text: &str, separator: char) -> Vec<BTreeMap<String, String>> {
    let mut read = csv::ReaderBuilder::new()
        .delimiter(separator as u8)
        .from_reader(text.as_bytes());
    read.deserialize().map(|row| row.unwrap()).collect()
}

#[tokio::test]
async fn gives_a_table_for_a_spreadsheet() {
    let app = App::full();
    let rows = async |address: &str, separator: char| {
        let reply = app.get(address).await;
        assert_eq!(reply.status, StatusCode::OK, "{address}");
        assert_eq!(reply.header("content-type"), "text/csv; charset=utf-8");
        let text = reply.text().strip_prefix('\u{FEFF}').unwrap().to_owned();
        let read = table(&text, separator);
        assert!(!read.is_empty(), "{address}");
        read
    };
    let total = |v: Value| v["total"].as_u64().unwrap() as usize;
    let whole = rows("/v1/export/csv", ',').await;
    assert_eq!(whole.len(), total(app.get("/v1/search").await.json()));

    // Those a search finds, in its order.
    let found = app
        .get("/v1/search?q=kervenec&sort=title&page_size=100")
        .await;
    let found = found.json();
    let given = rows(
        "/v1/export/csv?q=kervenec&sort=title&separator=semicolon",
        ';',
    )
    .await;
    let port = given
        .iter()
        .find(|r| r["title"] == "Le Port de Kervenec au matin");
    assert!(port.unwrap()["dimensions"].contains(" cm"), "{port:?}");
    let ids: Vec<&str> = given.iter().map(|r| r["id"].as_str()).collect();
    let wanted = found["items"].as_array().unwrap().iter();
    let wanted: Vec<&str> = wanted.map(|i| i["id"].as_str().unwrap()).collect();
    assert_eq!(ids, wanted);
    let lines = app.get("/v1/export/jsonl?q=kervenec").await;
    assert_eq!(lines.text().lines().count(), wanted.len());

    for wrong in ["?page=2", "?separator=tab", "?qq=x"] {
        let refused = app.get(&format!("/v1/export/csv{wrong}")).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{wrong}");
    }

    // The page of results leads to it.
    let page = app.get("/?q=kervenec&lang=fr").await;
    let link = "/v1/export/csv?q=kervenec&separator=semicolon";
    let shown = page.text().replace("&amp;", "&").replace("&#x2f;", "/");
    assert!(shown.contains(link), "{shown}");
    let none = app.get("/?q=nothingatall").await;
    assert!(!none.text().contains("export/csv"));
}

#[tokio::test]
async fn a_table_runs_no_formula_and_says_what_is_a_guess() {
    let app = App::empty();
    let mut one = catalogue::simple("1", "=HYPERLINK(\"https://example.org\")");
    one.event_mut(EventKind::Production).participations = vec![
        Participation {
            agent: Agent::named("Anne; Martin"),
            role: Role::Creator,
            ..Participation::default()
        },
        Participation {
            agent: Agent::named("Rembrandt"),
            role: Role::Creator,
            attribution: Attribution::WorkshopOf,
            ..Participation::default()
        },
    ];
    let many = (2..=250).map(|n| catalogue::simple(&n.to_string(), "Une gravure"));
    catalogue::full(&app.store, "a", std::iter::once(one).chain(many));
    app.wait(5);
    let reply = app.get("/v1/export/csv").await;
    let text = reply.text().strip_prefix('\u{FEFF}').unwrap();
    let all = table(text, ',');
    let one = all.iter().find(|r| r["id"] == "a_1").unwrap();
    assert!(one["title"].starts_with("'=HYPERLINK"));
    assert_eq!(one["makers"], "Anne; Martin");
    assert_eq!(one["attributed"], "Workshop of: Rembrandt");
    // More than the store gives at once.
    let found = app.get("/v1/export/csv?q=gravure").await;
    assert_eq!(found.text().lines().count(), 250);
}

#[tokio::test(flavor = "multi_thread")]
async fn downloads_are_bounded_and_cut_when_the_catalogue_closes() {
    let app = App::empty();
    let many = (0..4_000).map(|n| catalogue::simple(&n.to_string(), "Une notice parmi d’autres"));
    catalogue::full(&app.store, "a", many);
    let start = || async {
        let request = Request::get("/v1/export/jsonl")
            .body(Body::empty())
            .unwrap();
        app.ask(request).await
    };
    let read =
        |answer: axum::response::Response| axum::body::to_bytes(answer.into_body(), usize::MAX);
    let (first, second) = (start().await, start().await);
    let third = start().await;
    assert_eq!(third.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(third.headers().contains_key("retry-after"));
    let whole = read(first).await.unwrap();
    assert_eq!(whole.iter().filter(|b| **b == b'\n').count(), 4_000);
    // The place is free again as soon as the writer is done.
    let mut fourth = start().await;
    for _ in 0..100 {
        if fourth.status() == StatusCode::OK {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        fourth = start().await;
    }
    assert_eq!(fourth.status(), StatusCode::OK);
    // A client that leaves frees its place too.
    drop(fourth);
    app.state.set_published(false).unwrap();
    assert!(
        read(second).await.is_err(),
        "a cut file must not look whole"
    );
}

/// Two hundred addresses of one hand, which start and do not read.
#[tokio::test]
async fn one_network_does_not_take_every_download() {
    let app = App::empty();
    let long = "x".repeat(20_000);
    let many = (0..150).map(|n| catalogue::simple(&n.to_string(), &long));
    catalogue::full(&app.store, "a", many);
    let start = |peer: String| {
        let peer: std::net::SocketAddr = format!("{peer}:4000").parse().unwrap();
        let request = Request::get("/v1/export/jsonl").extension(axum::extract::ConnectInfo(peer));
        app.ask(request.body(Body::empty()).unwrap())
    };
    let mut held = Vec::new();
    for n in 1..=200 {
        let answer = start(format!("203.0.113.{n}")).await;
        if answer.status() == StatusCode::OK {
            held.push(answer.into_body());
        } else {
            assert_eq!(answer.status(), StatusCode::SERVICE_UNAVAILABLE);
        }
    }
    assert_eq!(held.len(), 4);
    let other = start("198.51.100.7".to_owned()).await;
    assert_eq!(other.status(), StatusCode::OK, "there is room for others");
    let whole = axum::body::to_bytes(other.into_body(), usize::MAX);
    assert_eq!(
        whole.await.unwrap().iter().filter(|b| **b == b'\n').count(),
        150
    );
}
