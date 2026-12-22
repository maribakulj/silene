//! UNIMARC bibliographic records.

use super::*;

const SILENT: &str = "23456789";

const NOTES: &[(&str, &str, NoteKind, Option<&str>)] = &[
    ("206", "abcdefg", NoteKind::Other, Some("Échelle")),
    ("207", "az", NoteKind::Other, Some("Numérotation")),
    ("208", "ad", NoteKind::Other, None),
    ("230", "a", NoteKind::Other, None),
    ("300", "a", NoteKind::Other, None),
    ("301", "a", NoteKind::Other, None),
    ("302", "a", NoteKind::Other, None),
    ("303", "a", NoteKind::Other, None),
    ("304", "a", NoteKind::Other, None),
    ("305", "a", NoteKind::Other, None),
    ("306", "a", NoteKind::Other, None),
    ("307", "a", NoteKind::Other, None),
    ("308", "a", NoteKind::Other, None),
    ("309", "a", NoteKind::Other, None),
    ("311", "a", NoteKind::Other, None),
    ("312", "a", NoteKind::Other, None),
    ("313", "a", NoteKind::Other, None),
    ("314", "a", NoteKind::Other, None),
    ("315", "a", NoteKind::Other, None),
    ("316", "a", NoteKind::Other, None),
    ("317", "a", NoteKind::Provenance, None),
    ("320", "a", NoteKind::Bibliography, None),
    ("321", "abx", NoteKind::Bibliography, None),
    ("322", "a", NoteKind::Other, Some("Générique")),
    ("323", "a", NoteKind::Other, Some("Interprètes")),
    ("324", "a", NoteKind::Other, None),
    ("325", "a", NoteKind::Other, Some("Reproduction")),
    ("326", "ab", NoteKind::Other, Some("Périodicité")),
    ("327", "abcdefghi", NoteKind::TableOfContents, None),
    ("328", "abcdet", NoteKind::Other, Some("Thèse")),
    ("330", "a", NoteKind::Abstract, None),
    ("331", "a", NoteKind::Bibliography, None),
    ("333", "a", NoteKind::Other, Some("Public")),
    ("334", "abcd", NoteKind::Other, Some("Récompense")),
    ("336", "a", NoteKind::Other, None),
    ("337", "a", NoteKind::Other, None),
];

/// Which register the `$3` numbers of a record belong to, when the record's
/// own address says whose it is.
#[derive(Clone, Copy, PartialEq)]
enum Register {
    Bnf,
    Sudoc,
    Unknown,
}

pub(super) fn fill(raw: &Raw, draft: &mut Draft) {
    let (en, fr, kind) = match (raw.leader(6), raw.leader(7)) {
        ('a', 's') => ("Periodical", "Périodique", Kind::Publication),
        ('a', _) => ("Book", "Livre", Kind::Publication),
        ('b', _) => ("Manuscript", "Manuscrit", Kind::Publication),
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
        ('l', _) => ("Digital resource", "Ressource numérique", Kind::Publication),
        ('m', _) => ("Kit", "Ensemble multisupport", Kind::Object),
        ('r', _) => ("Object", "Objet", Kind::Object),
        _ => ("Document", "Document", Kind::Publication),
    };
    describe(raw, draft, en, fr, kind);
    let address = raw.control("003").unwrap_or_default();
    let register = if address.contains("catalogue.bnf.fr/ark:/12148/") {
        Register::Bnf
    } else if address.contains("sudoc.fr/") {
        Register::Sudoc
    } else {
        Register::Unknown
    };
    if ids::is_web(address) {
        if let Some(ark) = ids::ark(address) {
            draft.number(IdentifierKind::Ark, ark, None);
        }
        draft.out.record.media.push(Media {
            url: address.to_owned(),
            kind: MediaKind::Page,
            ..Media::default()
        });
    } else if !address.is_empty()
        && let Some(local) = draft.out.record.identifiers.first_mut()
    {
        local.source = Some(address.to_owned());
    }
    for field in &raw.fields {
        one(field, register, draft);
    }
    dates(
        raw,
        matches!(raw.leader(6), 'b' | 'd' | 'f' | 'k' | 'r'),
        draft,
    );
    draft.report(raw, SILENT, |tag| match tag.as_bytes() {
        [b'9', ..] | [_, b'9', _] => "local field, never read: it may hold staff or patron data",
        [b'0' | b'1', ..] => "cataloguing code",
        [b'8', ..] => "holdings or cataloguing data",
        [b'6', ..] => "classification",
        _ => "no place for it in the record",
    });
}

fn one(f: &Field, register: Register, draft: &mut Draft) {
    match f.tag.as_str() {
        "010" => f.all("a").into_iter().for_each(|v| draft.isbn(v)),
        "011" => f.all("a").into_iter().for_each(|v| draft.issn(v)),
        "013" => numbers(f, "ISMN", draft),
        "016" => numbers(f, "ISRC", draft),
        "020" => numbers(f, "national bibliography", draft),
        "073" => {
            // The bar code of a book is its ISBN.
            for v in f.all("a") {
                match ids::isbn(v) {
                    Some(isbn) => draft.number(IdentifierKind::Isbn, &isbn, None),
                    None => draft.number(IdentifierKind::Other, v, Some("EAN")),
                }
            }
        }
        "071" => {
            let source = f.one('b').unwrap_or("publisher").to_owned();
            numbers(f, &source, draft);
        }
        "017" => {
            let scheme = f.one('2').unwrap_or("other").to_owned();
            for v in f.all("a") {
                let mut id = ids::identify(v, IdentifierKind::Other);
                if id.kind == IdentifierKind::Other {
                    id.source = Some(scheme.clone());
                }
                draft.identifier(id);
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
        "100" => {
            f.one('a');
        }
        "101" => f.all("a").into_iter().for_each(|v| draft.language(v)),
        "200" => {
            // $h and $i number and name a part of the title before them.
            let mut titles: Vec<(TitleKind, String)> = Vec::new();
            for (code, v) in f.with_codes("acdehi") {
                let kind = match code {
                    'a' if titles.is_empty() => TitleKind::Preferred,
                    'a' | 'c' => TitleKind::Alternative,
                    'd' => TitleKind::Translated,
                    'e' => TitleKind::Subtitle,
                    _ => {
                        if let Some((_, title)) = titles.last_mut() {
                            title.push_str(". ");
                            title.push_str(v);
                            continue;
                        }
                        TitleKind::Preferred
                    }
                };
                titles.push((kind, v.to_owned()));
            }
            for (kind, title) in titles {
                draft.title(kind, Some(title));
            }
            if let Some(form) = f.one('b') {
                let form = form.trim_matches(['[', ']', ' ']);
                draft.out.record.types.push(Concept::label(form));
            }
            draft.note(
                NoteKind::Other,
                Some("Mention de responsabilité"),
                f.join("fg", " ; "),
            );
        }
        "205" => {
            let statement = f.join("abdfg", ", ").map(Text::new);
            let edition = draft.out.record.edition.get_or_insert_default();
            edition.statement = edition.statement.take().or(statement);
        }
        "210" | "214" => imprint(f, draft),
        "215" => {
            let mut text = String::new();
            for (code, v) in f.with_codes("acde") {
                text.push_str(match code {
                    _ if text.is_empty() => "",
                    'a' => ", ",
                    'c' => " : ",
                    'd' => " ; ",
                    _ => " + ",
                });
                text.push_str(v);
            }
            draft.note(NoteKind::Extent, None, Some(text).filter(|t| !t.is_empty()));
        }
        "225" => {
            if let Some(t) = f.join("aehiv", ". ") {
                let edition = draft.out.record.edition.get_or_insert_default();
                edition.series.push(Text::new(t));
            }
            f.all("dfx");
        }
        "310" => draft.note(NoteKind::Other, Some("Disponibilité"), f.join("a", " ")),
        "318" => {
            f.all("abcdefhijklnopru");
            draft.out.withhold(SensitiveKind::Other, "318");
        }
        "345" => {
            f.all("abcdu");
            draft.out.withhold(SensitiveKind::Other, "345");
        }
        "830" => {
            f.all("a");
            draft.out.withhold(SensitiveKind::Other, "830");
        }
        "371" => {
            if let Some(t) = f.join("abcd", " ") {
                draft.out.record.rights.push(Right {
                    scope: RightScope::Work,
                    statement: Some(Text::new(t)),
                    ..Right::default()
                });
            }
        }
        "410" | "411" => {
            // The series is transcribed in 225; this links its record.
            f.all("abcdefghijklmnopqrstuvwxyz0123456789");
        }
        "461" | "462" | "463" => linked(f, draft, |link| Relation::PartOf { link }),
        "464" => linked(f, draft, |link| Relation::HasPart { link }),
        tag if tag.starts_with('4') => {
            let label = match tag {
                "430" | "431" | "432" | "433" | "434" | "435" | "436" => Some("Suite de"),
                "440" | "441" | "442" | "443" | "444" | "445" | "446" | "447" | "448" => {
                    Some("Devient")
                }
                "451" | "452" => Some("Autre édition"),
                "453" => Some("Traduit sous le titre"),
                "454" => Some("Traduction de"),
                "455" => Some("Reproduction de"),
                "456" => Some("Reproduit sous le titre"),
                _ => None,
            }
            .map(|l| Text::with_lang(l, Some("fr")));
            linked(f, draft, |link| Relation::Related {
                link,
                label: label.clone(),
            });
        }
        "500" | "501" | "503" => {
            draft.title(TitleKind::Alternative, f.join("abehiklmnqrsu", ". "));
        }
        "510" | "541" => draft.title(TitleKind::Translated, f.join("aehi", ". ")),
        "520" => draft.title(TitleKind::Former, f.join("aehi", ". ")),
        "512" | "513" | "514" | "515" | "516" | "517" | "518" | "530" | "531" | "532" | "540" => {
            draft.title(TitleKind::Alternative, f.join("abehi", ". "));
        }
        "600" | "601" | "602" | "604" | "605" | "606" | "607" | "610" | "616" => {
            subject(f, register, draft);
        }
        "608" => {
            if let Some(t) = f.join("axyz", " -- ") {
                draft.out.record.types.push(Concept::label(t));
            }
        }
        "700" | "701" | "702" => agent(f, AgentKind::Person, register, draft),
        "710" | "711" | "712" | "720" | "721" | "722" => {
            agent(f, AgentKind::Group, register, draft);
        }
        "730" => agent(f, AgentKind::Unknown, register, draft),
        "852" => {
            for private in ['x', 'p', 'e'] {
                if f.one(private).is_some() {
                    let path = format!("852${private}");
                    draft.out.withhold(SensitiveKind::Other, path);
                }
            }
            let holder = f.one('a').map(str::to_owned);
            f.all("bc");
            if let Some(number) = f.join("khijlm", " ") {
                draft.number(IdentifierKind::CallNumber, &number, holder.as_deref());
            }
        }
        // The holdings of French union catalogues, which name the library by
        // its ISIL or RCR number. Elsewhere 930 is a local field, left alone.
        "930" if matches!(register, Register::Bnf | Register::Sudoc) => {
            let holder = f
                .one('5')
                .and_then(|v| v.split(':').next())
                .map(str::to_owned);
            for v in f.all("a") {
                draft.number(IdentifierKind::CallNumber, v, holder.as_deref());
            }
        }
        "856" | "859" => {
            let label = f.one('2').or(f.one('z')).map(str::to_owned);
            f.all("bdq");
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

fn numbers(f: &Field, source: &str, draft: &mut Draft) {
    for v in f.all("a") {
        draft.number(IdentifierKind::Other, v, Some(source));
    }
}

/// The first `$3` is the heading's own authority; the next ones are those of
/// its subdivisions. `$o` holds an ISNI at the BnF.
fn authority(f: &Field, register: Register) -> Vec<String> {
    let own = f.one('3').and_then(|value| match register {
        Register::Bnf => bnf_ark(value),
        Register::Sudoc if is_ppn(value) => Some(format!("https://www.idref.fr/{value}")),
        _ => None,
    });
    let isni = f.all("o").into_iter().filter_map(|value| {
        let number: String = value
            .strip_prefix("ISNI")?
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect();
        (number.len() == 16).then(|| format!("https://isni.org/isni/{number}"))
    });
    own.into_iter().chain(isni).collect()
}

fn is_ppn(value: &str) -> bool {
    value.len() == 9 && value.bytes().all(|b| b.is_ascii_digit() || b == b'X')
}

/// The BnF gives its authorities an ARK made of their number and a control
/// character: the NOID check digit, reckoned on the name without the "12148".
pub(super) fn bnf_ark(number: &str) -> Option<String> {
    const ALPHABET: &str = "0123456789bcdfghjkmnpqrstvwxz";
    if number.len() != 8 || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let name = format!("cb{number}");
    let sum: usize = name
        .chars()
        .enumerate()
        .map(|(i, c)| (i + 1) * ALPHABET.find(c).unwrap_or(0))
        .sum();
    let check = ALPHABET.chars().nth(sum % ALPHABET.len())?;
    Some(format!("http://data.bnf.fr/ark:/12148/{name}{check}"))
}

fn agent_of(f: &Field, kind: AgentKind, register: Register) -> Option<Agent> {
    let mut name = String::new();
    let mut first = true;
    let codes = if kind == AgentKind::Group {
        "abcd"
    } else {
        "abdc"
    };
    for (code, part) in f.with_codes(codes) {
        // A second $a in a subject heading would start another name.
        if code == 'a' && !first {
            break;
        }
        first = false;
        if !name.is_empty() {
            name.push_str(match (kind, code) {
                (AgentKind::Group, 'b') => ". ",
                (_, 'd') => " ",
                _ => ", ",
            });
        }
        name.push_str(part);
    }
    if name.is_empty() {
        return None;
    }
    f.all("g");
    let (birth, death) = match kind {
        AgentKind::Person => f.one('f').map(life).unwrap_or_default(),
        _ => {
            f.all("ef");
            (None, None)
        }
    };
    Some(Agent {
        names: vec![Text::new(name)],
        kind,
        ids: authority(f, register),
        birth,
        death,
        nationalities: Vec::new(),
        ..Agent::default()
    })
}

fn agent(f: &Field, kind: AgentKind, register: Register, draft: &mut Draft) {
    let Some(agent) = agent_of(f, kind, register) else {
        return;
    };
    let codes = f.all("4");
    let mut roles: Vec<(Role, Option<Concept>, Attribution)> = Vec::new();
    for code in &codes {
        match (*code, role_of_code(code)) {
            // "Auteur prétendu", "attribué".
            ("330", _) => roles.push((
                Role::Creator,
                Some(Concept::label("auteur prétendu")),
                Attribution::AttributedTo,
            )),
            (_, Some((role, label))) => roles.push((role, Some(label), Attribution::Direct)),
            (_, None) => draft
                .out
                .not_read(code_place(&f.tag, code), "unknown role code"),
        }
    }
    if roles.is_empty() {
        // A code nobody knows is no reason to make an author.
        let role = match f.tag.as_bytes() {
            _ if !codes.is_empty() => Role::Other,
            [.., b'0' | b'1'] if f.tag != "730" => Role::Creator,
            _ => Role::Contributor,
        };
        roles.push((role, None, Attribution::Direct));
    }
    for (role, role_label, attribution) in roles {
        draft.agent(Participation {
            agent: agent.clone(),
            role,
            role_label,
            attribution,
            ..Participation::default()
        });
    }
}

fn imprint(f: &Field, draft: &mut Draft) {
    let (event, role) = match (f.tag.as_str(), f.ind[1]) {
        ("214", '1') => (EventKind::Production, Role::Other),
        ("214", '3') => (EventKind::Publication, Role::Printer),
        ("214", '4') => {
            f.all("ac");
            if let Some(date) = f.one('d') {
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
    // Dates are read once, with the coded ones. $b, $f: postal addresses.
    f.all("bdefhrs");
    for (code, value) in f.with_codes("acg") {
        let value = clean(value);
        if is_nobody(&value) {
            continue;
        }
        let target = draft.out.record.event_mut(event);
        match code {
            'a' if role != Role::Printer => {
                let place = Place::named(value);
                if !target.places.contains(&place) {
                    target.places.push(place);
                }
            }
            'a' => {}
            _ => target.participations.push(Participation {
                agent: Agent::named(value),
                role: if code == 'g' { Role::Printer } else { role },
                ..Participation::default()
            }),
        }
    }
}

fn dates(raw: &Raw, unpublished: bool, draft: &mut Draft) {
    let general: Vec<char> = raw
        .all("100")
        .find_map(|f| f.subs.iter().find(|(c, _)| *c == 'a'))
        .map(|(_, v)| v.chars().collect())
        .unwrap_or_default();
    let part = |from: usize, to: usize| -> String {
        general.get(from..to).unwrap_or_default().iter().collect()
    };
    let (first, second) = (part(9, 13), part(13, 17));
    let coded = match general.get(8) {
        Some('d' | 'e' | 'h' | 'i' | 'j' | 'k') => Coded::new(&first, None, false),
        Some('a' | 'c') => Coded::new(&first, None, true),
        Some('b' | 'g') => Coded::new(&first, Some(&second), second == "9999"),
        Some('f') => Coded::new(&first, Some(&second), false).map(Coded::doubtful),
        _ => None,
    };
    let written = |tag: &'static str, ind: &'static str| {
        raw.all(tag)
            .filter(|f| ind.is_empty() || ind.contains(f.ind[1]))
            .find_map(|f| f.one('d').or_else(|| f.one('h')))
    };
    if let Some(text) = written("214", "0 #").or_else(|| written("210", "")) {
        draft.date(EventKind::Publication, Some(text), coded);
    } else if let Some(text) = written("214", "1") {
        draft.date(EventKind::Production, Some(text), coded);
    } else if unpublished {
        draft.date(EventKind::Production, None, coded);
    } else {
        draft.date(EventKind::Publication, None, coded);
    }
}

fn subject(f: &Field, register: Register, draft: &mut Draft) {
    let concept = |label: String, ids: Vec<String>| SubjectKind::Concept {
        concept: Concept {
            labels: vec![Text::new(label)],
            ids,
            ..Concept::default()
        },
    };
    let divided = f.subs.iter().any(|(c, _)| "xyz".contains(*c));
    let main = match f.tag.as_str() {
        "600" | "601" | "602" => {
            let kind = if f.tag == "600" {
                AgentKind::Person
            } else {
                AgentKind::Group
            };
            let Some(mut agent) = agent_of(f, kind, register) else {
                return;
            };
            let name = agent.first_name().unwrap_or_default().to_owned();
            if let Some(title) = f.join("t", " ") {
                agent.ids.clear();
                SubjectKind::Work {
                    link: Link {
                        label: Some(Text::new(format!("{name}. {title}"))),
                        ..Link::default()
                    },
                }
            } else {
                if divided {
                    let label = format!("{name} -- {}", f.all("xyz").join(" -- "));
                    draft.subject(concept(label, Vec::new()));
                }
                SubjectKind::Agent { agent }
            }
        }
        "604" | "605" => match f.join("abcdfhikt", ". ") {
            Some(label) => SubjectKind::Work {
                link: Link {
                    label: Some(Text::new(label)),
                    ..Link::default()
                },
            },
            None => return,
        },
        "607" => {
            let Some(name) = f.one('a') else { return };
            let place = Place {
                ids: authority(f, register),
                ..Place::named(name)
            };
            if divided && let Some(label) = f.join("axyz", " -- ") {
                draft.subject(concept(label, Vec::new()));
            }
            SubjectKind::Place { place }
        }
        "610" => {
            for v in f.all("a") {
                draft.subject(concept(v.to_owned(), Vec::new()));
            }
            return;
        }
        _ => match f.join("axyz", " -- ") {
            // $3 is the authority of the heading's first word alone.
            Some(label) if divided => concept(label, Vec::new()),
            Some(label) => concept(label, authority(f, register)),
            None => return,
        },
    };
    draft.subject(main);
}

/// Linking fields either name the other record or hold its fields in `$1`:
/// "001" and its number, then "2001 " and its title.
fn linked(f: &Field, draft: &mut Draft, relation: impl Fn(Link) -> Relation) {
    let mut record_id = f.one('0').map(str::to_owned);
    let mut label = f.join("atv", ". ").filter(|_| f.one('1').is_none());
    let mut within = "";
    for (code, v) in f.with_codes("1abcdefhilmnopqrstuvxyz") {
        if code == '1' {
            within = v.get(..3).unwrap_or_default();
            if within == "001" {
                record_id = v.get(3..).map(str::to_owned);
            }
        } else if within == "200" && code == 'a' {
            label = Some(v.to_owned());
        }
    }
    if label.is_some() || record_id.is_some() {
        draft.out.record.relations.push(relation(Link {
            label: label.map(Text::new),
            record_id,
            uri: None,
        }));
    }
}
