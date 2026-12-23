//! The Linked Art we write, checked against its official JSON schemas.
#![allow(clippy::unwrap_used)]

mod common;

use common::{
    MATCHED, matched, publish, published, published_by_yale, samples, site, words, words_by_part,
};
use jsonschema::{Resource, Validator};
use serde_json::{Value, json};
use silene_formats::{
    linked_art::{entities, object},
    names::{EntityKind, agent_id, record_of},
};
use silene_model::*;
use silene_policy::Published;
use std::collections::{BTreeMap, BTreeSet};

const SCHEMAS: [(&str, &str); 11] = [
    ("core", include_str!("fixtures/linked-art/core.json")),
    ("concept", include_str!("fixtures/linked-art/concept.json")),
    ("digital", include_str!("fixtures/linked-art/digital.json")),
    ("event", include_str!("fixtures/linked-art/event.json")),
    ("group", include_str!("fixtures/linked-art/group.json")),
    ("image", include_str!("fixtures/linked-art/image.json")),
    ("object", include_str!("fixtures/linked-art/object.json")),
    ("person", include_str!("fixtures/linked-art/person.json")),
    ("place", include_str!("fixtures/linked-art/place.json")),
    ("set", include_str!("fixtures/linked-art/set.json")),
    ("text", include_str!("fixtures/linked-art/text.json")),
];

struct Checker(BTreeMap<&'static str, Validator>);

impl Checker {
    fn new() -> Self {
        let read: Vec<(_, Value)> = SCHEMAS
            .iter()
            .map(|(name, text)| (*name, serde_json::from_str(text).unwrap()))
            .collect();
        let resources = || {
            read.iter().map(|(name, schema)| {
                let mut schema = schema.clone();
                if *name == "core" {
                    // Written as before 2020-12, where a list of items is an error.
                    let context = &mut schema["$defs"]["ContextStringOrArray"]["anyOf"][1];
                    let items = context.as_object_mut().unwrap().remove("items").unwrap();
                    assert!(items.is_array());
                    context["prefixItems"] = items;
                }
                let resource = Resource::from_contents(schema).unwrap();
                let id = format!("https://linked.art/api/1.0/schema/{name}.json");
                (id, resource)
            })
        };
        let build = |schema: &Value| {
            jsonschema::options()
                .with_resources(resources())
                .build(schema)
                .unwrap()
        };
        Self(read.iter().skip(1).map(|(n, s)| (*n, build(s))).collect())
    }

    fn errors(&self, doc: &Value) -> Vec<String> {
        let class = doc["type"].as_str().unwrap();
        let schema = match class {
            "HumanMadeObject" => "object",
            "LinguisticObject" => "text",
            "VisualItem" => "image",
            "DigitalObject" => "digital",
            "Activity" => "event",
            "Set" => "set",
            "Person" => "person",
            "Group" => "group",
            "Place" => "place",
            _ => "concept",
        };
        // The links of the API are outside of the model, and of its schemas.
        let mut doc = doc.clone();
        let links = doc.as_object_mut().unwrap().remove("_links").unwrap();
        assert_eq!(links["self"]["href"], doc["id"]);
        self.0[schema]
            .iter_errors(&doc)
            .map(|e| format!("{class} {} {}", e.instance_path, short(&e.to_string())))
            .collect()
    }
}

fn short(text: &str) -> String {
    text.chars().take(300).collect()
}

#[test]
fn documents_are_valid() {
    let kinds = check_schemas(published());
    assert_eq!(kinds.len(), 13, "one of each class");
}

#[test]
fn validated_links_are_written_and_valid() {
    check_schemas(matched());
    let (all, before) = (matched(), published());
    for (p, before) in all.iter().zip(&before) {
        let text = |p| {
            let mut all = vec![object(p, &site())];
            all.extend(entities(p, &site()).into_iter().map(|e| e.document));
            serde_json::to_string(&all).unwrap()
        };
        let (with, without) = (text(p), text(before));
        let cites = p.id != "test_bare";
        assert_eq!(
            MATCHED.iter().any(|iri| with.contains(iri)),
            cites,
            "{}",
            p.id
        );
        assert!(!MATCHED.iter().any(|iri| without.contains(iri)));
    }
    let agents = |records: &[Published]| -> BTreeSet<String> {
        let all = records.iter().flat_map(|p| entities(p, &site()));
        all.map(|e| e.id).collect()
    };
    // Every page keeps its address.
    assert!(agents(&before).is_subset(&agents(&all)));
}

#[test]
#[ignore = "needs SILENE_YCBA, a directory filled by tools/ycba/fetch.py, and SILENE_YCBA_LIDO"]
fn yale_objects_hold_too() {
    check_schemas(published_by_yale());
    check_entities(published_by_yale());
    check_words(published_by_yale());
    check_makers(published_by_yale());
}

fn check_schemas(records: Vec<Published>) -> BTreeMap<String, usize> {
    let checker = Checker::new();
    let mut kinds = BTreeMap::new();
    let mut errors = BTreeSet::new();
    for p in records {
        let object = object(&p, &site());
        assert_eq!(object["id"], site().record_url(&p.id));
        let entities = entities(&p, &site());
        for e in &entities {
            assert_eq!(e.document["id"], site().entity_url(&e.id));
            assert!(e.id.starts_with(e.kind.name()), "{}", e.id);
            let own = matches!(e.kind, EntityKind::Visual | EntityKind::Digital);
            assert_eq!(record_of(&e.id), own.then_some(p.id.as_str()));
        }
        for doc in entities.into_iter().map(|e| e.document).chain([object]) {
            let class = doc["type"].as_str().unwrap().to_owned();
            *kinds.entry(class).or_insert(0) += 1;
            errors.extend(checker.errors(&doc));
        }
    }
    println!("{kinds:?}");
    assert!(errors.is_empty(), "{errors:#?}");
    kinds
}

#[test]
fn the_check_finds_a_fault() {
    let checker = Checker::new();
    let mut doc = object(&published()[0], &site());
    assert!(checker.errors(&doc).is_empty());
    doc["made_of"] = json!([{"type": "Material"}]);
    doc["maker"] = json!("someone");
    assert!(checker.errors(&doc).len() >= 2);
}

#[test]
fn every_entity_named_is_described() {
    check_entities(published());
}

#[test]
fn every_word_is_there() {
    check_words(published());
}

#[test]
fn nobody_is_made_an_author() {
    check_makers(samples().into_iter().map(|s| publish(s.read)).collect());
}

/// Every address of ours that a document gives has its own document.
fn check_entities(records: Vec<Published>) {
    fn ids(v: &Value, out: &mut BTreeSet<String>) {
        match v {
            Value::Array(a) => a.iter().for_each(|v| ids(v, out)),
            Value::Object(o) => {
                out.extend(o.get("id").and_then(Value::as_str).map(str::to_owned));
                o.values().for_each(|v| ids(v, out));
            }
            _ => {}
        }
    }
    for p in records {
        let entities = entities(&p, &site());
        let mut named = BTreeSet::new();
        ids(&object(&p, &site()), &mut named);
        entities.iter().for_each(|e| ids(&e.document, &mut named));
        let known: BTreeSet<_> = entities.iter().map(|e| site().entity_url(&e.id)).collect();
        let ours = site().entity_url("");
        let lost: Vec<_> = named
            .iter()
            .filter(|n| n.starts_with(&ours) && !known.contains(*n))
            .collect();
        assert!(lost.is_empty(), "{lost:?}");
    }
}

fn check_words(records: Vec<Published>) {
    let mut missing = BTreeSet::new();
    for p in records {
        let mut held = BTreeSet::new();
        let documents = entities(&p, &site()).into_iter().map(|e| e.document);
        for doc in documents.chain([object(&p, &site())]) {
            let text = doc.to_string().replace("T23:59:59Z", "");
            words(&serde_json::from_str(&text).unwrap(), &mut held);
        }
        for (part, wanted) in words_by_part(&p.record) {
            // The day of the record, not a fact about the thing.
            if part == "modified" {
                continue;
            }
            let lost = wanted.difference(&held);
            missing.extend(lost.map(|w| format!("{:?} {part} {w}", p.record.kind)));
        }
    }
    assert!(missing.is_empty(), "{missing:#?}");
}

/// Wherever a document says that someone "carried out" a making.
fn makers(v: &Value, inside: bool, out: &mut BTreeSet<String>) {
    match v {
        Value::Array(a) => a.iter().for_each(|v| makers(v, inside, out)),
        Value::Object(o) => {
            for (k, v) in o {
                if k == "carried_out_by" && inside {
                    let names = v.as_array().unwrap().iter();
                    out.extend(names.map(|a| a["_label"].as_str().unwrap().to_owned()));
                }
                makers(v, inside || k == "produced_by" || k == "created_by", out);
            }
        }
        _ => {}
    }
}

fn check_makers(records: Vec<Published>) {
    let mut count = 0;
    for p in records {
        let mut found = BTreeSet::new();
        let documents = entities(&p, &site()).into_iter().map(|e| e.document);
        for doc in documents.chain([object(&p, &site())]) {
            makers(&doc, false, &mut found);
        }
        let mut wanted = BTreeSet::new();
        for q in p.record.events.iter().flat_map(|e| &e.participations) {
            let lived = q.agent.birth.is_some() || q.agent.death.is_some();
            let known =
                agent_id(&q.agent).is_some() && (q.agent.kind != AgentKind::Unknown || lived);
            if q.is_maker() && known {
                wanted.insert(q.agent.first_name().unwrap().to_owned());
                count += 1;
            }
        }
        assert!(wanted.is_subset(&found), "{wanted:?} {found:?}");
        // Someone may be sure of one part and supposed of another.
        let (sure, supposed): (Vec<_>, Vec<_>) = (p.record.events.iter())
            .flat_map(|e| &e.participations)
            .partition(|q| q.attribution == Attribution::Direct && q.certainty.is_stated());
        let sure: BTreeSet<_> = sure.iter().filter_map(|q| q.agent.first_name()).collect();
        for name in supposed.iter().filter_map(|q| q.agent.first_name()) {
            assert!(sure.contains(name) || !found.contains(name), "{name}");
        }
    }
    println!("{count} makers");
}
