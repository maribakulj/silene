//! Shared with the tests of the server: what is withheld must be nowhere.

use silene_model::*;

/// A record where every part holds a value found nowhere else.
pub fn canary() -> SourceRecord {
    let t = |v: &str| Text::new(format!("CANARY-{v}"));
    let c = |v: &str| Concept::label(format!("CANARY-{v}"));
    let who = |v: &str, role| Participation {
        agent: Agent::named(format!("CANARY-{v}")),
        role,
        ..Default::default()
    };
    let place = |v: &str| Place {
        coordinates: Some((48.123_456, 2.654_321)),
        ..Place::named(format!("CANARY-{v}"))
    };
    let link = |v: &str| Link {
        label: Some(t(v)),
        ..Default::default()
    };
    let every_event = [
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
    let events = every_event
        .into_iter()
        .map(|kind| {
            let k = format!("{kind:?}");
            Event {
                kind,
                label: Some(c(&format!("{k}-label"))),
                participations: vec![
                    who(&format!("{k}-creator"), Role::Creator),
                    who(&format!("{k}-donor"), Role::PreviousOwner),
                    who(&format!("{k}-other"), Role::Other),
                    who(&format!("{k}-publisher"), Role::Publisher),
                ],
                date: Some(DateSpan::parse(t(&format!("{k}-date")))),
                places: vec![place(&format!("{k}-place"))],
                materials: vec![c(&format!("{k}-material"))],
                techniques: vec![c(&format!("{k}-technique"))],
                cultures: vec![c(&format!("{k}-culture"))],
                descriptions: vec![t(&format!("{k}-text"))],
            }
        })
        .collect();
    let notes = [
        NoteKind::Description,
        NoteKind::Abstract,
        NoteKind::Extent,
        NoteKind::Materials,
        NoteKind::Inscription,
        NoteKind::Provenance,
        NoteKind::Exhibition,
        NoteKind::Bibliography,
        NoteKind::TableOfContents,
        NoteKind::Condition,
        NoteKind::Internal,
        NoteKind::Other,
    ]
    .map(|kind| Note {
        kind,
        text: t(&format!("note-{kind:?}")),
        label: None,
    });
    let subject = |kind| Subject {
        kind,
        depicted: true,
    };
    let record = Record {
        id: "1".into(),
        domain: Domain::Museum,
        kind: Kind::HumanMadeObject,
        types: vec![c("type")],
        titles: vec![Title {
            text: t("title"),
            kind: TitleKind::Preferred,
        }],
        identifiers: vec![Identifier {
            value: "CANARY-inventory".into(),
            ..Default::default()
        }],
        notes: notes.to_vec(),
        events,
        materials: vec![c("material")],
        techniques: vec![c("technique")],
        dimensions: vec![Dimension {
            kind: c("dimension"),
            ..Default::default()
        }],
        subjects: vec![
            subject(SubjectKind::Concept {
                concept: c("subject"),
            }),
            subject(SubjectKind::Agent {
                agent: Agent::named("CANARY-person-shown"),
            }),
            subject(SubjectKind::Place {
                place: place("place-shown"),
            }),
            subject(SubjectKind::Work {
                link: link("work-shown"),
            }),
        ],
        languages: vec!["CANARY-lang".into()],
        holder: Some(Agent::named("CANARY-holder")),
        collections: vec![c("collection")],
        on_display: Some(t("room")),
        relations: vec![
            Relation::PartOf {
                link: link("parent"),
            },
            Relation::ShownIn {
                link: link("shown-in"),
            },
        ],
        media: vec![
            Media {
                url: "https://example.org/CANARY-image".into(),
                ..Default::default()
            },
            Media {
                url: "/CANARY-local-path".into(),
                kind: MediaKind::LocalFile,
                ..Default::default()
            },
            Media {
                url: "https://example.org/CANARY-page".into(),
                kind: MediaKind::Page,
                ..Default::default()
            },
        ],
        rights: vec![Right {
            statement: Some(t("right")),
            ..Default::default()
        }],
        edition: Some(Edition {
            statement: Some(t("edition")),
            series: vec![],
        }),
        archival: Some(Archival {
            level: Some("CANARY-level".into()),
            history: vec![t("history")],
            arrangement: vec![t("arrangement")],
            access: vec![t("access")],
            ancestors: vec![link("ancestor")],
        }),
        extra: [("Remarks".to_owned(), vec![t("extra")])].into(),
        modified: Some("CANARY-modified".into()),
    };
    let mut source = SourceRecord::new(record, Visibility::Public);
    source.withhold(SensitiveKind::Insurance, "CANARY-insurance");
    source.not_read("CANARY-unread", "no place for it");
    source
}
