//! MARC 21 bibliographic records.

use super::*;

/// Codes that only link or qualify other subfields.
const SILENT: &str = "012568w9";

/// Notes that keep their text as it is: tag, codes, kind, heading.
const NOTES: &[(&str, &str, NoteKind, Option<&str>)] = &[
    ("255", "abcdefg", NoteKind::Other, Some("Scale")),
    ("310", "ab", NoteKind::Other, Some("Frequency")),
    ("321", "ab", NoteKind::Other, Some("Former frequency")),
    ("362", "az", NoteKind::Other, Some("Dates of publication")),
    ("500", "a", NoteKind::Other, None),
    ("501", "a", NoteKind::Other, None),
    ("502", "abcdgo", NoteKind::Other, Some("Dissertation")),
    ("504", "ab", NoteKind::Bibliography, None),
    ("505", "agrt", NoteKind::TableOfContents, None),
    ("508", "a", NoteKind::Other, Some("Credits")),
    ("510", "abcux", NoteKind::Bibliography, None),
    ("511", "a", NoteKind::Other, Some("Performers")),
    ("515", "a", NoteKind::Other, None),
    ("516", "a", NoteKind::Other, None),
    (
        "518",
        "adop",
        NoteKind::Other,
        Some("Date and place of event"),
    ),
    ("521", "ab", NoteKind::Other, Some("Audience")),
    ("522", "a", NoteKind::Other, None),
    ("524", "a", NoteKind::Other, Some("Preferred citation")),
    ("525", "a", NoteKind::Other, None),
    ("530", "abcdu", NoteKind::Other, None),
    ("533", "abcdefmn", NoteKind::Other, Some("Reproduction")),
    (
        "534",
        "abcefklmnptxz",
        NoteKind::Other,
        Some("Original version"),
    ),
    ("538", "aiu", NoteKind::Other, None),
    ("545", "abu", NoteKind::Other, Some("Biography or history")),
    ("546", "ab", NoteKind::Other, Some("Language")),
    ("547", "a", NoteKind::Other, None),
    ("550", "a", NoteKind::Other, None),
    ("555", "abcdu", NoteKind::Other, Some("Finding aid")),
    ("563", "au", NoteKind::Other, Some("Binding")),
    ("580", "a", NoteKind::Other, None),
    ("581", "az", NoteKind::Bibliography, None),
    ("585", "a", NoteKind::Exhibition, None),
    ("586", "a", NoteKind::Other, Some("Awards")),
];

pub(super) fn fill(raw: &Raw, draft: &mut Draft) {
    let (en, fr, kind) = match (raw.leader(6), raw.leader(7)) {
        ('a', 'b' | 'i' | 's') => ("Periodical", "Périodique", Kind::Publication),
        ('a', _) => ("Book", "Livre", Kind::Publication),
        ('t', _) => ("Manuscript", "Manuscrit", Kind::Publication),
        ('c' | 'd', _) => ("Notated music", "Partition", Kind::Publication),
        ('e' | 'f', _) => ("Map", "Carte", Kind::Publication),
        ('g', _) => (
            "Projected image or video",
            "Image animée ou projetée",
            Kind::Audiovisual,
        ),
        ('i' | 'j', _) => (
            "Sound recording",
            "Enregistrement sonore",
            Kind::Audiovisual,
        ),
        ('k', _) => ("Still image", "Image fixe", Kind::Image),
        ('m', _) => ("Digital resource", "Ressource numérique", Kind::Publication),
        ('o', _) => ("Kit", "Ensemble multisupport", Kind::Object),
        ('p', _) => ("Mixed materials", "Documents d'archives", Kind::Set),
        ('r', _) => ("Object", "Objet", Kind::Object),
        _ => ("Document", "Document", Kind::Publication),
    };
    describe(raw, draft, en, fr, kind);
    let unpublished = matches!(raw.leader(6), 't' | 'd' | 'f' | 'k' | 'r' | 'p');
    if let Some(source) = raw.control("003")
        && let Some(local) = draft.out.record.identifiers.first_mut()
    {
        local.source = Some(source.to_owned());
    }
    for field in &raw.fields {
        one(field, draft);
    }
    dates(raw, unpublished, draft);
    if draft.out.record.languages.is_empty()
        && let Some(code) = raw.control_at("008", 35, 38)
    {
        draft.language(&code);
    }
    draft.report(raw, SILENT, |tag| match tag.as_bytes() {
        [b'9', ..] | [_, b'9', _] => "local field, never read: it may hold staff or patron data",
        [b'0', ..] | [b'3', b'3', _] => "cataloguing code",
        [b'8', b'8', b'0'] => "another script",
        [b'8', ..] => "holdings or cataloguing data",
        _ => "no place for it in the record",
    });
}

fn one(f: &Field, draft: &mut Draft) {
    match f.tag.as_str() {
        "010" => {
            if let Some(n) = f.one('a') {
                draft.number(IdentifierKind::Other, n, Some("LCCN"));
            }
        }
        "020" => {
            for v in f.all("a") {
                draft.isbn(v);
            }
        }
        "022" => {
            for v in f.all("a") {
                draft.issn(v);
            }
        }
        "024" => {
            let scheme = f.one('2').map(str::to_owned);
            for v in f.all("a") {
                let mut id = ids::identify(v, IdentifierKind::Other);
                if id.kind == IdentifierKind::Other {
                    id.source = scheme.clone();
                }
                draft.identifier(id);
            }
        }
        "028" => {
            for v in f.all("a") {
                draft.number(IdentifierKind::Other, v, f.one('b').or(Some("publisher")));
            }
        }
        "035" => {
            for v in f.all("a") {
                let (source, value) = v
                    .strip_prefix('(')
                    .and_then(|v| v.split_once(')'))
                    .map_or((None, v), |(s, v)| (Some(s), v));
                draft.number(IdentifierKind::Other, value, source);
            }
        }
        "041" => {
            for v in f.all("ad") {
                draft.language(v);
            }
        }
        "100" | "700" => agent(f, AgentKind::Person, "abc", draft),
        "110" | "710" => agent(f, AgentKind::Group, "abndc", draft),
        "111" | "711" => agent(f, AgentKind::Group, "andceq", draft),
        "720" => agent(f, AgentKind::Unknown, "a", draft),
        "130" | "240" => {
            draft.title(TitleKind::Alternative, f.join("adfgklmnoprs", " "));
        }
        "210" | "222" => draft.title(TitleKind::Alternative, f.join("ab", " ")),
        "242" => draft.title(TitleKind::Translated, f.join("abnp", " ")),
        "245" => title(f, draft),
        "246" => draft.title(TitleKind::Alternative, f.join("abnp", " ")),
        "247" => draft.title(TitleKind::Former, f.join("abnp", " ")),
        "730" | "740" => {
            if let Some(title) = f.join("adfgklmnoprst", " ") {
                let link = Link {
                    label: Some(Text::new(clean(&title))),
                    ..Link::default()
                };
                draft.out.record.relations.push(match f.ind[1] {
                    '2' => Relation::HasPart { link },
                    _ => Relation::Related { link, label: None },
                });
            }
        }
        "880" => {
            if f.subs
                .iter()
                .any(|(c, v)| *c == '6' && v.starts_with("245"))
            {
                draft.title(TitleKind::Alternative, f.join("abnp", " "));
                f.one('c');
            }
        }
        "250" => {
            let statement = f.join("ab", " ").map(|t| Text::new(clean(&t)));
            let edition = draft.out.record.edition.get_or_insert_default();
            edition.statement = edition.statement.take().or(statement);
        }
        "260" | "264" => imprint(f, draft),
        "300" => {
            draft.note(NoteKind::Extent, None, f.join("abcefg3", " "));
        }
        "340" => {
            for v in f.all("a") {
                draft.out.record.materials.push(Concept::label(clean(v)));
            }
        }
        "351" => {
            if let Some(t) = f.join("abc", " ") {
                let archival = draft.out.record.archival.get_or_insert_default();
                archival.arrangement.push(Text::new(t));
            }
        }
        "440" | "490" => {
            if let Some(t) = f.join("anpvx", " ") {
                let edition = draft.out.record.edition.get_or_insert_default();
                edition.series.push(Text::new(clean(&t)));
            }
        }
        "506" => draft.note(NoteKind::Other, Some("Access"), f.join("abcdefgu", " ")),
        "520" => {
            // 3 marks an abstract; the rest are summaries, reviews, scopes.
            let kind = if f.ind[0] == '3' {
                NoteKind::Abstract
            } else {
                NoteKind::Description
            };
            draft.note(kind, None, f.join("ab", " "));
        }
        "540" | "542" => {
            if let Some(t) = f.join("abcdfgn", " ") {
                draft.out.record.rights.push(Right {
                    scope: RightScope::Work,
                    statement: Some(Text::new(t)),
                    uri: f.one('u').filter(|u| ids::is_web(u)).map(str::to_owned),
                    ..Right::default()
                });
            }
        }
        "541" => acquisition(f, draft),
        "561" => {
            let text = f.join("au", " ");
            if f.ind[0] == '1' {
                draft.note(NoteKind::Provenance, None, text);
            } else {
                draft.out.withhold(SensitiveKind::Other, "561");
            }
        }
        "583" => {
            f.all("abcdefhijklnouxz");
            draft.out.withhold(SensitiveKind::Other, "583");
        }
        "600" | "610" | "611" | "630" | "650" | "651" | "653" | "648" | "656" | "662" => {
            subject(f, draft);
        }
        "655" => {
            if let Some(t) = f.join("avxyz", " -- ") {
                draft.out.record.types.push(Concept {
                    labels: vec![Text::new(clean(&t))],
                    ids: authorities(f),
                    ..Concept::default()
                });
            }
        }
        "773" => linked(f, draft, |link| Relation::PartOf { link }),
        "774" => linked(f, draft, |link| Relation::HasPart { link }),
        "765" | "767" | "770" | "772" | "775" | "776" | "777" | "780" | "785" | "786" | "787" => {
            let label = f.one('i').map(|t| Text::new(clean(t))).or_else(|| {
                let word = match f.tag.as_str() {
                    "765" => "Original language",
                    "767" => "Translation",
                    "775" => "Other edition",
                    "776" => "Other format",
                    "780" => "Preceding",
                    "785" => "Succeeding",
                    _ => return None,
                };
                Some(Text::with_lang(word, Some("en")))
            });
            linked(f, draft, |link| Relation::Related {
                link,
                label: label.clone(),
            });
        }
        "852" => {
            for private in ['x', 'p', 'e'] {
                if f.one(private).is_some() {
                    let path = format!("852${private}");
                    draft.out.withhold(SensitiveKind::Other, path);
                }
            }
            let holder = f.one('a').map(str::to_owned);
            f.all("bc");
            if let Some(number) = f.join("khijm", " ") {
                draft.number(IdentifierKind::CallNumber, &number, holder.as_deref());
            }
            draft.note(NoteKind::Other, None, f.join("z", " "));
        }
        "856" => {
            let label = f.one('y').or(f.one('3')).or(f.one('z')).map(str::to_owned);
            f.all("q");
            for url in f.all("u") {
                draft.link(url, label.clone());
            }
        }
        tag => {
            if let Some((_, codes, kind, label)) = NOTES.iter().find(|n| n.0 == tag) {
                draft.note(*kind, *label, f.join(codes, " "));
            }
        }
    }
}

fn title(f: &Field, draft: &mut Draft) {
    let main = f.join("anpfgks", " ");
    // "Title = Parallel title : rest"
    let parallel = f.one('a').is_some_and(|a| a.ends_with('='));
    draft.title(TitleKind::Preferred, main);
    let kind = if parallel {
        TitleKind::Translated
    } else {
        TitleKind::Subtitle
    };
    draft.title(kind, f.join("b", " "));
    draft.note(
        NoteKind::Other,
        Some("Statement of responsibility"),
        f.join("c", " "),
    );
    if let Some(form) = f.one('h') {
        let form = form.trim_matches(['[', ']', ' ', '/', ':', '=', ';', '.']);
        draft.out.record.types.push(Concept::label(form));
    }
}

fn authorities(f: &Field) -> Vec<String> {
    let mut ids: Vec<String> = f
        .with_codes("01")
        .into_iter()
        .filter_map(|(_, v)| ids::authority(v).or_else(|| ids::loc_authority(v)))
        .collect();
    ids.dedup();
    ids
}

fn agent_of(f: &Field, kind: AgentKind, codes: &str) -> Option<Agent> {
    let mut name = String::new();
    for (code, part) in f.with_codes(codes) {
        let part = clean(part);
        if !name.is_empty() {
            name.push_str(match (kind, code) {
                (AgentKind::Person, 'c') => ", ",
                (AgentKind::Group, 'b') => ". ",
                _ => " ",
            });
        }
        name.push_str(&part);
    }
    if name.is_empty() {
        return None;
    }
    // 100 with a first indicator 3 is a family.
    let kind = if kind == AgentKind::Person && f.ind[0] == '3' {
        AgentKind::Group
    } else {
        kind
    };
    let (birth, death) = match kind {
        AgentKind::Person => f.one('d').map(life).unwrap_or_default(),
        _ => (None, None),
    };
    let mut names = vec![Text::new(name)];
    if kind == AgentKind::Person
        && let Some(full) = f.one('q')
    {
        names.push(Text::new(clean(full.trim_matches(['(', ')', ' ', ',']))));
    }
    Some(Agent {
        names,
        kind,
        ids: authorities(f),
        birth,
        death,
        nationalities: Vec::new(),
        ..Agent::default()
    })
}

fn agent(f: &Field, kind: AgentKind, codes: &str, draft: &mut Draft) {
    let Some(agent) = agent_of(f, kind, codes) else {
        return;
    };
    // A name with a title names a work: contained, adapted, related.
    if let Some(title) = f.join("tkmoprs", " ") {
        let label = format!(
            "{}. {}",
            agent.first_name().unwrap_or_default(),
            clean(&title)
        );
        let link = Link {
            label: Some(Text::new(label)),
            uri: f.all("0").into_iter().find_map(ids::authority),
            ..Link::default()
        };
        let contained = f.tag.starts_with('7') && f.ind[1] == '2';
        draft.out.record.relations.push(if contained {
            Relation::HasPart { link }
        } else {
            Relation::Related {
                link,
                label: f.one('i').map(|t| Text::new(clean(t))),
            }
        });
        if f.tag.starts_with('7') {
            return;
        }
    }
    let meeting = f.tag.ends_with("11");
    let mut roles: Vec<(Role, Option<Concept>, Attribution, Certainty)> = Vec::new();
    // Conferences write the role in $j: $e is there a part of the name.
    for word in f.all(if meeting { "j" } else { "e" }) {
        let word = clean(word);
        if let Some((label, certainty)) = doubtful(&word) {
            let label = Some(label);
            roles.push((Role::Creator, label, Attribution::AttributedTo, certainty));
            continue;
        }
        let role = role_of_term(&word).unwrap_or(Role::Other);
        roles.push((
            role,
            Some(Concept::label(word)),
            Attribution::Direct,
            Certainty::Stated,
        ));
    }
    let written = !roles.is_empty();
    for code in f.all("4") {
        let code = code.rsplit('/').next().unwrap_or(code);
        let (role, label, attribution, certainty) = match (doubtful(code), role_of_code(code)) {
            (Some((label, certainty)), _) => {
                (Role::Creator, label, Attribution::AttributedTo, certainty)
            }
            (None, Some((role, label))) => (role, label, Attribution::Direct, Certainty::Stated),
            (None, None) => {
                draft
                    .out
                    .not_read(code_place(&f.tag, code), "unknown role code");
                continue;
            }
        };
        // The word and the code usually say the same thing twice.
        if !roles
            .iter()
            .any(|r| written && (r.0, r.2) == (role, attribution))
        {
            roles.push((role, Some(label), attribution, certainty));
        }
    }
    if roles.is_empty() {
        let role = if f.tag.starts_with('1') {
            Role::Creator
        } else {
            Role::Contributor
        };
        roles.push((role, None, Attribution::Direct, Certainty::Stated));
    }
    for (role, role_label, attribution, certainty) in roles {
        draft.agent(Participation {
            agent: agent.clone(),
            role,
            role_label,
            attribution,
            certainty,
            ..Participation::default()
        });
    }
}

fn imprint(f: &Field, draft: &mut Draft) {
    let (event, role) = match (f.tag.as_str(), f.ind[1]) {
        ("264", '0') => (EventKind::Production, Role::Creator),
        ("264", '2') => (EventKind::Publication, Role::Publisher),
        ("264", '3') => (EventKind::Publication, Role::Printer),
        ("264", '4') => {
            f.all("ab");
            if let Some(date) = f.one('c') {
                draft.out.record.rights.push(Right {
                    scope: RightScope::Work,
                    statement: Some(Text::new(clean(date))),
                    ..Right::default()
                });
            }
            return;
        }
        _ => (EventKind::Publication, Role::Publisher),
    };
    // Dates are read once, with the coded ones.
    f.all("cg");
    for (code, value) in f.with_codes("abef") {
        let value = clean(value);
        if is_nobody(&value) {
            continue;
        }
        let place = |draft: &mut Draft| {
            let places = &mut draft.out.record.event_mut(event).places;
            let place = Place::named(value.clone());
            if !places.contains(&place) {
                places.push(place);
            }
        };
        match code {
            'a' if role != Role::Printer => place(draft),
            // The printer's town is not where the book was published.
            'a' | 'e' => {}
            _ => {
                let role = if code == 'f' { Role::Printer } else { role };
                // 264 0 names who issued an unpublished thing: not its author.
                let role = if role == Role::Creator {
                    Role::Other
                } else {
                    role
                };
                draft
                    .out
                    .record
                    .event_mut(event)
                    .participations
                    .push(Participation {
                        agent: Agent::named(value),
                        role,
                        ..Participation::default()
                    });
            }
        }
    }
}

fn dates(raw: &Raw, unpublished: bool, draft: &mut Draft) {
    let part = |from, to| raw.control_at("008", from, to).unwrap_or_default();
    let (first, second) = (part(7, 11), part(11, 15));
    let coded = match raw.control_at("008", 6, 7).as_deref() {
        Some("s" | "e" | "t" | "p" | "r") => Coded::new(&first, None, false),
        Some("m" | "d" | "i" | "k") => Coded::new(&first, Some(&second), second == "9999"),
        Some("c" | "u") => Coded::new(&first, None, true),
        Some("q") => Coded::new(&first, Some(&second), false).map(Coded::doubtful),
        _ => None,
    };
    let written = |tag: &'static str, ind: &'static str| {
        raw.all(tag)
            .filter(|f| ind.is_empty() || ind.contains(f.ind[1]))
            .find_map(|f| f.one('c').or_else(|| f.one('g')))
    };
    if let Some(text) = written("264", "1").or_else(|| written("260", "")) {
        draft.date(EventKind::Publication, Some(text), coded);
    } else if let Some(text) = written("264", "0") {
        draft.date(EventKind::Production, Some(text), coded);
    } else if unpublished {
        draft.date(EventKind::Production, None, coded);
    } else {
        draft.date(EventKind::Publication, None, coded);
    }
}

/// How the library got its copy. The first indicator says who may know.
fn acquisition(f: &Field, draft: &mut Draft) {
    let held = f.all("abcdefhno");
    if held.is_empty() {
        return;
    }
    if f.one('h').is_some() {
        draft.out.withhold(SensitiveKind::Price, "541$h");
    }
    if f.one('b').is_some() {
        draft.out.withhold(SensitiveKind::Contact, "541$b");
    }
    if f.ind[0] != '1' {
        draft.out.withhold(SensitiveKind::Other, "541");
        return;
    }
    let mut event = Event::new(EventKind::Acquisition);
    event.label = f.one('c').map(|v| Concept::label(clean(v)));
    event.date = f.one('d').map(|v| DateSpan::parse(clean(v).as_str()));
    event.participations = f
        .one('a')
        .map(|v| Participation {
            agent: Agent::named(clean(v)),
            role: Role::PreviousOwner,
            ..Participation::default()
        })
        .into_iter()
        .collect();
    draft.out.record.events.push(event);
}

fn subject(f: &Field, draft: &mut Draft) {
    let whole = |codes: &str| f.join(codes, " -- ").map(|t| clean(&t));
    let concept = |label: String, ids: Vec<String>| SubjectKind::Concept {
        concept: Concept {
            labels: vec![Text::new(label)],
            ids,
            ..Concept::default()
        },
    };
    let divided = f.subs.iter().any(|(c, _)| "vxyz".contains(*c));
    let main = match f.tag.as_str() {
        "600" | "610" | "611" => {
            let (kind, codes) = match f.tag.as_str() {
                "600" => (AgentKind::Person, "abc"),
                "610" => (AgentKind::Group, "abndc"),
                _ => (AgentKind::Group, "andceq"),
            };
            let Some(mut agent) = agent_of(f, kind, codes) else {
                return;
            };
            let name = agent.first_name().unwrap_or_default().to_owned();
            if let Some(title) = f.join("tklmoprs", " ") {
                SubjectKind::Work {
                    link: Link {
                        label: Some(Text::new(format!("{name}. {}", clean(&title)))),
                        uri: agent.ids.pop(),
                        ..Link::default()
                    },
                }
            } else {
                if divided {
                    // The authority describes the divided heading.
                    agent.ids.clear();
                    let parts = f.all("vxyz").join(" -- ");
                    let label = format!("{name} -- {}", clean(&parts));
                    draft.subject(concept(label, authorities(f)));
                }
                SubjectKind::Agent { agent }
            }
        }
        "630" => {
            let Some(label) = whole("adfgklmnoprstvxyz") else {
                return;
            };
            SubjectKind::Work {
                link: Link {
                    label: Some(Text::new(label)),
                    uri: authorities(f).pop(),
                    ..Link::default()
                },
            }
        }
        "648" => match f.one('a') {
            Some(a) if !divided => {
                let date = DateSpan::parse(clean(a).as_str());
                if date.has_bounds() {
                    SubjectKind::Period { date }
                } else {
                    concept(clean(a), authorities(f))
                }
            }
            _ => match whole("avxyz") {
                Some(label) => concept(label, authorities(f)),
                None => return,
            },
        },
        "651" => {
            let Some(name) = f.one('a').map(clean) else {
                return;
            };
            let mut ids = authorities(f);
            if divided && let Some(label) = whole("avxyz") {
                draft.subject(concept(label, std::mem::take(&mut ids)));
            }
            SubjectKind::Place {
                place: Place {
                    names: vec![Text::new(name)],
                    ids,
                    coordinates: None,
                    ..Place::default()
                },
            }
        }
        "662" => match whole("abcdfgh") {
            Some(name) => SubjectKind::Place {
                place: Place {
                    ids: authorities(f),
                    ..Place::named(name)
                },
            },
            None => return,
        },
        "653" => {
            for v in f.all("a") {
                draft.subject(concept(clean(v), Vec::new()));
            }
            return;
        }
        _ => match whole("abcdvxyz") {
            Some(label) => concept(label, authorities(f)),
            None => return,
        },
    };
    draft.subject(main);
}

fn linked(f: &Field, draft: &mut Draft, relation: impl Fn(Link) -> Relation) {
    let label = f
        .join("ast", ". ")
        .map(|t| match f.one('g') {
            Some(where_) => format!("{} {where_}", clean(&t)),
            None => clean(&t),
        })
        .map(Text::new);
    f.all("bdkmnoxz");
    // A bare control number is one of this catalogue; "(DE-101)…" is not.
    let record_id = f
        .all("w")
        .into_iter()
        .find(|w| !w.starts_with('('))
        .map(str::to_owned);
    if label.is_some() || record_id.is_some() {
        draft.out.record.relations.push(relation(Link {
            label,
            record_id,
            uri: None,
        }));
    }
}
