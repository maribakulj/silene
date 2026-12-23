//! Damaged answers: a server that fails, or means harm, ends a reading, and
//! never the program.
#![allow(clippy::unwrap_used)]

mod common;
#[path = "../../silene-formats/tests/shared/damage.rs"]
mod damage;
use common::{Request, Server, ok, quietly, status};
use damage::mutate;
use silene_sources::config::{Connection, Kind, NoSecrets};
use silene_sources::connector::Start;
use silene_sources::detect::detect;
use silene_sources::profiles::open;
use std::path::Path;
use std::sync::{Arc, Mutex};

fn recorded(name: &str) -> Vec<u8> {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    std::fs::read(here.join("tests/fixtures/recorded").join(name)).unwrap()
}

/// Which of the answers a request gets; nothing is an empty list.
type Pick = fn(&Request) -> Option<usize>;

fn damaged_in_turn(
    kind: Kind,
    path: &'static str,
    empty: &'static str,
    pick: Pick,
    sound: &[Vec<u8>],
) {
    let held = Arc::new(Mutex::new(sound.to_vec()));
    let given = held.clone();
    let server = Server::start(move |r| {
        if !path.is_empty() && r.path() != path {
            return status(404);
        }
        let body = pick(r).map(|n| given.lock().unwrap()[n].clone());
        let body = body.unwrap_or_else(|| empty.into());
        let form = if empty.starts_with('<') {
            "xml"
        } else {
            "json"
        };
        ok(&format!("application/{form}"), body)
    });
    let mut connection = Connection::new(kind, format!("{}{path}", server.address));
    if kind == Kind::Sru {
        connection.options.query = Some("a".to_owned());
    }
    let read = || {
        quietly(&NoSecrets, |access| {
            let mut records = 0;
            let end = open(&connection, None, access).and_then(|source| {
                source.read(&Start::default(), &mut |_| {
                    records += 1;
                    Ok(())
                })
            });
            (records, end.err())
        })
    };
    let (records, failure) = read();
    assert!(records > 1 && failure.is_none(), "{kind:?}: {failure:?}");
    for (n, answer) in sound.iter().enumerate() {
        mutate(answer, 15, |damaged| {
            held.lock().unwrap()[n] = damaged.to_vec();
            read();
            quietly(&NoSecrets, |access| {
                detect(&connection.address, false, access)
            });
        });
        held.lock().unwrap()[n].clone_from(answer);
    }
}

#[test]
fn damaged_lists_of_oai_pmh() {
    let pick: Pick = |r| match r.param("verb").as_deref() {
        Some("Identify") => Some(0),
        Some("ListMetadataFormats") => Some(1),
        Some("ListRecords") if r.param("resumptionToken").is_none() => Some(2),
        _ => None,
    };
    let sound = ["identify", "formats", "marc21"].map(|n| recorded(&format!("dnb-oai-{n}.xml")));
    let empty = "<OAI-PMH><ListRecords/></OAI-PMH>";
    damaged_in_turn(Kind::OaiPmh, "/oai", empty, pick, &sound);
}

#[test]
fn damaged_answers_of_sru() {
    let pick: Pick = |r| match r.param("operation").as_deref() {
        Some("explain") => None,
        _ => Some(0),
    };
    let sound = String::from_utf8(recorded("bnf-sru-unimarc.xml")).unwrap();
    let sound = sound.replace("<srw:numberOfRecords>148<", "<srw:numberOfRecords>2<");
    let explain = "<explainResponse xmlns=\"http://www.loc.gov/zing/srw/\"><version>1.2</version>\
        <record><recordData><explain xmlns=\"http://explain.z3950.org/dtd/2.0/\"><serverInfo/><schemaInfo>\
        <schema name=\"unimarcXchange\" identifier=\"info:lc/xmlns/marcxchange-v2\"/></schemaInfo>\
        </explain></recordData></record></explainResponse>";
    damaged_in_turn(Kind::Sru, "/sru", explain, pick, &[sound.into()]);
}

#[test]
fn damaged_answers_of_omeka_s() {
    let pick: Pick = |r| match (r.path(), r.param("page").as_deref()) {
        ("/api/items", None | Some("1")) => Some(0),
        ("/api/item_sets", None | Some("1")) => Some(1),
        _ => None,
    };
    let sets =
        r#"[{"o:id":8,"o:is_public":true,"dcterms:title":[{"is_public":true,"@value":"A"}]}]"#;
    let sound = [recorded("nubis-omeka-s-items.json"), sets.into()];
    damaged_in_turn(Kind::OmekaS, "", "[]", pick, &sound);
}

#[test]
fn damaged_answers_of_a_search_engine() {
    let pick: Pick = |r| match r.path() {
        "/_cat/indices" => Some(0),
        "/books/_search" => Some(1),
        "/_search/scroll" => Some(2),
        _ => None,
    };
    let page = |hits: &str| {
        format!(
            "{{\"_scroll_id\":\"s\",\"timed_out\":false,\"_shards\":{{\"failed\":0}},\
             \"hits\":{{\"total\":{{\"value\":2,\"relation\":\"eq\"}},\"hits\":[{hits}]}}}}"
        )
    };
    let hits = r#"{"_id":"1","_source":{"title":"A","year":1900,"who":["x",{"y":null}]}},
        {"_id":"2","_source":{"title":"B","year":1901.5}}"#;
    let sound = [
        br#"[{"index":"books","docs.count":"2"}]"#.to_vec(),
        page(hits).into(),
        page("").into(),
    ];
    damaged_in_turn(Kind::Elasticsearch, "", "{}", pick, &sound);
}
