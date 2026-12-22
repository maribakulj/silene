//! The CIDOC CRM we write, checked against the official RDFS.
#![allow(clippy::unwrap_used)]

#[path = "lido_samples/mod.rs"]
mod common;

use common::{publish, published, published_by_yale, samples, site, split, words_by_part};
use oxttl::{NTriplesParser, TurtleParser};
use silene_formats::{crm, xml};
use silene_model::*;
use silene_policy::Published;
use std::collections::{BTreeSet, HashMap, HashSet};

const CRM: &str = "http://www.cidoc-crm.org/cidoc-crm/";
const TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const LITERAL: &str = "http://www.w3.org/2000/01/rdf-schema#Literal";

/// The classes with all those above them, the properties with domain and range.
struct Schema {
    above: HashMap<String, HashSet<String>>,
    properties: HashMap<String, (String, String)>,
}

fn schema() -> Schema {
    let rdfs = include_bytes!("fixtures/crm/CIDOC_CRM_v7.1.3.rdf");
    let root = xml::parse(rdfs.strip_prefix(b"\xef\xbb\xbf").unwrap_or(rdfs)).unwrap();
    let resource = |e: &xml::Element, name: &str| -> Vec<String> {
        e.all(name)
            .filter_map(|e| e.attr("resource"))
            .map(str::to_owned)
            .collect()
    };
    let name = |iri: &str| match iri.contains("://") {
        true => iri.to_owned(),
        false => format!("{CRM}{iri}"),
    };
    let mut parents = HashMap::new();
    let mut properties = HashMap::new();
    for e in root.elements() {
        let Some(about) = e.attr("about").map(name) else {
            continue;
        };
        match e.name.as_str() {
            "Class" => {
                let up: Vec<_> = resource(e, "subClassOf").iter().map(|c| name(c)).collect();
                parents.insert(about, up);
            }
            "Property" => {
                let one = |n| resource(e, n).pop().map(|c| name(&c)).unwrap();
                properties.insert(about, (one("domain"), one("range")));
            }
            _ => {}
        }
    }
    let above = parents
        .keys()
        .map(|class| {
            let mut all = HashSet::new();
            let mut open = vec![class.clone()];
            while let Some(c) = open.pop() {
                open.extend(parents.get(&c).into_iter().flatten().cloned());
                all.insert(c);
            }
            (class.clone(), all)
        })
        .collect();
    Schema { above, properties }
}

type Triple = (String, String, String, bool);

fn triples(nt: &str) -> Vec<Triple> {
    NTriplesParser::new()
        .for_slice(nt)
        .map(|t| triple(t.unwrap_or_else(|e| panic!("{e}"))))
        .collect()
}

fn triple(t: oxrdf::Triple) -> Triple {
    let subject = t.subject.to_string();
    let node = |s: String| s.trim_matches(['<', '>']).to_owned();
    (
        node(subject),
        t.predicate.as_str().to_owned(),
        node(t.object.to_string()),
        t.object.is_literal(),
    )
}

/// Every breach of a class, a domain or a range.
fn breaches(schema: &Schema, triples: &[Triple]) -> BTreeSet<String> {
    let mut classes: HashMap<&str, HashSet<&String>> = HashMap::new();
    let mut out = BTreeSet::new();
    for (s, p, o, _) in triples {
        if p == TYPE {
            match schema.above.get(o) {
                Some(all) => classes.entry(s).or_default().extend(all),
                None => drop(out.insert(format!("no class {o}"))),
            }
        }
    }
    let is = |node: &str, class: &String| classes.get(node).is_some_and(|c| c.contains(class));
    for (s, p, o, literal) in triples {
        let Some(short) = p.strip_prefix(CRM) else {
            continue;
        };
        let Some((domain, range)) = schema.properties.get(p) else {
            out.insert(format!("no property {short}"));
            continue;
        };
        if !is(s, domain) {
            out.insert(format!("{short}: domain {domain}, {:?}", classes.get(&**s)));
        }
        if *literal != (range == LITERAL) || !literal && !is(o, range) {
            out.insert(format!("{short}: range {range}, {:?}", classes.get(&**o)));
        }
    }
    out
}

#[test]
fn domains_and_ranges_hold() {
    check_ranges(published());
}

#[test]
fn turtle_says_the_same() {
    check_turtle(published());
}

#[test]
fn every_word_is_there() {
    check_words(published());
}

#[test]
fn nobody_is_made_an_author() {
    check_makers(samples().into_iter().map(|s| publish(s.read)).collect());
}

#[test]
#[ignore = "needs SILENE_YCBA, a directory filled by tools/ycba/fetch.py, and SILENE_YCBA_LIDO"]
fn yale_objects_hold_too() {
    check_ranges(published_by_yale());
    check_turtle(published_by_yale());
    check_words(published_by_yale());
    check_makers(published_by_yale());
}

fn check_ranges(records: Vec<Published>) {
    let schema = schema();
    assert_eq!((schema.above.len(), schema.properties.len()), (76, 309));
    let mut bulk = Vec::new();
    crm::write_ntriples(records.iter().cloned(), &site(), &mut bulk).unwrap();
    let all = triples(std::str::from_utf8(&bulk).unwrap());
    println!("{} triples", all.len());
    let found = breaches(&schema, &all);
    assert!(found.is_empty(), "{found:#?}");
    // One record at a time too: each describes all it names.
    for p in records {
        let found = breaches(&schema, &triples(&crm::ntriples(&p, &site())));
        assert!(found.is_empty(), "{:?} {found:#?}", p.record.kind);
    }
}

#[test]
fn the_check_finds_a_breach() {
    let wrong = format!(
        "<http://a/o> <{TYPE}> <{CRM}E22_Human-Made_Object> .
         <http://a/o> <{CRM}P14_carried_out_by> <http://a/p> ."
    );
    assert_eq!(breaches(&schema(), &triples(&wrong)).len(), 2);
}

fn check_turtle(records: Vec<Published>) {
    for p in records {
        let turtle = crm::turtle(&p, &site());
        let read: HashSet<_> = TurtleParser::new()
            .for_slice(&turtle)
            .map(|t| triple(t.unwrap_or_else(|e| panic!("{e}\n{turtle}"))))
            .collect();
        let lines: HashSet<_> = triples(&crm::ntriples(&p, &site())).into_iter().collect();
        assert_eq!(read, lines);
    }
}

/// An exhibition is no thing: it has no material, no size and no keeper.
const NOT_OF_AN_ACTIVITY: [&str; 6] = [
    "collections",
    "dimensions",
    "languages",
    "materials",
    "on_display",
    "techniques",
];

fn check_words(records: Vec<Published>) {
    let mut missing = BTreeSet::new();
    for p in records {
        let mut held = BTreeSet::new();
        for (s, _, o, _) in triples(&crm::ntriples(&p, &site())) {
            held.extend(split(&s));
            held.extend(split(&o.replace("T23:59:59Z", "")));
        }
        for (part, wanted) in words_by_part(&p.record) {
            if p.record.kind == Kind::Exhibition && NOT_OF_AN_ACTIVITY.contains(&&*part) {
                continue;
            }
            let lost = wanted.difference(&held);
            missing.extend(lost.map(|w| format!("{:?} {part} {w}", p.record.kind)));
        }
    }
    assert!(missing.is_empty(), "{missing:#?}");
}

fn check_makers(records: Vec<Published>) {
    for p in records {
        let all = triples(&crm::ntriples(&p, &site()));
        let label = "http://www.w3.org/2000/01/rdf-schema#label";
        let named = |node: &str| -> Vec<&str> {
            all.iter()
                .filter(|(s, p, _, _)| s == node && p == label)
                .map(|(_, _, o, _)| o.as_str())
                .collect()
        };
        let wanted: BTreeSet<_> = p
            .record
            .events
            .iter()
            .flat_map(|e| &e.participations)
            .filter(|p| p.attribution == Attribution::Direct && p.certainty.is_stated())
            .filter_map(|p| p.agent.first_name())
            .collect();
        for (_, property, agent, _) in &all {
            if property.ends_with("P14_carried_out_by") {
                let names = named(agent).join(" ");
                assert!(wanted.iter().any(|w| names.contains(w)), "{names}");
            }
        }
    }
}
