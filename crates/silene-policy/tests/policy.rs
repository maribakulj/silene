#![allow(clippy::unwrap_used)]
mod canary;

use canary::canary;
use silene_model::*;
use silene_policy::*;

const TODAY: Context = Context {
    today: Point {
        year: 2026,
        month: Some(12),
        day: Some(22),
    },
};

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
fn a_buyer_who_does_not_hold_the_object_is_a_past_owner() {
    let museum = Agent {
        names: vec![Text::new("Museum of Somewhere")],
        ..Agent::default()
    };
    let buyer = Agent {
        names: vec![Text::new("CANARY private buyer")],
        ..Agent::default()
    };
    for kind in [EventKind::Acquisition, EventKind::Provenance] {
        let mut source = canary();
        source.record.holder = Some(museum.clone());
        source.record.events = vec![Event {
            participations: [&museum, &buyer]
                .map(|agent| Participation {
                    agent: agent.clone(),
                    role: Role::Acquirer,
                    ..Participation::default()
                })
                .into(),
            ..Event::new(kind)
        }];
        let json = |fields: &[Field]| published(&with(fields.to_vec()), source.clone());
        let method = json(&[Field::AcquisitionMethod, Field::Provenance]);
        assert!(!method.contains("private buyer"), "{kind:?}: {method}");
        assert_eq!(
            method.contains("Museum of Somewhere"),
            kind == EventKind::Acquisition,
            "{method}"
        );
        assert!(json(&[Field::PreviousOwners]).contains("private buyer"));
    }
}

/// `from_store` takes any text for a public record: only what the store wrote
/// may go through it.
#[test]
fn only_the_store_reads_a_public_record_back() {
    fn look(folder: &std::path::Path, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                look(&path, found);
            } else if path.extension().is_some_and(|e| e == "rs")
                && std::fs::read_to_string(&path)
                    .unwrap()
                    .contains("from_store")
            {
                found.push(path.display().to_string().replace('\\', "/"));
            }
        }
    }
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let (mut found, mut seen) = (Vec::new(), 0);
    for each in std::fs::read_dir(crates).unwrap() {
        for part in ["src", "examples", "benches"] {
            let folder = each.as_ref().unwrap().path().join(part);
            if folder.is_dir() {
                look(&folder, &mut found);
                seen += 1;
            }
        }
    }
    assert!(seen >= 7, "{seen}");
    assert!(found.iter().any(|p| p.contains("/silene-store/src/")));
    found.retain(|p| !p.contains("/silene-store/src/") && !p.contains("/silene-policy/src/"));
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn owners_can_be_named_without_the_rest_of_their_story() {
    let json = published(&with([Field::PreviousOwners]), canary());
    assert!(json.contains("Provenance-"), "{json}");
    assert!(!json.contains("Provenance-material"), "{json}");
    assert!(!json.contains("Provenance-place"), "{json}");
}

#[test]
fn a_place_that_was_only_a_point_goes_with_its_point() {
    let mut record = canary();
    record.record.event_mut(EventKind::Capture).places = vec![Place {
        coordinates: Some((48.5, -4.3)),
        ..Place::default()
    }];
    let all = |but: Field| with(Field::all().into_iter().filter(|f| *f != but));
    let places = |policy: Policy| {
        let shown = policy.apply(record.clone(), &TODAY).published();
        let mut events = shown.expect("published").events.clone();
        events.retain(|e| e.kind == EventKind::Capture);
        events.pop().map_or(0, |e| e.places.len())
    };
    assert_eq!(places(all(Field::Types)), 1);
    assert_eq!(places(all(Field::Coordinates)), 0);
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
        assert!(
            !Policy::proposed(domain).allows(&Field::Images),
            "whoever holds the rights says so"
        );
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
fn an_exclusion_holds_however_its_letters_are_written() {
    let policy = Policy {
        exclusions: vec![Exclusion {
            selector: Selector::Collection,
            values: vec!["Fonds réservé".to_owned()],
        }],
        ..with(Field::all())
    };
    for written in [
        "Fonds re\u{301}serve\u{301}",
        "FONDS  R\u{c9}SERV\u{c9}",
        "Fonds\u{a0}réservé",
    ] {
        let mut s = canary();
        s.record.collections = vec![Concept::label(written)];
        assert_eq!(
            policy.apply(s, &TODAY),
            Decision::Refuse(Refusal::OutOfScope),
            "{written}"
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

#[test]
fn validated_links_stand_beside_public_values_only() {
    let context = TODAY;
    let mut policy = with([Field::Titles, Field::Makers]);
    policy.unknown_visibility_is_public = true;
    let Decision::Publish { record, .. } = policy.apply(canary(), &context) else {
        panic!()
    };
    let link = |iri: &str| Match {
        iri: iri.to_owned(),
        ..Match::default()
    };
    let seen = std::cell::Cell::new(0);
    let record = record.matched(&|cited| {
        seen.set(seen.get() + 1);
        assert!(matches!(cited, Cited::Agent { .. }), "{cited:?}");
        vec![
            link("https://viaf.org/viaf/1"),
            link("javascript:alert(1)"),
            link("https://a b"),
            link(""),
        ]
    });
    assert!(seen.get() > 0);
    let agent = &record.events[0].participations[0].agent;
    assert_eq!(agent.matches, [link("https://viaf.org/viaf/1")]);
    // Each time all of them again: what is no longer validated goes.
    let record = record.matched(&|_| Vec::new());
    assert!(record.events[0].participations[0].agent.matches.is_empty());
}
