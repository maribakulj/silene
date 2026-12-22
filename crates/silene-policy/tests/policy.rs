#![allow(clippy::unwrap_used)]
use silene_model::*;
use silene_policy::*;

const TODAY: Context = Context {
    today: Point {
        year: 2026,
        month: Some(12),
        day: Some(22),
    },
};

/// A record where every part holds a value found nowhere else.
fn canary() -> SourceRecord {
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

fn with(fields: impl IntoIterator<Item = Field>) -> Policy {
    Policy {
        revision: 1,
        fields: fields.into_iter().collect(),
        ..Policy::default()
    }
}

fn published(policy: &Policy, source: SourceRecord) -> String {
    serde_json::to_string(&policy.apply(source, &TODAY).published().expect("published")).unwrap()
}

#[test]
fn nothing_approved_nothing_out() {
    let json = published(&with([]), canary());
    assert!(
        !json.contains("CANARY") && !json.contains("48.123456"),
        "{json}"
    );
}

#[test]
fn each_field_opens_only_itself() {
    // Approving everything but one field must hide what that field alone held.
    let all = || {
        Field::all()
            .into_iter()
            .chain([Field::Extra("Remarks".into())])
    };
    let everything = published(&with(all()), canary());
    let count = |json: &str| json.matches("CANARY").count();
    for field in all() {
        let without = published(&with(all().filter(|f| *f != field)), canary());
        if field == Field::Coordinates {
            assert!(everything.contains("48.123456") && !without.contains("48.123456"));
        } else {
            assert!(
                count(&without) < count(&everything),
                "{field:?} withholds nothing"
            );
        }
        let only = published(&with([field.clone()]), canary());
        assert!(
            field == Field::Coordinates || only.contains("CANARY"),
            "{field:?} opens nothing"
        );
    }
}

#[test]
fn some_values_never_leave() {
    let all = Field::all()
        .into_iter()
        .chain([Field::Extra("Remarks".into())]);
    let json = published(&with(all), canary());
    for never in [
        "note-Condition",
        "note-Internal",
        "local-path",
        "insurance",
        "unread",
    ] {
        assert!(!json.contains(&format!("CANARY-{never}")), "{never}");
    }
}

#[test]
fn donors_need_their_own_approval() {
    let json = published(
        &with(
            Field::all()
                .into_iter()
                .filter(|f| *f != Field::PreviousOwners),
        ),
        canary(),
    );
    assert!(!json.contains("donor"), "{json}");
    assert!(
        !json.contains("Acquisition-other"),
        "an unclear role in an acquisition may be the donor"
    );
    assert!(json.contains("Production-creator"));
}

#[test]
fn proposal_leaves_risks_out_in_every_trade() {
    for domain in [
        Domain::Library,
        Domain::Archive,
        Domain::Museum,
        Domain::Gallery,
        Domain::Photo,
        Domain::General,
    ] {
        let json = published(&Policy::proposed(domain), canary());
        for risky in ["donor", "Find-place", "extra", "48.123456", "person-shown"] {
            assert!(!json.contains(risky), "{domain:?} proposes {risky}");
        }
        assert!(json.contains("CANARY-title"));
    }
}

#[test]
fn visibility_closes_the_door() {
    let all = with(Field::all());
    let decide = |v, p: &Policy| {
        p.apply(
            SourceRecord {
                visibility: v,
                ..canary()
            },
            &TODAY,
        )
    };
    assert_eq!(
        decide(Visibility::Hidden("draft".into()), &all),
        Decision::Refuse(Refusal::Hidden)
    );
    assert_eq!(
        decide(Visibility::Unknown, &all),
        Decision::Refuse(Refusal::VisibilityUnknown)
    );
    let answered = Policy {
        unknown_visibility_is_public: true,
        ..all
    };
    assert!(decide(Visibility::Unknown, &answered).published().is_some());
    assert_eq!(
        decide(Visibility::Hidden("draft".into()), &answered),
        Decision::Refuse(Refusal::Hidden)
    );
    let mut patron = canary();
    patron.withhold(SensitiveKind::Patron, "borrower");
    assert_eq!(
        answered.apply(patron, &TODAY),
        Decision::Refuse(Refusal::Unsafe)
    );
}

#[test]
fn scope_and_exclusions() {
    let only = |name: &str| Policy {
        collections: Some([name.to_owned()].into()),
        ..with(Field::all())
    };
    assert!(
        only("canary-COLLECTION")
            .apply(canary(), &TODAY)
            .published()
            .is_some()
    );
    assert_eq!(
        only("Prints").apply(canary(), &TODAY),
        Decision::Refuse(Refusal::OutOfScope)
    );
    for selector in [
        Selector::Type,
        Selector::Collection,
        Selector::Extra {
            name: "Remarks".into(),
        },
    ] {
        let value = match selector {
            Selector::Type => "CANARY-type",
            Selector::Collection => "CANARY-collection",
            Selector::Extra { .. } => "CANARY-extra",
        };
        let rule = Exclusion {
            selector,
            values: vec![value.to_lowercase()],
        };
        let policy = Policy {
            exclusions: vec![rule],
            ..with(Field::all())
        };
        assert_eq!(
            policy.apply(canary(), &TODAY),
            Decision::Refuse(Refusal::OutOfScope)
        );
    }
}

#[test]
fn an_ended_licence_hides_the_picture_not_the_record() {
    let until = |expires| {
        let mut s = canary();
        s.record.rights = vec![Right {
            scope: RightScope::Image,
            expires: Some(expires),
            ..Default::default()
        }];
        published(&with(Field::all()), s)
    };
    assert!(!until(Point::year(2025)).contains("CANARY-image"));
    assert!(until(Point::year(2025)).contains("CANARY-title"));
    assert!(
        until(Point::year(2026)).contains("CANARY-image"),
        "the last year is still allowed"
    );
}

#[test]
fn withheld_names_hold_no_value() {
    let Decision::Publish { withheld, .. } = with([Field::Titles]).apply(canary(), &TODAY) else {
        panic!()
    };
    assert!(withheld.contains("previous_owners") && withheld.contains("extra:Remarks"));
    assert!(withheld.iter().all(|w| !w.contains("CANARY")));
}

#[test]
fn a_policy_is_configuration() {
    let policy = Policy {
        fields: [Field::Titles, Field::Extra("Remarks".into())].into(),
        ..Policy::proposed(Domain::Photo)
    };
    let json = serde_json::to_string(&policy).unwrap();
    assert_eq!(serde_json::from_str::<Policy>(&json).unwrap(), policy);
    assert!(serde_json::from_str::<Policy>(r#"{"fields":["everything"]}"#).is_err());
}
