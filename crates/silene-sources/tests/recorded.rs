//! Answers of real servers, replayed. Their sources and licences are in
//! `fixtures/README.md`; what is constructed around them is said here.

#![allow(clippy::unwrap_used)]

mod common;
use common::{CANARY, Request, Server, json, ok, published, quietly, read, status};
use silene_model::{Domain, MediaKind, Visibility};
use silene_sources::config::{Connection, Kind, NoSecrets};
use silene_sources::detect::{State, detect};
use silene_sources::failure::Code;
use std::path::Path;

fn recorded(name: &str) -> String {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(here.join("tests/fixtures/recorded").join(name)).unwrap()
}

fn serve(answer: impl Fn(&Request) -> common::Reply + Send + Sync + 'static) -> Server {
    Server::start(answer)
}

#[test]
fn the_german_national_library_by_oai_pmh() {
    let server = serve(|r| {
        let name = match r.param("verb").unwrap().as_str() {
            "Identify" => "dnb-oai-identify.xml",
            "ListMetadataFormats" => "dnb-oai-formats.xml",
            // The last page is constructed.
            "ListRecords" if r.param("resumptionToken").is_some() => {
                return ok("text/xml", "<OAI-PMH><ListRecords/></OAI-PMH>");
            }
            _ => "dnb-oai-marc21.xml",
        };
        ok("text/xml", recorded(name))
    });
    let address = format!("{}/oai/repository", server.address);
    let connection = Connection::new(Kind::OaiPmh, address);
    let (records, cursor) = read(&connection, None, &NoSecrets).unwrap();
    assert_eq!(records.len(), 2);
    let first = &records[0].record;
    assert_eq!(first.id, "oai:dnb.de/dnb-all/142657942X");
    assert_eq!(first.domain, Domain::Library);
    let title = &first.title().unwrap().value;
    assert!(title.starts_with("OLG Graz 17.8.2026"), "{title}");
    assert_eq!(records[0].visibility, Visibility::Unknown);
    assert!(cursor.unwrap().starts_with("2026-12-22"));
    let asked = server.requests();
    let list = asked.iter().find(|r| r.param("metadataPrefix").is_some());
    let prefix = list.unwrap().param("metadataPrefix").unwrap();
    assert_eq!(prefix, "MARC21plus-1-xml", "the richest it has");
}

#[test]
fn the_national_library_of_france_by_sru() {
    let server = serve(|r| match r.param("operation").as_deref() {
        // Constructed: only the format it announces matters.
        Some("explain") => ok(
            "text/xml",
            "<explainResponse xmlns=\"http://www.loc.gov/zing/srw/\"><version>1.2</version><record><recordData><explain xmlns=\"http://explain.z3950.org/dtd/2.0/\"><serverInfo><host>x</host></serverInfo><schemaInfo><schema name=\"unimarcXchange\" identifier=\"info:lc/xmlns/marcxchange-v2\"><title>UNIMARC</title></schema></schemaInfo></explain></recordData></record></explainResponse>",
        ),
        _ => ok(
            "text/xml",
            recorded("bnf-sru-unimarc.xml")
                .replace("<srw:numberOfRecords>148<", "<srw:numberOfRecords>2<"),
        ),
    });
    let mut connection = Connection::new(Kind::Sru, format!("{}/api/SRU", server.address));
    connection.options.query = Some("bib.author all \"Christine de Pizan\"".to_owned());
    let (records, _) = read(&connection, None, &NoSecrets).unwrap();
    let titles: Vec<_> = records
        .iter()
        .map(|r| &r.record.title().unwrap().value[..])
        .collect();
    assert_eq!(titles[0], "La cité des dames");
    assert!(titles[1].starts_with("Le Livre des faits et bonnes moeurs du sage roi Charles V"));
    let public = published(records, Domain::Library).join("\n");
    assert!(public.contains("Christine de Pizan") && public.contains("8-LB24-25"));
}

#[test]
fn a_digital_library_on_omeka_s() {
    let server = serve(|r| match r.path() {
        "/api/items" => {
            let mut items: serde_json::Value =
                serde_json::from_str(&recorded("nubis-omeka-s-items.json")).unwrap();
            // Constructed: a value hidden in a public item, a private item.
            let hidden = serde_json::json!({
                "type": "literal", "property_label": "Provenance", "is_public": false,
                "@value": CANARY,
            });
            items[0]["dcterms:provenance"] = serde_json::json!([hidden]);
            // Links to sets, one whose title is private, one public.
            let to = |id: u32, title: &str| {
                serde_json::json!({
                    "type": "resource:itemset", "property_label": "Relation", "is_public": true,
                    "value_resource_id": id, "value_resource_name": "item_sets",
                    "display_title": title,
                })
            };
            items[0]["dcterms:relation"] = serde_json::json!([to(7, CANARY), to(8, "Atlases")]);
            let mut private = items[1].clone();
            private["o:id"] = 99.into();
            private["o:is_public"] = false.into();
            items.as_array_mut().unwrap().push(private);
            json(items)
        }
        "/api/item_sets" => json(serde_json::json!([
            {"o:id": 7, "o:is_public": true, "o:title": CANARY,
             "dcterms:title": [{"is_public": false, "@value": CANARY}]},
            {"o:id": 8, "o:is_public": true,
             "dcterms:title": [{"is_public": true, "@value": "Atlases"}]},
        ])),
        "/api/sites" => json("[]"),
        _ => status(404),
    });
    let connection = Connection::new(Kind::OmekaS, format!("{}/s/nubis/page/x", server.address));
    let (records, _) = read(&connection, None, &NoSecrets).unwrap();
    assert_eq!(records.len(), 3);
    assert_eq!(records[0].record.id, "10470");
    let title = &records[0].record.title().unwrap().value;
    assert!(title.starts_with("Dionysiou Oikoumen"), "{title}");
    assert!(
        records[0]
            .record
            .media
            .iter()
            .any(|m| m.kind == MediaKind::Image)
    );
    let withheld = &records[0].sensitive;
    assert!(!withheld.is_empty() && !format!("{:?}", records[0]).contains(CANARY));
    assert!(format!("{:?}", records[0]).contains("Atlases"));
    assert!(matches!(records[2].visibility, Visibility::Hidden(_)));
    assert_eq!(published(records, Domain::Library).len(), 2);
}

#[test]
fn one_museum_of_museum_digital() {
    let lido = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../silene-formats/tests/fixtures/lido/museum-digital-westfalen-lido.xml");
    let lido = std::fs::read_to_string(lido).unwrap();
    let start = lido.find("<record>").unwrap();
    let end = lido.find("</record>").unwrap() + "</record>".len();
    let record = lido[start..end].to_owned();
    let server = serve(move |r| match (r.path(), r.param("verb").as_deref()) {
        // Constructed, in the shape of its search.
        ("/json/objects", _) if r.param("startwert").as_deref() == Some("0") => {
            json(r#"[{"objekt_id":1,"objekt_erfasst_am":"2026-10-13 09:52:05","total":1}]"#)
        }
        ("/json/objects", _) => json("[]"),
        (_, Some("ListMetadataFormats")) => ok(
            "text/xml",
            "<OAI-PMH><ListMetadataFormats><metadataFormat><metadataPrefix>lido</metadataPrefix><metadataNamespace>http://www.lido-schema.org</metadataNamespace></metadataFormat></ListMetadataFormats></OAI-PMH>",
        ),
        (_, Some("GetRecord")) => ok(
            "text/xml",
            format!("<OAI-PMH><GetRecord>{record}</GetRecord></OAI-PMH>"),
        ),
        _ => status(404),
    });
    let mut connection = Connection::new(Kind::MuseumDigital, &server.address);
    connection.options.sets.push("institution:2".to_owned());
    let (records, _) = read(&connection, None, &NoSecrets).unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].record.domain, Domain::Museum);
    assert_eq!(records[0].visibility, Visibility::Public);
    assert!(records[0].record.title().is_some());
}

/// The MARC of DSpace has no number for its records (field 001).
#[test]
fn a_format_that_does_not_read_leaves_its_place_to_the_next() {
    let serve = |readable: bool| {
        serve(move |r| {
            let list = |name: &str| ok("text/xml", recorded(name));
            let format = r.param("metadataPrefix");
            match (r.path(), r.param("verb").as_deref(), format.as_deref()) {
                ("/oai", Some("ListMetadataFormats"), _) => list("dspace-demo-formats.xml"),
                ("/oai", Some("ListRecords"), Some("mods")) if readable => {
                    list("dspace-demo-mods.xml")
                }
                // Constructed: this list never ends, and none of it reads.
                ("/oai", Some("ListRecords"), _) => {
                    let page = r.param("resumptionToken").unwrap_or_default();
                    let end = format!("<resumptionToken>{page}1</resumptionToken></ListRecords>");
                    let text = recorded("dspace-demo-marc.xml");
                    let text = text.replace("10673/20903", &format!("10673/{page}2"));
                    ok("text/xml", text.replace("</ListRecords>", &end))
                }
                ("/oai", Some("Identify"), _) => ok(
                    "text/xml",
                    "<OAI-PMH><Identify><repositoryName>T</repositoryName></Identify></OAI-PMH>",
                ),
                ("/oai", ..) => ok(
                    "text/xml",
                    "<OAI-PMH><error code=\"noSetHierarchy\"/></OAI-PMH>",
                ),
                _ => status(404),
            }
        })
    };
    let server = serve(true);
    let look = |server: &Server| {
        let typed = format!("{}/oai?verb=Identify", server.address);
        quietly(&NoSecrets, |access| detect(&typed, false, access))
    };
    let found = look(&server);
    assert_eq!(found.state, State::Ready, "{:?}", found.failures);
    let connection = found.connection.unwrap();
    assert_eq!(connection.options.format.as_deref(), Some("mods"));
    // What is kept is what the readings use.
    let (records, _) = read(&connection, None, &NoSecrets).unwrap();
    assert_eq!(records[0].record.id, "oai:demo.dspace.org:10673/20903");

    let server = serve(false);
    let found = look(&server);
    assert_eq!(found.state, State::Nothing(Code::NothingFound));
    assert!(server.requests().len() < 50, "{}", server.requests().len());
}
