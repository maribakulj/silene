//! Each software's own interface, with constructed answers in its shape: what
//! the software hides, or gives for its own needs, stays out.

#![allow(clippy::unwrap_used)]

mod common;
use common::{CANARY, Request, Server, json, published, read, status};
use serde_json::{Value, json as value};
use silene_formats::mapping::Mapping;
use silene_model::{Domain, MediaKind, SourceRecord, Visibility};
use silene_sources::config::{Connection, Credential, Kind, NoSecrets, Part, Secrets};
use silene_sources::connector::{Item, Start};
use silene_sources::detect::examine;
use silene_sources::failure::Code;
use silene_sources::json::propose_api;
use std::collections::BTreeMap;

fn secrets(credential: Credential) -> BTreeMap<String, Credential> {
    BTreeMap::from([("k".to_owned(), credential)])
}

fn key(user: Option<&str>) -> BTreeMap<String, Credential> {
    secrets(Credential::Key {
        user: user.map(str::to_owned),
        key: "s3cret".to_owned(),
    })
}

fn connect(kind: Kind, address: String) -> Connection {
    Connection {
        credential: Some("k".to_owned()),
        ..Connection::new(kind, address)
    }
}

/// What Silene proposes for a source, as if a person had agreed to all.
fn proposed(connection: &Connection, secrets: &dyn Secrets) -> Mapping {
    let findings = common::quietly(secrets, |a| examine(connection, None, a)).unwrap();
    findings.mapping.unwrap().mapping()
}

fn title(record: &SourceRecord) -> &str {
    record.record.title().map_or("-", |t| t.value.as_str())
}

fn titles(records: &[SourceRecord]) -> Vec<&str> {
    records.iter().map(title).collect()
}

fn page(r: &Request, name: &str) -> usize {
    r.param(name).and_then(|p| p.parse().ok()).unwrap_or(0)
}

#[test]
fn piwigo_as_a_visitor() {
    let server = Server::start(|r| {
        let result = match r.param("method").unwrap_or_default().as_str() {
            "pwg.getVersion" => value!("15.2.0"),
            "pwg.categories.getImages" if page(r, "page") == 0 => value!({
                "paging": {"page": 0, "per_page": 100, "count": 2, "total_count": "2"},
                "images": [{"id": 1}, {"id": 2}],
            }),
            "pwg.categories.getImages" => value!({
                "paging": {"page": 1, "per_page": 100, "count": 0, "total_count": "2"},
                "images": [],
            }),
            "pwg.images.getInfo" if r.param("image_id").as_deref() == Some("1") => value!({
                "id": 1, "file": CANARY, "name": "Le pont", "author": "Studio Martin",
                "date_creation": "1931-05-01 00:00:00", "added_by": CANARY, "level": "0",
                "comments": [{"author": CANARY}],
                "categories": [{"id": 3, "name": "Ville"}],
                "tags": [{"id": 1, "name": "ponts"}],
                "page_url": "https://p.example.org/picture.php?/1",
                "derivatives": {"thumb": {"url": "https://p.example.org/t.jpg", "width": 144, "height": 96}},
                "element_url": format!("https://p.example.org/{CANARY}.jpg"),
            }),
            _ => {
                return common::ok(
                    "application/json",
                    "{\"stat\":\"fail\",\"err\":404,\"message\":\"x\"}",
                );
            }
        };
        json(value!({"stat": "ok", "result": result}))
    });
    let connection = Connection::new(
        Kind::Piwigo,
        format!("{}/index.php?/categories", server.address),
    );
    let (records, _) = read(&connection, None, &NoSecrets).unwrap();
    assert_eq!(titles(&records), ["Le pont"]);
    let public = published(records, Domain::Photo).join("");
    assert!(public.contains("1931") && public.contains("ponts"));
    assert!(!public.contains(CANARY));
}

#[test]
fn collectiveaccess_reads_the_access_codes_again() {
    let object = |id: u32, access: &str, name: &str| {
        let b = |code: &str, v: &str| value!({"code": code, "values": [{"value": v}]});
        value!({"id": id, "bundles": [
            b("ca_objects.object_id", &id.to_string()),
            b("ca_objects.idno", &format!("INV-{id}")),
            b("ca_objects.preferred_labels.name", name),
            b("ca_objects.access%convertCodesToIdno=0&delimiter=|", access),
            b("ca_objects.related.object_id", "8|9"),
            b("ca_objects.related.preferred_labels.name", &format!("Shown|{CANARY}")),
            b("ca_objects.related.access", "1|0"),
            b("ca_objects.credit_line", "Don de la ville"),
            // An author who gave it too, a private person, a painter.
            b("ca_entities.entity_id", "5|6|7"),
            b("ca_entities.preferred_labels.displayname", &format!("Martin, Anne|{CANARY}|Leroy, Luc")),
            b("ca_entities.access", "1|0|1"),
            b("ca_objects_x_entities.entity_id", "5|5|6|7"),
            b("ca_objects_x_entities.type_id", "author|donateur|author|peintre"),
        ]})
    };
    let serve = move |rows: Vec<Value>| {
        Server::start(move |r| {
            if r.path().ends_with("/Auth") {
                return json(value!({"ok": true, "data": {"login": {"jwt": "token"}}}));
            }
            assert_eq!(r.header("authorization"), Some("Bearer token"));
            assert!(r.body.contains("\"access\":[1]"));
            json(value!({"ok": true, "data": {"search": {"count": rows.len(), "result": rows}}}))
        })
    };
    let account = secrets(Credential::Password {
        user: "silene".into(),
        password: "s3cret".into(),
    });
    let server = serve(vec![object(1, "1", "Vase")]);
    let connection = connect(Kind::Collectiveaccess, server.address.clone());
    // Its lists of related objects do not come joined by our delimiter here:
    // unless they line up, none is taken rather than guessed.
    let (split, _) = read(&connection, None, &account).unwrap();
    assert_eq!(titles(&split), ["Vase"]);
    assert!(split[0].record.relations.is_empty());
    assert!(
        split[0]
            .unread
            .iter()
            .any(|u| u.path == "ca_objects.related")
    );
    assert!(!published(split, Domain::Museum).join("").contains(CANARY));

    // An object whose collections cannot be told may be in one that is
    // excluded: it is not shown, and the others are.
    let mut unsure = object(2, "1", CANARY);
    let bundles = unsure["bundles"].as_array_mut().unwrap();
    bundles.push(value!({"code": "ca_collections.collection_id", "values": [{"value": "3"}]}));
    let server = serve(vec![unsure, object(1, "1", "Vase")]);
    let connection = connect(Kind::Collectiveaccess, server.address.clone());
    let (mut read_well, mut failed) = (Vec::new(), Vec::new());
    common::quietly(&account, |access| {
        let source = silene_sources::profiles::open(&connection, None, access).unwrap();
        let mut hear = |item| {
            match item {
                Item::Record(record) => read_well.push(*record),
                Item::Failed { id, .. } => failed.push(id),
                _ => {}
            }
            Ok(())
        };
        source.read(&Start::default(), &mut hear).unwrap();
    });
    assert_eq!(titles(&read_well), ["Vase"]);
    assert_eq!(failed, [Some("2".to_owned())]);

    let mut row = object(1, "1", "Vase");
    for bundle in row["bundles"].as_array_mut().unwrap() {
        let values = bundle["values"][0]["value"].as_str().unwrap().to_owned();
        let parts: Vec<_> = values.split('|').map(|v| value!({"value": v})).collect();
        bundle["values"] = value!(parts);
    }
    let server = serve(vec![row]);
    let mut connection = connect(Kind::Collectiveaccess, server.address.clone());
    let (records, _) = read(&connection, None, &account).unwrap();
    assert_eq!(titles(&records), ["Vase"]);
    let words: Vec<_> = records[0].ties.iter().map(|t| t.word.clone()).collect();
    let makers: Vec<_> = records[0].record.makers().collect();
    assert_eq!(makers.len(), 1);
    assert_eq!(makers[0].agent.names[0].value, "Martin, Anne");
    let public = published(records, Domain::Museum).join("");
    assert!(public.contains("INV-1") && public.contains("Don de la ville"));
    assert!(!public.contains(CANARY));
    // Two words are the institution's own: held back, and told by name.
    assert!(!public.contains("Leroy"));
    assert_eq!(words, ["donateur", "peintre"]);
    let parts = [("donateur", Part::Hidden), ("peintre", Part::Author)];
    connection.options.parts = parts.map(|(w, p)| (w.to_owned(), p)).into();
    let (records, _) = read(&connection, None, &account).unwrap();
    assert_eq!(records[0].record.makers().count(), 2);
    assert!(records[0].ties.is_empty() && records[0].sensitive.len() == 1);

    let server = serve(vec![object(2, "0", CANARY)]);
    let connection = connect(Kind::Collectiveaccess, server.address.clone());
    let refused = read(&connection, None, &account).unwrap_err();
    assert_eq!(refused.code, Code::PrivateServed);
    assert!(!format!("{refused:?}").contains(CANARY));

    // What another row says of itself is not asked for: it may be hidden.
    for field in [
        "ca_collections.idno",
        "ca_objects.parent.idno",
        "ca_sets.set_code",
    ] {
        let mut connection = connect(Kind::Collectiveaccess, server.address.clone());
        connection.options.fields = vec![field.to_owned()];
        let refused = read(&connection, None, &account).unwrap_err();
        assert_eq!(refused.code, Code::BadConfiguration, "{field}");
    }
}

#[test]
fn collectionspace_through_its_public_gateway() {
    let server = Server::start(|r| {
        if r.path() != "/gateway/core/es/doc/_search" {
            return status(404);
        }
        let row = value!({"_id": "x", "sort": [1], "_source": {
            "ecm:name": "abc-1",
            "collectionobjects_common:objectNumber": "2020.1.1",
            "collectionobjects_common:titleGroupList": [{"title": "Basket"}],
            "collectionobjects_common:computedCurrentLocation":
                format!("urn:cspace:core:item:name(x)'{CANARY}'"),
        }});
        let rows = if r.body.contains("search_after") {
            vec![]
        } else {
            vec![row]
        };
        json(value!({"timed_out": false, "_shards": {"failed": 0},
            "hits": {"total": 1, "hits": rows}}))
    });
    let address = format!("{}/gateway/core", server.address);
    let connection = Connection::new(Kind::Collectionspace, address);
    let (records, _) = read(&connection, None, &NoSecrets).unwrap();
    assert_eq!(titles(&records), ["Basket"]);
    assert!(!published(records, Domain::Museum).join("").contains(CANARY));
}

#[test]
fn dspace_shows_its_discoverable_items() {
    let server = Server::start(|r| match r.path() {
        "/server/api" => json(
            value!({"dspaceUI": "https://repo.example.org", "dspaceName": "Repo", "dspaceVersion": "DSpace 8.1"}),
        ),
        "/server/api/discover/search/objects" => {
            let item = |id: &str, discoverable: bool, title: &str| {
                value!({"_embedded": {"indexableObject": {
                    "uuid": id, "name": title, "inArchive": true, "discoverable": discoverable,
                    "withdrawn": false, "lastModified": "2026-01-01T00:00:00Z", "type": "item",
                    "metadata": {
                        "dc.title": [{"value": title, "language": "en_US"}],
                        "dc.description.provenance": [{"value": format!("Submitted by {CANARY}")}],
                    },
                }}})
            };
            let rows = if page(r, "page") == 0 {
                vec![item("a", true, "A thesis"), item("b", false, CANARY)]
            } else {
                vec![]
            };
            json(value!({"_embedded": {"searchResult": {
                "page": {"totalElements": 2}, "_embedded": {"objects": rows}}}}))
        }
        _ => status(404),
    });
    let connection = Connection::new(Kind::Dspace, server.address.clone());
    let (records, _) = read(&connection, None, &NoSecrets).unwrap();
    assert_eq!(records.len(), 2);
    let public = published(records, Domain::Library);
    assert_eq!(public.len(), 1);
    assert!(public[0].contains("https://repo.example.org/items/a"));
    assert!(!public[0].contains(CANARY));
}

#[test]
fn omeka_classic_keeps_private_items_private() {
    let server = Server::start(|r| match r.path() {
        "/api/items" if page(r, "page") == 1 => {
            let item = |id: u32, public: bool, title: &str| {
                value!({
                    "id": id, "public": public, "modified": "2026-01-01T00:00:00+00:00",
                    "owner": {"id": 1, "url": CANARY}, "files": {"count": 0},
                    "collection": {"id": 5}, "tags": [{"name": "map"}],
                    "element_texts": [{"html": false, "text": title,
                        "element_set": {"name": "Dublin Core"}, "element": {"name": "Title"}}],
                })
            };
            json(value!([item(1, true, "A map"), item(2, false, CANARY)]))
        }
        "/api/collections" if page(r, "page") == 1 => {
            json(value!([{"id": 5, "public": true, "element_texts": [
            {"html": false, "text": "Maps", "element_set": {"name": "Dublin Core"},
             "element": {"name": "Title"}}]}]))
        }
        _ => json("[]"),
    });
    let connection = Connection::new(
        Kind::OmekaClassic,
        format!("{}/items/browse", server.address),
    );
    let (records, _) = read(&connection, None, &NoSecrets).unwrap();
    let public = published(records, Domain::Museum);
    assert_eq!(public.len(), 1);
    assert!(public[0].contains("Maps") && !public[0].contains(CANARY));
}

/// Constructed, as Omeka S 4.2.1 answered: `display_title` is a title the set
/// keeps private.
#[test]
fn omeka_s_names_a_set_by_the_title_it_shows() {
    let set = |id: u32, public: bool, titles: Value| value!({"o:id": id, "o:is_public": public, "o:title": CANARY, "dcterms:title": titles});
    let title = |text: &str, public: bool| value!({"@value": text, "is_public": public});
    let link = |id: u32, name: &str| {
        value!({"type": "resource", "is_public": true, "value_resource_id": id,
            "value_resource_name": name, "display_title": CANARY})
    };
    let server = Server::start(move |r| match r.path() {
        _ if page(r, "page") > 1 => json("[]"),
        "/api/item_sets" => json(value!([
            set(1, true, value!([title(CANARY, false), title("Open", true)])),
            set(2, true, value!([title(CANARY, false)])),
            set(3, false, value!([title(CANARY, true)])),
        ])),
        "/api/items" => json(value!([{
            "o:id": 9, "o:is_public": true, "o:item_set": [{"o:id": 1}, {"o:id": 2}, {"o:id": 3}],
            "dcterms:title": [title("A map", true)],
            "dcterms:isPartOf": [link(1, "item_sets"), link(2, "item_sets"), link(3, "item_sets")],
            "dcterms:relation": [link(8, "items"), link(7, "media")],
        }])),
        _ => json("[]"),
    });
    let connection = Connection::new(Kind::OmekaS, server.address.clone());
    let (records, _) = read(&connection, None, &NoSecrets).unwrap();
    assert!(!format!("{records:?}").contains(CANARY), "{records:?}");
    let record = &records[0].record;
    assert_eq!(record.collections.len(), 1);
    let ids: Vec<_> = record
        .relations
        .iter()
        .filter_map(|r| r.link().record_id.as_deref())
        .collect();
    assert_eq!((record.relations.len(), &ids[..]), (2, &["8"][..]));
    assert_eq!(records[0].unread.len(), 3);
}

#[test]
fn resourcespace_signs_and_keeps_to_the_open_ones() {
    use sha2::{Digest, Sha256};
    let server = Server::start(|r| {
        let (query, sign) = r
            .target
            .split_once('?')
            .unwrap()
            .1
            .split_once("&sign=")
            .unwrap();
        let expected: String = Sha256::digest(format!("s3cret{query}"))
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(sign, expected);
        assert!(!r.target.contains("s3cret"));
        match r.param("function").unwrap().as_str() {
            "search_get_previews" => json(value!({"total": 3, "data": [
                {"ref": "1", "access": "0", "archive": "0", "url_pre": "https://r.example.org/1.jpg"},
                {"ref": "2", "access": "1", "archive": "0", "field8": CANARY},
                {"ref": "3", "access": "0", "archive": "2", "field8": CANARY},
            ]})),
            "get_resource_field_data" => {
                assert_eq!(r.param("param1").as_deref(), Some("1"));
                json(value!([
                    {"name": "title", "title": "Title", "value": "Harbour at night"},
                    {"name": "credit", "title": "Credit", "value": "A. Dupont"},
                    {"name": "date", "title": "Date", "value": "1962"},
                ]))
            }
            _ => json("false"),
        }
    });
    let connection = connect(
        Kind::Resourcespace,
        format!("{}/pages/home.php", server.address),
    );
    let secrets = key(Some("silene"));
    let mapping = proposed(&connection, &secrets);
    let (records, _) = read(&connection, Some(&mapping), &secrets).unwrap();
    assert_eq!(records.len(), 3);
    assert_eq!(records[0].record.id, "1");
    assert_eq!(titles(&records)[0], "Harbour at night");
    assert_eq!(records[0].record.media[0].kind, MediaKind::Image);
    assert_eq!(records[0].visibility, Visibility::Unknown);
    let public = published(records, Domain::Photo);
    assert_eq!(public.len(), 1);
    assert!(!public[0].contains(CANARY));
    let without = read(&connection, None, &NoSecrets).unwrap_err();
    assert_eq!(without.code, Code::MissingSecret);
}

#[test]
fn phraseanet_gives_its_captions() {
    let server = Server::start(|r| {
        assert_eq!(r.header("authorization"), Some("OAuth s3cret"));
        assert!(r.header("accept").unwrap().contains("record-extended"));
        let rows = if page(r, "offset_start") == 0 {
            value!([{
                "databox_id": 1, "record_id": 42, "original_name": CANARY,
                "updated_on": "2026-02-01T10:00:00+01:00",
                "thumbnail": {"permalink": {"is_activated": true, "url": "https://ph.example.org/t.jpg"}},
                "caption": [
                    {"name": "Title", "value": "Atelier"},
                    {"name": "Identifier", "value": "Q.1"},
                    {"name": "Keywords", "value": "tissage"},
                    {"name": "Keywords", "value": "laine"},
                ],
            }])
        } else {
            value!([])
        };
        json(value!({"meta": {"http_code": 200}, "response": {
            "offset_start": 0, "per_page": 100, "total_results": 1, "results": rows}}))
    });
    let connection = connect(Kind::Phraseanet, server.address.clone());
    let secrets = key(None);
    let mapping = proposed(&connection, &secrets);
    let (records, _) = read(&connection, Some(&mapping), &secrets).unwrap();
    // Its own number, and the one its people typed.
    assert_eq!(records[0].record.id, "1_42");
    assert_eq!(records[0].record.identifiers[0].value, "Q.1");
    assert_eq!(
        records[0].record.media[0].url,
        "https://ph.example.org/t.jpg"
    );
    let public = published(records, Domain::Photo).join("");
    assert!(public.contains("Atelier") && public.contains("laine"));
    assert!(!public.contains(CANARY), "{public}");
}

const DOCS: usize = 1100;

fn doc(n: usize) -> Value {
    value!({"title": format!("Notice {n}"), "author": "Anonyme", "year": 1900 + n % 100})
}

fn elastic(r: &Request) -> common::Reply {
    let from = match r.path() {
        "/_cat/indices" => {
            return json(value!([
                {"index": ".kibana_1", "docs.count": "3"},
                {"index": "books", "docs.count": DOCS.to_string()},
            ]));
        }
        "/books/_search" => 0,
        "/_search/scroll" => {
            let body: Value = serde_json::from_str(&r.body).unwrap();
            let at = body["scroll_id"].as_str().unwrap();
            match at.strip_prefix("s").and_then(|n| n.parse::<usize>().ok()) {
                Some(n) => n,
                None => return status(404),
            }
        }
        _ => return status(404),
    };
    let to = (from + 500).min(DOCS);
    let hits: Vec<_> = (from..to)
        .map(|n| value!({"_id": format!("id{n}"), "_source": doc(n)}))
        .collect();
    json(
        value!({"_scroll_id": format!("s{to}"), "timed_out": false, "_shards": {"failed": 0},
        "hits": {"total": {"value": DOCS, "relation": "eq"}, "hits": hits}}),
    )
}

#[test]
fn an_elasticsearch_index_is_read_whole() {
    let server = Server::start(elastic);
    let connection = Connection::new(Kind::Elasticsearch, server.address.clone());
    let mapping = proposed(&connection, &NoSecrets);
    let (records, cursor) = read(&connection, Some(&mapping), &NoSecrets).unwrap();
    assert_eq!((records.len(), cursor), (DOCS, None));
    assert_eq!(records[0].record.id, "id0");
    assert_eq!(titles(&records)[DOCS - 1], "Notice 1099");
}

#[test]
fn several_indexes_ask_for_a_choice() {
    let server = Server::start(|r| match r.path() {
        "/_cat/indices" => json(value!([{"index": "a"}, {"index": "b"}])),
        _ => status(404),
    });
    let mut connection = Connection::new(Kind::Opensearch, server.address.clone());
    let choose = read(&connection, None, &NoSecrets).unwrap_err();
    assert_eq!(choose.code, Code::ChooseCollection);
    connection.options.sets.push("../_all".to_owned());
    let refused = read(&connection, None, &NoSecrets).unwrap_err();
    assert_eq!(refused.code, Code::BadConfiguration);
}

#[test]
fn a_solr_core_is_read_whole() {
    let server = Server::start(|r| match r.path() {
        "/solr/admin/cores" => json(value!({"status": {"books": {"index": {"numDocs": DOCS}}}})),
        "/solr/books/schema/uniquekey" => json(value!({"uniqueKey": "key"})),
        "/solr/books/select" => {
            assert_eq!(r.param("sort").as_deref(), Some("key asc"));
            let mark = r.param("cursorMark").unwrap();
            let from: usize = mark.parse().unwrap_or(0);
            let to = (from + 500).min(DOCS);
            let docs: Vec<_> = (from..to)
                .map(|n| {
                    let mut doc = doc(n);
                    doc["key"] = format!("k{n}").into();
                    doc["_version_"] = 1.into();
                    doc
                })
                .collect();
            json(value!({"response": {"numFound": DOCS, "docs": docs},
                "nextCursorMark": to.to_string()}))
        }
        _ => status(404),
    });
    let connection = Connection::new(Kind::Solr, format!("{}/solr", server.address));
    let mapping = proposed(&connection, &NoSecrets);
    let (records, _) = read(&connection, Some(&mapping), &NoSecrets).unwrap();
    assert_eq!(records.len(), DOCS);
    assert_eq!(records[7].record.id, "k7");
    let paths = records.iter().flat_map(|r| &r.unread);
    assert!(paths.clone().all(|u| u.path != "_version_"));
}

#[test]
fn an_unknown_interface_is_proposed_then_read() {
    let server = Server::start(|r| {
        if r.path() != "/data/objects" {
            return status(404);
        }
        let page = page(r, "page").max(1);
        let rows: Vec<_> = (0..20)
            .map(|n| (page - 1) * 20 + n)
            .filter(|n| *n < 45)
            .map(|n| value!({"objectId": n + 1, "title": format!("Vase {n}"), "maker": "Inconnu"}))
            .collect();
        json(value!({"meta": {"page": page, "total": 45}, "objects": rows}))
    });
    let url = server.url("/data/objects?page=1");
    let answer = server.client().get(&url).unwrap();
    let mut connection = Connection::new(Kind::JsonApi, url.as_str());
    connection.options.api = Some(propose_api(&answer).unwrap().api);
    let mapping = proposed(&connection, &NoSecrets);
    let (records, _) = read(&connection, Some(&mapping), &NoSecrets).unwrap();
    assert_eq!(records.len(), 45);
    assert_eq!(titles(&records)[44], "Vase 44");
    assert_eq!(records[0].record.id, "1");
}
