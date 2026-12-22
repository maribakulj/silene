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

/// Made up: one of each thing a museum's record may hold.
pub fn everything() -> Record {
    let en = |v: &str| Text::with_lang(v, Some("en"));
    let term = |v: &str| Concept {
        labels: vec![en(v), Text::with_lang(format!("{v} fr"), Some("fr"))],
        ids: vec![format!("https://example.org/{}", v.replace(' ', "-"))],
        ..Concept::default()
    };
    let link = |v: &str| Link {
        label: Some(en(v)),
        record_id: Some(format!("rec/{v}")),
        uri: Some(format!("https://example.org/{v}")),
    };
    let place = |v: &str| Place {
        names: vec![en(v)],
        ids: vec![format!("https://example.org/{v}")],
        coordinates: Some((48.25, -2.5)),
        ..Place::default()
    };
    let point = |y, m, d| Point::new(y, m, d);
    let kinds = [
        EventKind::Production,
        EventKind::Conception,
        EventKind::Publication,
        EventKind::Acquisition,
        EventKind::Provenance,
        EventKind::Find,
        EventKind::Modification,
        EventKind::Exhibition,
        EventKind::Capture,
        EventKind::Use,
        EventKind::Move,
        EventKind::Destruction,
        EventKind::Other,
    ];
    let later = |kind| matches!(kind, EventKind::Modification | EventKind::Use);
    let mut events: Vec<_> = kinds
        .iter()
        .flat_map(|&kind| {
            [None, Some(term("local word"))].map(|label| Event {
                kind,
                label,
                places: vec![place("Rennes")],
                // Those of the making are the object's.
                materials: later(kind).then(|| term("glue")).into_iter().collect(),
                techniques: later(kind).then(|| term("lining")).into_iter().collect(),
                cultures: vec![term("Breton")],
                descriptions: vec![en("As told.")],
                ..Event::default()
            })
        })
        .collect();
    let dates = [
        DateSpan::stated(None, point(-269, None, None), point(-250, None, None)),
        DateSpan::stated(None, point(0, None, None), point(1, None, None)),
        DateSpan::stated(Some(en("3 May 1810")), point(1810, Some(5), Some(3)), None),
        DateSpan::parse(Text::with_lang("vers 1850", Some("fr"))),
        DateSpan::parse(Text::with_lang("XIXe siècle", Some("fr"))),
        DateSpan::parse(en("in his youth")),
    ];
    events.extend(dates.into_iter().map(|date| Event {
        date: Some(date),
        ..Event::new(EventKind::Production)
    }));
    let who = |n: usize| Agent {
        names: vec![
            en(&format!("Doe, Jane {n}")),
            Text::new(format!("J. D. {n}")),
        ],
        kind: AgentKind::Person,
        ids: vec![format!("https://example.org/agent/{n}")],
        birth: Some(DateSpan::stated(
            None,
            point(1800, None, None),
            point(1800, None, None),
        )),
        death: Some(DateSpan::parse("vers 1870")),
        nationalities: vec![term("French")],
        ..Agent::default()
    };
    let mut making = Event::new(EventKind::Production);
    for (n, role) in [
        Role::Creator,
        Role::Photographer,
        Role::Contributor,
        Role::Publisher,
        Role::Printer,
        Role::Commissioner,
        Role::Curator,
        Role::PreviousOwner,
        Role::Acquirer,
        Role::Finder,
        Role::Restorer,
        Role::Organizer,
        Role::Other,
    ]
    .into_iter()
    .enumerate()
    {
        for (m, role_label) in [None, Some(term("local word"))].into_iter().enumerate() {
            making.participations.push(Participation {
                agent: who(2 * n + m),
                role,
                role_label,
                ..Participation::default()
            });
        }
    }
    let ties = [
        Attribution::Direct,
        Attribution::AttributedTo,
        Attribution::WorkshopOf,
        Attribution::CircleOf,
        Attribution::FollowerOf,
        Attribution::MannerOf,
        Attribution::After,
    ];
    for (n, attribution) in ties.into_iter().enumerate() {
        for (m, certainty) in [Certainty::Stated, Certainty::Uncertain]
            .into_iter()
            .enumerate()
        {
            for attribution_label in [None, Some(en("in local words"))] {
                if (attribution, certainty) == (Attribution::Direct, Certainty::Stated)
                    && attribution_label.is_some()
                {
                    continue;
                }
                making.participations.push(Participation {
                    agent: who(100 + 2 * n + m),
                    role: Role::Creator,
                    attribution,
                    attribution_label,
                    certainty,
                    extent: Some("the frame".into()),
                    ..Participation::default()
                });
            }
        }
    }
    making.participations.push(Participation {
        agent: who(200),
        role: Role::Creator,
        attribution: Attribution::FormerlyAttributedTo,
        certainty: Certainty::Superseded,
        ..Participation::default()
    });
    events.push(making);
    let notes = [
        // LIDO keeps inscriptions apart, before the rest.
        NoteKind::Inscription,
        NoteKind::Description,
        NoteKind::Abstract,
        NoteKind::Extent,
        NoteKind::Provenance,
        NoteKind::Exhibition,
        NoteKind::TableOfContents,
        NoteKind::Other,
        NoteKind::Bibliography,
    ];
    let notes = notes.into_iter().map(|kind| Note {
        kind,
        text: en(&format!("A note of the kind {kind:?}.")),
        label: (kind != NoteKind::Bibliography).then(|| "Heading".to_owned()),
    });
    let titles = [
        TitleKind::Preferred,
        TitleKind::Alternative,
        TitleKind::Former,
        TitleKind::Translated,
        TitleKind::Subtitle,
    ];
    let identifier = |kind, value: &str, source: Option<&str>| Identifier {
        kind,
        value: value.into(),
        source: source.map(str::to_owned),
    };
    let media = |kind, name: &str| Media {
        url: format!("https://example.org/{name}"),
        kind,
        mime: Some("image/jpeg".into()),
        label: Some(en("Front")),
        width: Some(800),
        height: Some(600),
    };
    let right = |scope| Right {
        scope,
        statement: Some(en("Some rights reserved")),
        uri: Some("https://creativecommons.org/licenses/by/4.0/".into()),
        holder: Some(Agent::named("The museum")),
        credit: Some(en("Photo: J. Doe")),
        expires: point(2090, None, None),
    };
    Record {
        id: "a/1".into(),
        domain: Domain::Museum,
        kind: Kind::HumanMadeObject,
        types: vec![term("painting"), term("panel")],
        titles: titles
            .map(|kind| Title {
                text: en(&format!("Title {kind:?}")),
                kind,
            })
            .into(),
        identifiers: vec![
            identifier(IdentifierKind::Ark, "ark:/12345/abc", None),
            identifier(IdentifierKind::Doi, "10.1234/abc", None),
            identifier(IdentifierKind::Inventory, "D 1908.3.1", Some("The museum")),
            identifier(IdentifierKind::CallNumber, "MS 12", None),
            identifier(IdentifierKind::Isbn, "978-2-0000-0000-2", None),
            identifier(IdentifierKind::Other, "Bartsch 12", Some("Bartsch")),
            identifier(IdentifierKind::Other, "77", None),
            identifier(IdentifierKind::Local, "obj-77", None),
        ],
        notes: notes.collect(),
        events,
        materials: vec![term("oil paint"), term("oak")],
        techniques: vec![term("oil painting")],
        dimensions: vec![
            Dimension {
                kind: Concept::label("height"),
                value: Some(12.5),
                unit: Some("cm".into()),
                part: Some("frame".into()),
                display: Some(en("12.5 cm")),
            },
            Dimension {
                display: Some(en("about the size of a hand")),
                ..Dimension::default()
            },
        ],
        subjects: [
            SubjectKind::Concept {
                concept: term("boat"),
            },
            SubjectKind::Agent { agent: who(300) },
            SubjectKind::Place {
                place: place("Brest"),
            },
            SubjectKind::Period {
                date: DateSpan::parse("1789"),
            },
            SubjectKind::Work { link: link("w") },
        ]
        .into_iter()
        .flat_map(|kind| {
            [true, false].map(|depicted| Subject {
                kind: kind.clone(),
                depicted,
            })
        })
        .collect(),
        languages: vec!["fr".into(), "la".into()],
        holder: Some(Agent {
            kind: AgentKind::Group,
            ids: vec!["https://example.org/museum".into()],
            ..Agent::named("The museum")
        }),
        collections: vec![term("Bequest of J. Doe")],
        on_display: Some(en("Room 12")),
        relations: vec![
            Relation::PartOf { link: link("a") },
            Relation::HasPart { link: link("b") },
            Relation::Reproduces { link: link("c") },
            Relation::ShownIn { link: link("d") },
            Relation::Shows { link: link("e") },
            Relation::Related {
                link: link("f"),
                label: Some(en("pendant")),
            },
        ],
        media: vec![
            media(MediaKind::Thumbnail, "t"),
            media(MediaKind::Image, "i"),
            media(MediaKind::IiifManifest, "manifest.json"),
            media(MediaKind::IiifImage, "iiif/1"),
            media(MediaKind::Audio, "a"),
            media(MediaKind::Video, "v"),
            media(MediaKind::Document, "d"),
        ],
        rights: vec![
            right(RightScope::Work),
            right(RightScope::Metadata),
            right(RightScope::Image),
        ],
        modified: Some("2026-12-22".into()),
        ..Record::default()
    }
}

/// Every record of the tests, as published, whatever its kind.
pub fn published() -> Vec<Published> {
    let mut out: Vec<_> = samples().into_iter().map(|s| publish(s.read)).collect();
    for kind in [
        Kind::HumanMadeObject,
        Kind::NaturalObject,
        Kind::Object,
        Kind::Publication,
        Kind::ArchivalUnit,
        Kind::Image,
        Kind::Audiovisual,
        Kind::Exhibition,
        Kind::Set,
    ] {
        let mut record = everything();
        record.kind = kind;
        out.push(publish(source(record.clone())));
        // The same known by what it says only.
        record.materials.clear();
        record.techniques.clear();
        record.domain = Domain::Photo;
        out.push(publish(source(record)));
        out.push(publish(source(Record {
            id: "bare".into(),
            kind,
            ..Record::default()
        })));
    }
    for p in &mut out {
        p.id = silene_formats::names::public_id(&p.source, &p.id);
    }
    out
}

/// The objects `tools/ycba/fetch.py` downloaded, and the five of the fixtures.
pub fn published_by_yale() -> Vec<Published> {
    let dir = std::env::var("SILENE_YCBA").expect("SILENE_YCBA");
    let pairs = yale::pairs(Path::new(&dir));
    let samples = pairs.into_iter().map(|p| p.sample).chain(self::yale());
    samples.map(|s| publish(s.read)).collect()
}

pub fn source(record: Record) -> SourceRecord {
    SourceRecord::new(record, Visibility::Unknown)
}

/// The words of every string and number of a value.
pub fn words(v: &serde_json::Value, out: &mut BTreeSet<String>) {
    match v {
        serde_json::Value::String(s) => out.extend(split(s)),
        serde_json::Value::Number(n) => out.extend(split(&n.to_string())),
        serde_json::Value::Array(a) => a.iter().for_each(|v| words(v, out)),
        serde_json::Value::Object(o) => o.values().for_each(|v| words(v, out)),
        _ => {}
    }
}

pub fn split(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.trim_start_matches('0').to_lowercase())
}

/// The words of a record by part, without the names of the model's own kinds.
pub fn words_by_part(record: &Record) -> Vec<(String, BTreeSet<String>)> {
    fn strip(v: &mut serde_json::Value) {
        const KINDS: [&str; 7] = [
            "kind",
            "type",
            "relation",
            "role",
            "attribution",
            "certainty",
            "scope",
        ];
        match v {
            serde_json::Value::Array(a) => a.iter_mut().for_each(strip),
            serde_json::Value::Object(o) => {
                o.retain(|k, v| !(v.is_string() && KINDS.contains(&k.as_str())));
                o.values_mut().for_each(strip);
            }
            _ => {}
        }
    }
    let mut record = serde_json::to_value(record).unwrap();
    record.as_object_mut().unwrap().remove("domain");
    strip(&mut record);
    let parts = record.as_object().unwrap().iter();
    parts
        .map(|(part, value)| {
            let mut out = BTreeSet::new();
            words(value, &mut out);
            (part.clone(), out)
        })
        .collect()
}

/// The same, once an institution validated links for whatever it cites: one
/// for each agent and place, two parts for each kind, material and technique.
pub fn matched() -> Vec<Published> {
    let link = |iri: &str, part| Match {
        iri: iri.to_owned(),
        label: Some("validated".to_owned()),
        part,
    };
    let of = |cited: &Cited<'_>| match cited {
        Cited::Agent { .. } => vec![link(MATCHED[0], false)],
        Cited::Place(_) => vec![link(MATCHED[1], false)],
        Cited::Subject(_) => vec![],
        _ => vec![link(MATCHED[2], true), link(MATCHED[3], true)],
    };
    published()
        .into_iter()
        .map(|p| Published {
            record: p.record.matched(&of),
            ..p
        })
        .collect()
}

pub const MATCHED: [&str; 4] = [
    "http://vocab.getty.edu/ulan/500000001",
    "https://sws.geonames.org/1/",
    "http://vocab.getty.edu/aat/300000001",
    "http://vocab.getty.edu/aat/300000002",
];
