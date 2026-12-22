//! What the LIDO reader and writer promise, on real records.
#![allow(clippy::unwrap_used)]

#[path = "lido_samples/mod.rs"]
mod common;

use common::{Sample, publish, samples, samples_of, site, yale};
use silene_formats::{lido, vocab, xml::Element};
use silene_model::*;
use std::{collections::BTreeSet, ops::ControlFlow};

/// What the source holds, counted on its XML, against what the reader took.
#[derive(Debug, Default, PartialEq)]
struct Tally {
    materials: (usize, usize),
    dates: (usize, usize),
    images: (usize, usize),
    subjects: (usize, usize),
}

fn has(e: &Element, name: &str) -> bool {
    e.descendants(name).iter().any(|e| e.value().is_some())
}

fn tally(samples: &[Sample]) -> Tally {
    let mut t = Tally::default();
    for Sample { xml, read } in samples {
        let r = &read.record;
        if has(xml, "displayMaterialsTech") || has(xml, "termMaterialsTech") {
            t.materials.0 += 1;
            let noted = r.notes.iter().any(|n| n.kind == NoteKind::Materials);
            t.materials.1 +=
                usize::from(noted || !r.materials.is_empty() || !r.techniques.is_empty());
        }
        for e in xml.descendants("eventDate") {
            let year = |name| {
                let text = e.at(&["date", name])?.value()?;
                let year: i32 = match text.strip_prefix('-') {
                    Some(bc) => -bc.split('-').next()?.parse::<i32>().ok()? + 1,
                    None => text.split('-').next()?.parse().ok()?,
                };
                Some(year)
            };
            let wanted = (year("earliestDate"), year("latestDate"));
            if wanted == (None, None) {
                continue;
            }
            t.dates.0 += 1;
            let held = r
                .events
                .iter()
                .filter_map(|e| e.date.as_ref())
                .any(|d| (d.begin.map(|p| p.year), d.end.map(|p| p.year)) == wanted);
            // The date of a book about the object goes with its title.
            let cited = r.notes.iter().any(|n| {
                n.kind == NoteKind::Bibliography
                    && wanted
                        .0
                        .is_some_and(|y| n.text.value.contains(&y.to_string()))
            });
            t.dates.1 += usize::from(held || cited);
        }
        if has(xml, "linkResource") {
            t.images.0 += 1;
            t.images.1 += usize::from(
                r.media
                    .iter()
                    .any(|m| matches!(m.kind, MediaKind::Image | MediaKind::IiifManifest)),
            );
        }
        let subjects: usize = ["Concept", "Actor", "Place", "Date", "Event", "Object"]
            .iter()
            .flat_map(|k| xml.descendants(&format!("subject{k}")))
            .filter(|e| e.value().is_some())
            // Some records repeat a subject under two local codes ("Motiv",
            // "Emotion"), which are reported: it is one subject.
            .map(|e| {
                let named = ["term", "appellationValue", "displayDate", "displayObject"];
                let mut values: Vec<_> = named
                    .iter()
                    .flat_map(|n| e.descendants(n))
                    .map(Element::text)
                    .collect();
                let ids = e.descendants("conceptID").into_iter().map(Element::text);
                values.extend(ids.filter(|i| i.contains("://")));
                (e.name.clone(), values)
            })
            .collect::<BTreeSet<_>>()
            .len();
        t.subjects.0 += subjects;
        t.subjects.1 += r.subjects.len();
    }
    t
}

fn makers(samples: &[Sample]) -> Vec<(String, String)> {
    let mut out: Vec<_> = samples
        .iter()
        .flat_map(|s| {
            s.read.record.makers().map(|p| {
                (
                    s.read.record.id.clone(),
                    p.agent.first_name().unwrap().to_owned(),
                )
            })
        })
        .collect();
    out.dedup();
    out
}

#[test]
fn reads_what_the_records_hold() {
    let samples = samples();
    assert_eq!(samples.len(), 18);
    let t = tally(&samples);
    println!("{t:?}");
    for (what, (held, read)) in [
        ("materials", t.materials),
        ("dates", t.dates),
        ("images", t.images),
        ("subjects", t.subjects),
    ] {
        assert!(held > 0);
        assert_eq!(held, read, "{what}");
    }
    let makers = makers(&samples);
    // "fraglich" for the first, "by written note" for the second.
    assert!(makers.iter().all(|(_, m)| m != "Rodin, Auguste"));
    assert!(makers.iter().any(|(_, m)| m == "Roche, Odilon"));
}

#[test]
#[ignore = "needs SILENE_YCBA_LIDO"]
fn reads_what_the_yale_records_hold() {
    let yale = yale();
    let t = tally(&yale);
    println!("{t:?}");
    assert_eq!(t.materials.0, t.materials.1);
    assert_eq!(t.dates.0, t.dates.1);
    assert_eq!(t.images, (5, 5));
    assert_eq!(t.subjects.0, t.subjects.1);
    let makers = makers(&yale);
    println!("{makers:?}");
    for wrong in ["John Varley", "John Constable", "Thomas Phillips"] {
        assert!(makers.iter().all(|(_, m)| m != wrong), "{wrong}");
    }
    assert_eq!(makers.len(), 4);
    check_coverage(&yale);
    check_round_trip(yale.into_iter().map(|s| s.read));
}

#[test]
fn says_what_the_schema_says() {
    for (name, xml) in common::LIDO {
        println!("{name}: {:?}", lido::validate(xml));
    }
    let empty = r#"<l:lido xmlns:l="http://www.lido-schema.org"><l:x/></l:lido>"#;
    assert!(!lido::validate(empty).is_empty());
    assert!(!lido::validate("<a/>").is_empty());
    assert!(!lido::validate("<a").is_empty());
}

/// 500 objects, downloaded by `tools/ycba/fetch.py`.
#[test]
#[ignore = "needs SILENE_YCBA, a directory filled by tools/ycba/fetch.py"]
fn agrees_with_yale() {
    let dir = std::env::var("SILENE_YCBA").expect("SILENE_YCBA");
    let dir = std::path::Path::new(&dir);
    let pairs = common::yale::pairs(dir);
    let people = common::yale::json(&dir.join("people.json"));
    let (counts, differ) = common::yale::compare(&pairs, &people);
    println!(
        "{} objects\n{counts:#?}\n{}",
        pairs.len(),
        differ.join("\n")
    );
    let samples: Vec<_> = pairs.into_iter().map(|p| p.sample).collect();
    println!("{:?}", tally(&samples));
    if pairs_are_complete(samples.len()) {
        assert!(counts["makers, theirs found in ours"] >= 480);
        assert!(counts["materials, both"] >= 1004);
    }
    check_coverage(&samples);
    check_round_trip(samples.into_iter().map(|s| s.read));
}

fn pairs_are_complete(n: usize) -> bool {
    n == 500
}

/// Made up: what a museum's own export may hold and no visitor should see.
#[test]
fn what_is_for_the_staff_is_withheld() {
    const TERMS: &str = "http://terminology.lido-schema.org";
    let sheet = |code: &str| {
        format!(
            "<eventSet><event><eventType><conceptID>{TERMS}/{code}</conceptID></eventType>
            <eventDescriptionSet><descriptiveNoteValue>SECRET lux</descriptiveNoteValue>
            </eventDescriptionSet></event></eventSet>"
        )
    };
    let xml = format!(
        r#"<lido xmlns="http://www.lido-schema.org"><lidoRecID type="local">1</lidoRecID>
        <descriptiveMetadata><objectClassificationWrap><objectWorkTypeWrap><objectWorkType>
        <term>vase</term></objectWorkType></objectWorkTypeWrap></objectClassificationWrap>
        <objectIdentificationWrap><titleWrap><titleSet><appellationValue>Vase</appellationValue>
        </titleSet></titleWrap><repositoryWrap><repositorySet type="storage location">
        <repositoryLocation><namePlaceSet><appellationValue>SECRET shelf</appellationValue>
        </namePlaceSet></repositoryLocation></repositorySet></repositoryWrap>
        <objectDescriptionWrap>
        <objectDescriptionSet type="Insurance value"><descriptiveNoteValue>SECRET 1000 EUR
        </descriptiveNoteValue></objectDescriptionSet>
        <objectDescriptionSet type="Kaufpreis"><descriptiveNoteValue>SECRET 20 EUR
        </descriptiveNoteValue></objectDescriptionSet>
        <objectDescriptionSet type="Conditions de prêt"><descriptiveNoteValue>SECRET
        </descriptiveNoteValue></objectDescriptionSet>
        <objectDescriptionSet type="note"><descriptiveNoteValue>secret@museum.example
        </descriptiveNoteValue></objectDescriptionSet></objectDescriptionWrap>
        </objectIdentificationWrap><eventWrap>{}{}</eventWrap></descriptiveMetadata></lido>"#,
        sheet("lido00792"),
        sheet("lido00795"),
    );
    let read = samples_of(&xml).pop().unwrap().read;
    let kinds: Vec<_> = read.sensitive.iter().map(|s| s.kind).collect();
    use SensitiveKind::*;
    assert_eq!(
        kinds,
        [
            Storage, Insurance, Price, LoanTerms, Contact, LoanTerms, LoanTerms
        ]
    );
    let all = serde_json::to_string(&read).unwrap().to_lowercase();
    assert!(!all.contains("secret"), "{all}");
    assert!(
        !lido::write(&publish(read), &site())
            .to_lowercase()
            .contains("secret")
    );
}

/// A small generator, so that a failure is found again.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % below.max(1) as u64) as usize
    }
}

/// Damages a document: tags moved, cut or repeated, values replaced.
fn damage(xml: &str, dice: &mut Dice) -> String {
    const ODD: &[&str] = &[
        "",
        "0",
        "-0000",
        "99999999999999999999",
        "-1",
        "NaN",
        "1e400",
        "é",
        "\u{202e}",
        "?",
        "http://",
        "::",
        "300",
        "  ",
        "31-31-31",
        "&#0;",
        "&lt;",
        "]]>",
        "<",
        "nach ",
        " von",
    ];
    let mut parts: Vec<&str> = xml.split_inclusive('>').collect();
    for _ in 0..1 + dice.roll(8) {
        let (i, j) = (dice.roll(parts.len()), dice.roll(parts.len()));
        match dice.roll(5) {
            0 => drop(parts.remove(i)),
            1 => parts.swap(i, j),
            2 => parts.insert(i, parts[j]),
            3 => parts.truncate(i.max(1)),
            _ => {
                // The text or an attribute gives way to an odd value.
                let odd = ODD[dice.roll(ODD.len())];
                if let Some(at) = parts[i].find('<').filter(|at| *at > 0) {
                    parts[i] = &parts[i][at..];
                }
                parts.insert(i, odd);
            }
        }
    }
    parts.concat()
}

#[test]
fn damage_never_panics_nor_goes_out_invalid() {
    let mut dice = Dice(0x5113_2026);
    let mut read = 0;
    for (_, xml) in common::LIDO {
        for turn in 0..150 {
            let damaged = damage(xml, &mut dice);
            let _ = lido::read(damaged.as_bytes(), &mut |r| {
                read += 1;
                if !r.record.id.is_empty() {
                    let out = lido::write(&publish(r), &site());
                    assert_eq!(lido::validate(&out), [""; 0]);
                }
                ControlFlow::Continue(())
            });
            if turn % 10 == 0 {
                lido::validate(&damaged);
            }
        }
    }
    println!("{read} records read");
    assert!(read > 300);
}

#[test]
fn related_records_are_named_by_their_own_key() {
    let samples = samples();
    let wanted = "DE-MUS-048017/lido/18";
    let sample = samples.iter().find(|s| s.read.record.id == wanted).unwrap();
    let keys: Vec<_> = sample
        .read
        .record
        .relations
        .iter()
        .filter_map(|r| match r {
            Relation::Related { link, .. } => link.record_id.as_deref(),
            _ => None,
        })
        .collect();
    // The source says "DE-MUS-048017/object/19".
    assert!(keys.contains(&"DE-MUS-048017/lido/19"), "{keys:?}");
}

/// The words of every string and number of a value.
fn words(v: &serde_json::Value, out: &mut BTreeSet<String>) {
    match v {
        serde_json::Value::String(s) => out.extend(split(s)),
        serde_json::Value::Number(n) => {
            out.extend(split(&n.to_string()));
        }
        serde_json::Value::Array(a) => a.iter().for_each(|v| words(v, out)),
        serde_json::Value::Object(o) => o.values().for_each(|v| words(v, out)),
        _ => {}
    }
}

fn split(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.trim_start_matches('0').to_lowercase())
}

/// Read as a kind, a bound or a flag of the record, not as text: the place of
/// each and what became of it.
const INTERPRETED: &[(&str, &str)] = &[
    ("event/eventType/conceptID", "the kind of the event"),
    ("event/eventType/term", "the kind of the event"),
    ("recordWrap/recordType/conceptID", "the kind of the record"),
    ("recordWrap/recordType/term", "the kind of the record"),
    ("category/conceptID", "the kind of the record"),
    ("category/term", "the kind of the record"),
    ("resourceSet/resourceType/term", "the kind of the media"),
    (
        "relatedWorkSet/relatedWorkRelType/conceptID",
        "the relation",
    ),
    ("relatedWorkSet/relatedWorkRelType/term", "the relation"),
    (
        "recordInfoSet/recordMetadataDate",
        "the same instant, in ISO 8601",
    ),
    ("date/earliestDate", "a bound, tested by the tally"),
    ("date/latestDate", "a bound, tested by the tally"),
];

/// Attributes that qualify the value they stand on and were used to read it.
const QUALIFIERS: &[(&str, &str)] = &[
    ("ID", "type"),
    ("ID", "source"),
    ("ID", "pref"),
    ("appellationValue", "pref"),
    ("term", "pref"),
    ("term", "type"),
    ("actor", "type"),
    ("titleSet", "type"),
    ("repositorySet", "type"),
    ("classification", "type"),
    ("subject", "type"),
    ("termMaterialsTech", "type"),
    ("Date", "type"),
    ("Date", "label"),
    ("resourceRepresentation", "type"),
    ("resourceSource", "type"),
    ("legalBodyID", "type"),
    ("linkResource", "formatResource"),
    ("recordInfoLink", "formatResource"),
    ("resourceDescription", "type"),
    ("appellationValue", "label"),
];

/// Every text and every attribute of the source is in the record, reported,
/// or in one of the two lists above.
fn check_coverage(samples: &[Sample]) {
    let mut missing = BTreeSet::new();
    let mut checked = 0;
    for s in samples {
        let mut held = BTreeSet::new();
        words(&serde_json::to_value(&s.read.record).unwrap(), &mut held);
        let reported: BTreeSet<&str> = s
            .read
            .unread
            .iter()
            .map(|u| u.path.as_str())
            .chain(s.read.sensitive.iter().map(|s| s.path.as_str()))
            .collect();
        walk(&s.xml, "", &mut |e, path| {
            let above = path.match_indices('/').map(|(i, _)| &path[..i]);
            if above.chain([path]).any(|p| reported.contains(p)) {
                return;
            }
            let own: String = e
                .children
                .iter()
                .filter_map(|n| match n {
                    silene_formats::xml::Node::Text(t) => Some(t.as_str()),
                    _ => None,
                })
                .collect();
            if !own.trim().is_empty() {
                checked += 1;
                // "52.1500, -2.5000" is held as two numbers.
                let numbers: Result<Vec<f64>, _> = own
                    .split([',', ' '])
                    .filter(|p| !p.is_empty())
                    .map(str::parse)
                    .collect();
                let own = match numbers {
                    Ok(n) if own.contains('.') => n.iter().map(|n| format!("{n} ")).collect(),
                    _ => own,
                };
                let kept = split(&own).all(|w| held.contains(&w));
                let canonical = vocab::iri(e.attr("source"), own.trim())
                    .is_some_and(|i| split(&i).all(|w| held.contains(&w)));
                if !kept && !canonical && !INTERPRETED.iter().any(|(end, _)| path.ends_with(end)) {
                    missing.insert(format!("{path} = {own:.80}"));
                }
            }
            for a in &e.attrs {
                let technical = [
                    "lang",
                    "sortorder",
                    "encodinganalog",
                    "relatedencoding",
                    "mostNotableEvent",
                    "schemaLocation",
                    "srsName",
                    "id",
                ];
                if a.value.trim().is_empty()
                    || technical.contains(&a.name.as_str())
                    || (a.name == "addedSearchTerm" && a.value == "no")
                    || reported.contains(format!("{path}/@{}", a.name).as_str())
                {
                    continue;
                }
                checked += 1;
                let used = QUALIFIERS
                    .iter()
                    .any(|(end, name)| e.name.ends_with(end) && a.name == *name);
                if !used && !split(&a.value).all(|w| held.contains(&w)) {
                    missing.insert(format!("{path}/@{} = {}", a.name, a.value));
                }
            }
        });
    }
    println!("{checked} values checked");
    assert!(missing.is_empty(), "{missing:#?}");
}

fn walk(e: &Element, path: &str, each: &mut impl FnMut(&Element, &str)) {
    each(e, path);
    for c in e.elements() {
        let path = if path.is_empty() {
            c.name.clone()
        } else {
            format!("{path}/{}", c.name)
        };
        walk(c, &path, each);
    }
}

#[test]
fn nothing_is_lost_in_silence() {
    check_coverage(&samples());
}

fn compare(a: &serde_json::Value, b: &serde_json::Value, path: String, out: &mut Vec<String>) {
    use serde_json::Value::{Array, Null, Object};
    match (a, b) {
        (Object(x), Object(y)) => {
            for key in x.keys().chain(y.keys().filter(|k| !x.contains_key(*k))) {
                let (a, b) = (x.get(key), y.get(key));
                let path = format!("{path}/{key}");
                compare(a.unwrap_or(&Null), b.unwrap_or(&Null), path, out);
            }
        }
        (Array(x), Array(y)) if x.len() == y.len() => {
            for (i, (a, b)) in x.iter().zip(y).enumerate() {
                compare(a, b, format!("{path}/{i}"), out);
            }
        }
        _ if a == b => {}
        _ => out.push(format!("{path}: {a:.300} became {b:.300}")),
    }
}

/// Read, published with every field approved, written, read again.
fn check_round_trip(records: impl IntoIterator<Item = SourceRecord>) {
    for read in records {
        let published = publish(read);
        let xml = lido::wrap([lido::write(&published, &site())]);
        assert_eq!(lido::validate(&xml), [""; 0], "{}", published.record.id);
        let mut back = Vec::new();
        let summary = lido::read(xml.as_bytes(), &mut |r| {
            back.push(r);
            ControlFlow::Continue(())
        })
        .unwrap();
        assert_eq!((summary.read, summary.failed.len()), (1, 0));
        let want = serde_json::to_value(&*published.record).unwrap();
        let got = serde_json::to_value(&back[0].record).unwrap();
        let mut changed = Vec::new();
        compare(&want, &got, String::new(), &mut changed);
        assert!(changed.is_empty(), "{}: {changed:#?}", published.record.id);
        let unread: Vec<_> = back[0].unread.iter().map(|u| &u.path).collect();
        // The site that publishes signs its records.
        assert!(
            unread
                .iter()
                .all(|p| p.contains("recordSource") || p.ends_with("rightsResource")),
            "{unread:?}"
        );
    }
}

/// Made up: one of each thing a museum's record may hold.
fn everything() -> Record {
    let en = |v: &str| Text::with_lang(v, Some("en"));
    let term = |v: &str| Concept {
        labels: vec![en(v), Text::with_lang(format!("{v} fr"), Some("fr"))],
        ids: vec![format!("https://example.org/{}", v.replace(' ', "-"))],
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

#[test]
fn everything_the_model_holds_comes_back() {
    check_round_trip([SourceRecord {
        record: everything(),
        ..SourceRecord::default()
    }]);
}

#[test]
fn what_is_written_reads_back_the_same() {
    check_round_trip(samples().into_iter().map(|s| s.read));
}
