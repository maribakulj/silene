//! Our reading of the LIDO of the Yale Center for British Art against the
//! Linked Art it makes itself from the same catalogue.

use super::{Sample, samples_of};
use serde_json::Value;
use silene_formats::vocab::normalise;
use silene_model::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

pub struct Pair {
    pub tms: String,
    pub sample: Sample,
    pub theirs: Value,
}

/// What `tools/ycba/fetch.py` downloaded into `dir`.
pub fn pairs(dir: &Path) -> Vec<Pair> {
    let mut folders: Vec<_> = std::fs::read_dir(dir.join("pairs"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    folders.sort();
    folders
        .iter()
        .map(|p| Pair {
            tms: p.file_name().unwrap().to_string_lossy().into_owned(),
            sample: samples_of(&std::fs::read_to_string(p.join("lido.xml")).unwrap())
                .pop()
                .unwrap(),
            theirs: json(&p.join("la.json")),
        })
        .collect()
}

pub fn json(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

pub fn list<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v[key].as_array().map_or(&[], Vec::as_slice)
}

fn canon(uri: &str) -> String {
    uri.trim()
        .to_lowercase()
        .replace("https://", "http://")
        .replace("www.wikidata.org/wiki/", "www.wikidata.org/entity/")
        .trim_end_matches('/')
        .to_owned()
}

/// The keys of an agent of theirs: its address, those it lists, its name.
fn their_keys(agent: &Value, people: &Value) -> BTreeSet<String> {
    let id = agent["id"].as_str().unwrap_or_default();
    let label = agent["_label"].as_str().unwrap_or_default();
    // "John Doe, 1700–1750, British".
    let name = label
        .split(", ")
        .take_while(|p| !p.starts_with(|c: char| c.is_ascii_digit()))
        .take_while(|p| {
            !["ca.", "active", "born", "died", "fl."]
                .iter()
                .any(|w| p.starts_with(w))
        })
        .collect::<Vec<_>>()
        .join(", ");
    list(people, id)
        .iter()
        .filter_map(Value::as_str)
        .chain([id])
        .map(canon)
        .chain([format!("name:{}", normalise(&name))])
        .collect()
}

fn our_keys(agent: &Agent) -> BTreeSet<String> {
    let names = agent.names.iter();
    let ids = agent.ids.iter().map(|i| canon(i));
    ids.chain(names.map(|n| format!("name:{}", normalise(&n.value))))
        .collect()
}

fn ids<'a>(concepts: impl IntoIterator<Item = &'a Concept>) -> BTreeSet<String> {
    let ids = concepts.into_iter().flat_map(|c| &c.ids);
    ids.map(|i| canon(i)).collect()
}

/// The counts of the comparison, and the makers that differ, to read.
pub fn compare(pairs: &[Pair], people: &Value) -> (BTreeMap<&'static str, usize>, Vec<String>) {
    let mut n: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut differ = Vec::new();
    let mut add = |what, by: usize| *n.entry(what).or_default() += by;
    for pair in pairs {
        let theirs = &pair.theirs["object"];
        let ours = &pair.sample.read.record;
        let made = &theirs["produced_by"];
        let parts = list(made, "part");
        let primary: Vec<_> = parts
            .iter()
            .filter(|p| {
                list(p, "classified_as")
                    .iter()
                    .any(|c| c["_label"] == "Primary Artist")
            })
            .flat_map(|p| list(p, "carried_out_by"))
            .collect();
        let anyone: Vec<_> = parts
            .iter()
            .chain([made])
            .flat_map(|p| list(p, "carried_out_by"))
            .map(|a| their_keys(a, people))
            .collect();
        let their_makers: Vec<_> = match primary.is_empty() {
            true => list(made, "carried_out_by").iter().collect(),
            false => primary,
        };
        let our_makers: Vec<_> = ours.makers().map(|p| our_keys(&p.agent)).collect();
        add("makers, theirs", their_makers.len());
        add("makers, ours", our_makers.len());
        let keys: Vec<_> = their_makers.iter().map(|m| their_keys(m, people)).collect();
        for (maker, keys) in their_makers.iter().zip(&keys) {
            match our_makers.iter().any(|o| !o.is_disjoint(keys)) {
                true => add("makers, theirs found in ours", 1),
                false => differ.push(format!("{}: not ours: {}", pair.tms, maker["_label"])),
            }
        }
        for (maker, p) in our_makers.iter().zip(ours.makers()) {
            if keys.iter().all(|k| k.is_disjoint(maker)) {
                add("makers, ours not their primary artist", 1);
            }
            if anyone.iter().all(|k| k.is_disjoint(maker)) {
                add("makers, ours nowhere in their production", 1);
                differ.push(format!("{}: not theirs: {:?}", pair.tms, p.agent.names));
            }
        }
        for (what, both, their_key, our_ids) in [
            (
                "materials, theirs",
                "materials, both",
                "made_of",
                ids(&ours.materials),
            ),
            (
                "types, theirs",
                "types, both",
                "classified_as",
                ids(&ours.types),
            ),
        ] {
            let their_ids: BTreeSet<_> = list(theirs, their_key)
                .iter()
                .filter_map(|m| Some(canon(m["id"].as_str()?)))
                .collect();
            add(what, their_ids.len());
            add(both, their_ids.intersection(&our_ids).count());
        }
        add("materials, ours", ids(&ours.materials).len());
        let sizes = |values: Vec<f64>| -> Vec<i64> {
            values.iter().map(|v| (v * 1000.0).round() as i64).collect()
        };
        let mut held = sizes(ours.dimensions.iter().filter_map(|d| d.value).collect());
        for value in sizes(
            list(theirs, "dimension")
                .iter()
                .filter_map(|d| d["value"].as_f64())
                .collect(),
        ) {
            add("dimensions, theirs", 1);
            if let Some(i) = held.iter().position(|h| *h == value) {
                held.swap_remove(i);
                add("dimensions, both", 1);
            }
        }
    }
    (n, differ)
}
