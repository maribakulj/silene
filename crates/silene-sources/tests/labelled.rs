//! How good the proposals are, on real records that already carry the answer:
//! their identifiers are hidden, the authorities are asked, and what they give
//! is compared. Needs the network and LIDO files; the answers are kept beside
//! them, so that a second run asks nothing again.
//!
//! `SILENE_LABELLED=<dir of LIDO files> SILENE_SAMPLE=100 cargo test
//! --release -p silene-sources --test labelled -- --ignored --nocapture`
#![allow(clippy::unwrap_used)]

use silene_formats::lido;
use silene_model::{Cited, Domain, Point, SourceRecord};
use silene_policy::{Context, Decision, Policy};
use silene_sources::http::{Cancel, Network};
use silene_sources::reconcile::{
    Authority, Entry, Online, Reconciler, Show, Slot, Standing, Topic,
};
use silene_store::{Mode, Store};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

/// The addresses the sources gave, by term.
type Truth = HashMap<Topic, BTreeSet<String>>;

fn files(folder: &Path, out: &mut Vec<PathBuf>) {
    let mut found: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|f| f.unwrap().path())
        .collect();
    found.sort();
    for path in found {
        if path.is_dir() {
            files(&path, out);
        } else if path.extension().is_some_and(|e| e == "xml") {
            out.push(path);
        }
    }
}

fn hide(record: &mut SourceRecord, truth: &mut Truth) {
    record.record.cited(&mut |mut cited| {
        let ids = match &mut cited {
            Cited::Agent { agent, .. } => std::mem::take(&mut agent.ids),
            Cited::Place(place) => std::mem::take(&mut place.ids),
            Cited::Type(c) | Cited::Material(c) | Cited::Technique(c) | Cited::Subject(c) => {
                std::mem::take(&mut c.ids)
            }
        };
        let known = ids.iter().filter_map(|i| Authority::of(i)).map(|(_, i)| i);
        if let Some(topic) = Topic::of(&cited) {
            truth.entry(topic).or_default().extend(known);
        }
    });
}

/// Adds to what the sources gave what the authorities say is the same entry:
/// ULAN names no other, but Wikidata and VIAF name ULAN.
fn widen(store: &Store, truth: &mut Truth) {
    let mut named: HashMap<String, Vec<BTreeSet<String>>> = HashMap::new();
    let answers: Vec<(String, serde_json::Value)> = store.state_list("reconcile.answer").unwrap();
    for (_, answer) in answers {
        for entry in answer["entries"].as_array().unwrap() {
            let same = entry["same"].as_array().into_iter().flatten();
            let iris = same.chain([&entry["iri"]]).filter_map(|i| i.as_str());
            let iris: BTreeSet<String> = iris.map(str::to_owned).collect();
            for iri in &iris {
                named.entry(iri.clone()).or_default().push(iris.clone());
            }
        }
    }
    for given in truth.values_mut() {
        let more: Vec<_> = given
            .iter()
            .filter_map(|i| named.get(i))
            .flatten()
            .collect();
        given.extend(more.into_iter().flatten().cloned().collect::<Vec<_>>());
    }
}

/// `None` when the two sides share no authority.
fn right(entry: &Entry, truth: &BTreeSet<String>) -> Option<bool> {
    let of = |iri: &String| Authority::of(iri).map(|(a, _)| a);
    let mut said = None;
    for iri in entry.same.iter().chain([&entry.iri]) {
        if truth.contains(iri) {
            return Some(true);
        }
        if truth.iter().any(|t| of(t) == of(iri)) {
            said = Some(false);
        }
    }
    said
}

#[test]
#[ignore = "needs the network and labelled records"]
fn measure() {
    let folder = PathBuf::from(std::env::var("SILENE_LABELLED").expect("SILENE_LABELLED"));
    let sample = std::env::var("SILENE_SAMPLE").map_or(100, |n| n.parse().unwrap());
    let only = std::env::var("SILENE_ONLY").ok();
    let store = Store::open(folder.join("answers.db")).unwrap();
    let mut policy = Policy::proposed(Domain::Museum);
    policy.unknown_visibility_is_public = true;
    let context = Context {
        today: Point::parse_iso("2026-12-22").unwrap(),
    };
    let mut truth = Truth::new();
    let mut paths = Vec::new();
    files(&folder, &mut paths);
    let mut reading = store.begin("m", Mode::Full, 1).unwrap();
    for path in paths {
        let file = std::io::BufReader::new(std::fs::File::open(&path).unwrap());
        let mut keep = |mut record: SourceRecord| {
            hide(&mut record, &mut truth);
            if let Decision::Publish { record, .. } = policy.apply(record, &context) {
                reading.put(&record).unwrap();
            }
            std::ops::ControlFlow::Continue(())
        };
        let _ = lido::read(file, &mut keep);
    }
    println!("{} records", reading.commit(None, true).unwrap().records);

    let given = truth.clone();
    widen(&store, &mut truth);
    let links = Reconciler::new(store);
    links.allow(&Authority::ALL.into()).unwrap();
    let network = Network {
        timeout_s: 60,
        answer_s: 90,
        ..Network::default()
    };
    let online = Online {
        network: &network,
        cancel: &Cancel::default(),
        geonames: None,
        lang: "en",
        instead: None,
    };
    for slot in Slot::ALL {
        for authority in Authority::ALL {
            let wanted = only.as_ref().is_none_or(|o| o == authority.name());
            // No account; and it cuts the connections of the test machine.
            let away = matches!(authority, Authority::Geonames | Authority::Idref);
            if !wanted || away || !authority.answers(slot) {
                continue;
            }
            let list = links
                .list(slot, authority, Show::Undecided, 0, usize::MAX)
                .unwrap();
            let mut items: Vec<_> = list
                .items
                .into_iter()
                .filter(|i| {
                    given.get(&i.topic).is_some_and(|t| {
                        t.len() < 5
                            && t.iter().any(|iri| {
                                let of = Authority::of(iri).unwrap().0;
                                of == authority || (slot != Slot::Subject && of != Authority::Aat)
                            })
                    })
                })
                .collect();
            // Any order that is not that of the names.
            items.sort_by_key(|i| i.topic.key.chars().rev().collect::<String>());
            let mut counts: BTreeMap<&str, u32> = BTreeMap::new();
            for item in items.iter().take(sample) {
                let found = match item.proposal.clone() {
                    Some(found) => found,
                    None => match links.ask(&item.topic, authority, &online, false) {
                        Ok(found) => found,
                        Err(failure) => {
                            println!("{} {}: {failure:?}", authority.name(), item.label);
                            *counts.entry("failed").or_default() += 1;
                            continue;
                        }
                    },
                };
                let truth = &truth[&item.topic];
                let first = found.candidates.first();
                let said = first.and_then(|c| right(&c.entry, truth));
                let later = found
                    .candidates
                    .iter()
                    .skip(1)
                    .any(|c| right(&c.entry, truth) == Some(true));
                let lost = found
                    .excluded
                    .iter()
                    .any(|c| right(&c.entry, truth) == Some(true));
                let name = match (found.standing, said) {
                    (Standing::Strong, Some(true)) => "strong, right",
                    (Standing::Strong, Some(false)) => "strong, WRONG",
                    (Standing::Strong, None) => "strong, cannot tell",
                    (Standing::Nothing, _) if lost => "nothing, right one excluded",
                    (Standing::Nothing, _) => "nothing",
                    (_, Some(true)) => "to check, first is right",
                    _ if later => "to check, right one below",
                    (_, Some(false)) => "to check, wrong",
                    (_, None) => "to check, cannot tell",
                };
                *counts.entry(name).or_default() += 1;
                let odd = ["strong, WRONG", "nothing, right one excluded"].contains(&name);
                if odd || std::env::var("SILENE_ALL").is_ok() {
                    let detail = links.detail(&item.topic, authority).unwrap().unwrap();
                    let known = detail.known;
                    println!(
                        "- {name}: {} [{} {:?}-{:?} {:?} {:?}] {truth:?}\n    {:?}",
                        authority.name(),
                        item.label,
                        known.born,
                        known.died,
                        known.active,
                        known.within,
                        first.or(found.excluded.first()).map(|c| (
                            &c.entry.label,
                            &c.entry.iri,
                            &c.entry.same,
                            &c.reasons
                        ))
                    );
                }
            }
            println!(
                "{} {}: {} labelled, {counts:?}",
                slot.name(),
                authority.name(),
                items.len()
            );
        }
    }
}
