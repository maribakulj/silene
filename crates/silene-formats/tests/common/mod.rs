#![allow(dead_code, clippy::unwrap_used)]
pub mod yale;

use silene_formats::{lido, xml::Element};
use silene_model::*;
use silene_policy::{Context, Field, Policy, Published};
use std::{collections::BTreeSet, ops::ControlFlow, path::Path};

pub const LIDO: [(&str, &str); 4] = [
    (
        "hessen",
        include_str!("../fixtures/lido/museum-digital-hessen-lido.xml"),
    ),
    (
        "westfalen",
        include_str!("../fixtures/lido/museum-digital-westfalen-lido.xml"),
    ),
    (
        "graphics",
        include_str!("../fixtures/lido/staedel-oai-lido-graphics.xml"),
    ),
    (
        "sample",
        include_str!("../fixtures/lido/staedel-oai-lido-sample.xml"),
    ),
];

pub struct Sample {
    pub xml: Element,
    pub read: SourceRecord,
}

pub fn samples_of(xml: &str) -> Vec<Sample> {
    let mut out = Vec::new();
    silene_formats::xml::read_elements(
        xml.as_bytes(),
        |_, n| n == "lido",
        |xml| {
            let read = lido::from_xml(&xml).unwrap();
            out.push(Sample { xml, read });
            ControlFlow::Continue(())
        },
    )
    .unwrap();
    out
}

/// The 18 records in the repository.
pub fn samples() -> Vec<Sample> {
    LIDO.iter().flat_map(|(_, xml)| samples_of(xml)).collect()
}

/// The five records of the Yale Center for British Art, which its terms keep
/// out of this repository: `SILENE_YCBA_LIDO` is the path of a copy.
pub fn yale() -> Vec<Sample> {
    let path = std::env::var("SILENE_YCBA_LIDO").expect("SILENE_YCBA_LIDO");
    samples_of(&std::fs::read_to_string(Path::new(&path)).unwrap())
}

/// Everything a policy can let out.
pub fn publish(read: SourceRecord) -> Published {
    let names = read.record.extra.keys().cloned().map(Field::Extra);
    let policy = Policy {
        fields: Field::all()
            .into_iter()
            .chain(names)
            .collect::<BTreeSet<_>>(),
        unknown_visibility_is_public: true,
        ..Policy::default()
    };
    let today = Point::new(2026, Some(12), Some(22)).unwrap();
    let id = read.record.id.clone();
    Published {
        id,
        source: "test".into(),
        record: policy.apply(read, &Context { today }).published().unwrap(),
        updated: "2026-12-22T00:00:00Z".into(),
    }
}

pub fn site() -> silene_formats::Site {
    silene_formats::Site {
        base_url: "https://silene.example".into(),
        name: "Musée d'essai".into(),
    }
}
