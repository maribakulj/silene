//! A source asked at each visit. The engine is constructed: it answers what
//! is written here, and keeps what it was asked. Real ones are asked by
//! silene-sources (tests/qualification.rs).

use super::{App, settings};
use axum::http::StatusCode;
use serde_json::{Value, json};
use silene_formats::mapping::{Mapping, Target};
use silene_model::Domain;
use silene_policy::Policy;
use silene_sources::config::{Connection, Kind, NoSecrets, Source};
use silene_sources::direct::Direct;
use silene_sources::http::{Cancel, Network};
use silene_sources::profiles::Access;
use silene_sources::schedule::Schedule;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

const CANARY: &str = "CANARY-DIRECT";
type Asked = Arc<Mutex<Vec<Value>>>;

/// What Elasticsearch would answer.
fn answer(path: &str, body: &Value) -> Value {
    if path.contains("_field_caps") {
        let exact = json!({"keyword": {"searchable": true, "aggregatable": true}});
        let names = ["id", "titre", "auteur", "public", "note"];
        let fields: serde_json::Map<_, _> = names
            .iter()
            .map(|n| ((*n).to_owned(), exact.clone()))
            .collect();
        return json!({ "fields": fields });
    }
    let whole = json!({"hits": {"total": {"value": 0}, "hits": []}, "_shards": {"failed": 0}});
    if body["aggs"].get("v").is_some() {
        let mut out = whole;
        let values = json!([{"key": "non", "doc_count": 1}, {"key": "oui", "doc_count": 1}]);
        out["aggregations"] = json!({"v": {"sum_other_doc_count": 0, "buckets": values}});
        return out;
    }
    if body.to_string().contains("absent") {
        return whole;
    }
    // One too many, as an engine that ignored the rules would give.
    let doc = |id: &str, title: &str, public: &str| {
        json!({"_id": id, "_source": {
            "id": id, "titre": title, "auteur": "Anne Martin", "public": public, "note": CANARY,
        }})
    };
    let hits = [doc("n/1", "Vue du lac", "oui"), doc("2", CANARY, "non")];
    let mut out = json!({
        "hits": {"total": {"value": 1}, "hits": hits},
        "_shards": {"failed": 0},
    });
    if body.get("aggs").is_some() {
        let makers = json!([{"key": "Anne Martin", "doc_count": 1}]);
        out["aggregations"] = json!({"maker": {"v": {"buckets": makers}}});
    }
    out
}

fn engine() -> (String, Asked) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let asked = Asked::default();
    let log = asked.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut head, mut line) = (String::new(), String::new());
            while reader.read_line(&mut line).unwrap_or(0) > 2 {
                head.push_str(&line.to_lowercase());
                line.clear();
            }
            let length = head.split("content-length: ").nth(1);
            let length = length.and_then(|l| l.lines().next()?.parse().ok());
            let mut body = vec![0; length.unwrap_or(0)];
            reader.read_exact(&mut body).unwrap();
            let body: Value = serde_json::from_slice(&body).unwrap_or_default();
            let text = answer(head.lines().next().unwrap_or_default(), &body).to_string();
            log.lock().unwrap().push(body);
            let head = "HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-type: application/json";
            let _ = write!(
                stream,
                "{head}\r\ncontent-length: {}\r\n\r\n{text}",
                text.len()
            );
        }
    });
    (address, asked)
}

fn direct(address: &str) -> Direct {
    let columns = [
        ("id", Target::Id),
        ("titre", Target::Title),
        ("auteur", Target::Creator),
        ("public", Target::Visibility),
        ("note", Target::InternalNote),
    ];
    let mut connection = Connection::new(Kind::Elasticsearch, address);
    connection.options.direct = true;
    connection.options.sets = vec!["fonds".to_owned()];
    let source = Source {
        key: "fonds".to_owned(),
        name: "Fonds".to_owned(),
        domain: Domain::Museum,
        connection,
        mapping: Some(Mapping {
            domain: Domain::Museum,
            public_values: vec!["oui".to_owned()],
            columns: columns.map(|(n, t)| (n.to_owned(), t.into())).into(),
        }),
        policy: Policy::proposed(Domain::Museum),
        schedule: Schedule::default(),
    };
    let access = Access {
        network: &Network::default(),
        secrets: &NoSecrets,
        cancel: &Cancel::default(),
        today: None,
        folders: None,
        own: None,
    };
    Direct::open(&source, &access).unwrap()
}

#[tokio::test]
async fn a_source_asked_directly() {
    let (address, asked) = engine();
    let source = tokio::task::spawn_blocking(move || direct(&address));
    let app = App::full();
    let mut settings = settings();
    settings
        .sources
        .insert("fonds".into(), "Fonds du lac".into());
    settings.direct = vec![Arc::new(source.await.unwrap())];
    app.state.set_settings(settings);

    // It is told of, and never mixed with the rest.
    let home = app.get("/").await;
    assert!(home.text().contains("Fonds du lac"));
    let sources = app.get("/v1/collections").await.json();
    assert_eq!(sources["direct"][0]["id"], "fonds");
    asked.lock().unwrap().clear();
    app.get("/v1/search?q=lac").await;
    // Nor promised to those who take everything.
    for path in [
        "/oai?verb=ListRecords&metadataPrefix=oai_dc",
        "/oai?verb=ListSets",
        "/v1/export/jsonl",
        "/v1/export/csv",
    ] {
        let whole = app.get(path).await;
        let whole = whole.text();
        assert!(
            !whole.contains("Vue du lac") && !whole.contains("fonds_"),
            "{path}"
        );
    }
    assert!(asked.lock().unwrap().is_empty());
    let both = app.get("/v1/search?source=fonds&source=musee").await;
    assert_eq!(both.status, StatusCode::BAD_REQUEST);

    let found = app.get("/v1/search?source=fonds&q=lac&facets=maker").await;
    assert!(!found.text().contains(CANARY));
    let found = found.json();
    let items = found["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["title"], "Vue du lac");
    assert_eq!(found["facets"]["maker"][0]["value"], "Anne Martin");
    let question = asked.lock().unwrap().last().unwrap().clone();
    let rules = question["query"]["bool"]["filter"].to_string();
    assert!(rules.contains(r#"{"terms":{"public":["oui"]}}"#), "{rules}");
    // What is withheld is not searched.
    let words = question["query"]["bool"]["must"].to_string();
    assert!(
        words.contains("titre") && !words.contains("note"),
        "{words}"
    );

    let page = app.get("/?source=fonds&q=lac").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.text().contains("Vue du lac") && !page.text().contains(CANARY));
    // No years in this index: they are not proposed, and refused if asked.
    assert!(!page.text().contains("name=\"from\""));
    let years = app.get("/v1/search?source=fonds&from=1900").await;
    assert_eq!(years.status, StatusCode::BAD_REQUEST);

    let id = items[0]["id"].as_str().unwrap();
    assert_eq!(id, "fonds_~6e2f31");
    let record = app.get(&format!("/v1/records/{id}")).await;
    assert!(!record.text().contains(CANARY));
    let record = record.json();
    assert_eq!(record["entities"], json!([]));
    for (name, path) in record["links"]["formats"].as_object().unwrap() {
        let path = path.as_str().unwrap().strip_prefix(super::BASE).unwrap();
        let form = app.get(path).await;
        assert_eq!(form.status, StatusCode::OK, "{name}");
        assert!(!form.text().contains(CANARY) && !form.text().contains("/entities/"));
    }
    let page = app.get(&format!("/records/{id}")).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.text().contains("Vue du lac") && !page.text().contains("/entities/"));
    let turtle = app.get(&format!("/v1/records/{id}.ttl")).await;
    assert_eq!(turtle.status, StatusCode::NOT_FOUND);
    // Hidden, then unknown: the same answer.
    for id in ["fonds_2", "fonds_absent"] {
        let none = app.get(&format!("/v1/records/{id}")).await;
        assert_eq!(none.status, StatusCode::NOT_FOUND, "{id}");
        assert!(!none.text().contains(CANARY));
    }
}
