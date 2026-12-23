//! MODS 3.x, the elements catalogues use.

use crate::{dc, ids, lang, marc, xml::Element};
use silene_model::*;

pub const NS: &str = "http://www.loc.gov/mods/v3";

/// The id is empty when the record gives none.
pub(crate) fn from_xml(e: &Element) -> SourceRecord {
    let own = e.at(&["recordInfo", "recordIdentifier"]);
    let id = own
        .or_else(|| e.first("identifier"))
        .and_then(Element::value);
    let mut out = SourceRecord::new(
        Record {
            id: id.unwrap_or_default(),
            domain: Domain::Library,
            ..Record::default()
        },
        Visibility::Unknown,
    );
    for part in e.elements() {
        element(part, &mut out);
    }
    out.record.events.retain(|e| !e.is_empty());
    out
}

fn text(e: &Element) -> Option<Text> {
    e.value().map(|v| Text::with_lang(v, e.lang()))
}

fn iris(e: &Element) -> Vec<String> {
    e.attr("valueURI")
        .and_then(ids::authority)
        .into_iter()
        .collect()
}

fn concept(e: &Element) -> Option<Concept> {
    Some(Concept {
        labels: vec![text(e)?],
        ids: iris(e),
        ..Concept::default()
    })
}

/// `titleInfo`: its main title, and the rest if any.
fn titles(e: &Element) -> Option<(Text, Option<Text>)> {
    let part = |name| e.first(name).and_then(Element::value);
    let mut main = part("title")?;
    if let Some(article) = part("nonSort") {
        let space = if article.ends_with(['\'', '’']) {
            ""
        } else {
            " "
        };
        main = format!("{article}{space}{main}");
    }
    for more in ["partNumber", "partName"].into_iter().filter_map(part) {
        main.push_str(". ");
        main.push_str(&more);
    }
    let lang = e.lang();
    Some((
        Text::with_lang(main, lang),
        part("subTitle").map(|t| Text::with_lang(t, lang)),
    ))
}

fn agent(e: &Element) -> Option<Agent> {
    let part = |kind: Option<&str>| {
        let found: Vec<String> = e
            .all("namePart")
            .filter(|n| n.attr("type") == kind)
            .filter_map(Element::value)
            .collect();
        (!found.is_empty()).then(|| found.join(" "))
    };
    let mut name = match (part(Some("family")), part(Some("given"))) {
        (Some(family), Some(given)) => format!("{family}, {given}"),
        (Some(name), None) | (None, Some(name)) => name,
        (None, None) => part(None).or_else(|| e.first("displayForm")?.value())?,
    };
    if let Some(terms) = part(Some("termsOfAddress")) {
        name = format!("{name}, {terms}");
    }
    let (birth, death) = part(Some("date"))
        .map(|d| marc::life(&d))
        .unwrap_or_default();
    Some(Agent {
        names: vec![Text::with_lang(name, e.lang())],
        kind: match e.attr("type") {
            Some("personal") => AgentKind::Person,
            Some("corporate" | "conference" | "family") => AgentKind::Group,
            _ => AgentKind::Unknown,
        },
        ids: iris(e),
        birth,
        death,
        nationalities: Vec::new(),
        ..Agent::default()
    })
}

fn participations(e: &Element) -> Vec<Participation> {
    let Some(agent) = agent(e) else {
        return Vec::new();
    };
    let mut roles = Vec::new();
    for role in e.all("role") {
        let term = |kind| {
            role.all("roleTerm")
                .find(|t| t.attr("type") == Some(kind))
                .and_then(Element::value)
        };
        let word = term("text").or_else(|| {
            role.all("roleTerm")
                .find(|t| t.attr("type").is_none())
                .and_then(Element::value)
        });
        let guess = |w: Option<String>| w.as_deref().and_then(marc::doubtful);
        if let Some((label, certainty)) = guess(term("code")).or_else(|| guess(word.clone())) {
            let attributed = Attribution::AttributedTo;
            roles.push((Role::Creator, Some(label), attributed, certainty));
            continue;
        }
        let coded = term("code")
            .or_else(|| word.clone())
            .and_then(|c| marc::role_of_code(&c));
        let kind = coded
            .as_ref()
            .map(|c| c.0)
            .or_else(|| word.as_deref().and_then(marc::role_of_term));
        roles.push((
            kind.unwrap_or(Role::Other),
            word.filter(|w| marc::role_of_code(w).is_none())
                .map(Concept::label)
                .or(coded.map(|c| c.1)),
            Attribution::Direct,
            Certainty::Stated,
        ));
    }
    if roles.is_empty() {
        let main = e.attr("usage") == Some("primary");
        roles.push((
            if main {
                Role::Creator
            } else {
                Role::Contributor
            },
            None,
            Attribution::Direct,
            Certainty::Stated,
        ));
    }
    roles
        .into_iter()
        .map(|(role, role_label, attribution, certainty)| Participation {
            agent: agent.clone(),
            role,
            role_label,
            attribution,
            certainty,
            ..Participation::default()
        })
        .collect()
}

/// A date given whole, or by its two ends.
fn date(info: &Element, name: &str) -> Option<DateSpan> {
    let all: Vec<&Element> = info.all(name).collect();
    let end = |point| {
        all.iter()
            .find(|d| d.attr("point") == Some(point))
            .and_then(|d| d.value())
    };
    let written = all
        .iter()
        .find(|d| d.attr("encoding").is_none() && d.attr("point").is_none())
        .and_then(|d| text(d));
    let coded = |v: String| DateSpan::parse(v.as_str());
    let mut span = match (end("start"), end("end")) {
        (Some(a), b) => {
            let (a, b) = (coded(a), b.map(coded));
            DateSpan::stated(None, a.begin, b.and_then(|b| b.end))
        }
        _ => all
            .iter()
            .find(|d| d.attr("encoding").is_some())
            .or(all.first())
            .and_then(|d| d.value())
            .map(coded)?,
    };
    if let Some(written) = written {
        if !span.has_bounds() {
            span = DateSpan::parse(written);
        } else {
            span.display = Some(written);
        }
    }
    for d in all {
        match d.attr("qualifier") {
            Some("approximate") => span.approximate = true,
            Some("questionable") => span.certainty = Certainty::Uncertain,
            Some("inferred") => span.certainty = Certainty::Derived,
            _ => {}
        }
    }
    (span.has_bounds() || span.display.is_some()).then_some(span)
}

fn element(e: &Element, out: &mut SourceRecord) {
    let r = &mut out.record;
    let mut note = |kind, label: Option<&str>| {
        if let Some(text) = text(e) {
            r.notes.push(Note {
                kind,
                text,
                label: e.attr("displayLabel").or(label).map(str::to_owned),
            });
        }
    };
    match e.name.as_str() {
        "titleInfo" => {
            let kind = match e.attr("type") {
                Some("translated") => TitleKind::Translated,
                Some(_) => TitleKind::Alternative,
                None if r.titles.is_empty() => TitleKind::Preferred,
                None => TitleKind::Alternative,
            };
            if let Some((main, rest)) = titles(e) {
                r.titles.push(Title { text: main, kind });
                r.titles.extend(rest.map(|text| Title {
                    text,
                    kind: TitleKind::Subtitle,
                }));
            }
        }
        "name" => {
            for p in participations(e) {
                let kind = match p.role {
                    Role::PreviousOwner => EventKind::Provenance,
                    Role::Publisher | Role::Printer => EventKind::Publication,
                    _ => EventKind::Production,
                };
                r.event_mut(kind).participations.push(p);
            }
        }
        "typeOfResource" | "genre" => {
            r.types.extend(concept(e));
            match e.value().as_deref() {
                Some("still image") => r.kind = Kind::Image,
                Some("text" | "cartographic" | "notated music") => r.kind = Kind::Publication,
                Some("moving image") => r.kind = Kind::Audiovisual,
                Some(v) if v.starts_with("sound recording") => r.kind = Kind::Audiovisual,
                _ => {}
            }
        }
        "originInfo" => origin(e, r),
        "language" => {
            for term in e.all("languageTerm").filter_map(Element::value) {
                if let Some(tag) = lang::bcp47(&term)
                    && !r.languages.contains(&tag)
                {
                    r.languages.push(tag);
                }
            }
        }
        "physicalDescription" => {
            for part in e.elements() {
                match (part.name.as_str(), text(part)) {
                    ("extent" | "note", Some(text)) => r.notes.push(Note {
                        kind: NoteKind::Extent,
                        text,
                        label: None,
                    }),
                    ("form", Some(_)) => match part.attr("type") {
                        Some("material") => r.materials.extend(concept(part)),
                        Some("technique") => r.techniques.extend(concept(part)),
                        _ => r.types.extend(concept(part)),
                    },
                    (_, None) => {}
                    (name, _) => out.unread.push(Unread {
                        path: format!("physicalDescription/{name}"),
                        reason: "no place for it in the record".to_owned(),
                    }),
                }
            }
        }
        "abstract" => note(NoteKind::Abstract, None),
        "tableOfContents" => note(NoteKind::TableOfContents, None),
        "targetAudience" => note(NoteKind::Other, Some("Audience")),
        "note" => match e.attr("type") {
            Some("ownership" | "custodial history" | "provenance") => {
                note(NoteKind::Provenance, None);
            }
            Some("bibliography" | "citation/reference" | "publications") => {
                note(NoteKind::Bibliography, None);
            }
            Some("exhibitions") => note(NoteKind::Exhibition, None),
            Some(kind @ ("acquisition" | "action" | "admin")) => {
                let path = format!("note[{kind}]");
                out.withhold(SensitiveKind::Other, path);
            }
            _ => note(NoteKind::Other, None),
        },
        "subject" => {
            for found in subjects(e) {
                if !r.subjects.contains(&found) {
                    r.subjects.push(found);
                }
            }
        }
        "relatedItem" => {
            let link = Link {
                label: e.first("titleInfo").and_then(titles).map(|t| t.0),
                record_id: None,
                uri: e
                    .attr("href")
                    .map(str::to_owned)
                    .or_else(|| e.at(&["location", "url"])?.value())
                    .filter(|u| ids::is_web(u)),
            };
            if link == Link::default() {
                return;
            }
            match e.attr("type") {
                Some("series") => {
                    let edition = r.edition.get_or_insert_default();
                    edition.series.extend(link.label);
                }
                Some("host") => r.relations.push(Relation::PartOf { link }),
                Some("constituent") => r.relations.push(Relation::HasPart { link }),
                Some("original") => r.relations.push(Relation::Reproduces { link }),
                _ => r.relations.push(Relation::Related { link, label: None }),
            }
        }
        "identifier" => {
            if e.attr("invalid") == Some("yes") {
                return;
            }
            if let Some(value) = e.value() {
                let known = r.identifiers.len();
                dc::identifier(r, &value);
                if let Some(id) = r.identifiers.get_mut(known)
                    && id.kind == IdentifierKind::Other
                {
                    id.source = e.attr("type").map(str::to_owned);
                }
            }
        }
        "location" => location(e, r),
        "accessCondition" => {
            let uri = e
                .attr("href")
                .or(e.attr("valueURI"))
                .filter(|u| ids::is_web(u))
                .map(str::to_owned);
            r.rights.push(Right {
                statement: text(e),
                uri,
                ..Right::default()
            });
        }
        "part" => {
            if let Some(statement) = text(e) {
                r.notes.push(Note {
                    kind: NoteKind::Bibliography,
                    text: statement,
                    label: None,
                });
            }
        }
        "recordInfo" => {
            r.modified = e
                .first("recordChangeDate")
                .and_then(Element::value)
                .filter(|v| Point::parse_iso(v).is_some());
        }
        name => {
            let name = name.to_owned();
            out.not_read(name, "no place for it in the record");
        }
    }
}

fn origin(e: &Element, r: &mut Record) {
    let making = matches!(e.attr("eventType"), Some("production" | "creation"));
    let kind = if making {
        EventKind::Production
    } else {
        EventKind::Publication
    };
    let places: Vec<Place> = e
        .all("place")
        .flat_map(|p| p.all("placeTerm"))
        .filter(|t| t.attr("type") != Some("code"))
        .filter_map(|t| {
            Some(Place {
                names: vec![text(t)?],
                ids: iris(t),
                coordinates: None,
                ..Place::default()
            })
        })
        .collect();
    let event = r.event_mut(kind);
    event.places.extend(places);
    for p in e.all("publisher").filter_map(text) {
        event.participations.push(Participation {
            agent: Agent {
                names: vec![p],
                ..Agent::default()
            },
            role: Role::Publisher,
            ..Participation::default()
        });
    }
    event.date = date(e, "dateIssued").or(event.date.take());
    if let Some(made) = date(e, "dateCreated") {
        r.event_mut(EventKind::Production).date = Some(made);
    }
    if let Some(taken) = date(e, "dateCaptured") {
        r.event_mut(EventKind::Capture).date = Some(taken);
    }
    if let Some(statement) = e.all("copyrightDate").find_map(text) {
        r.rights.push(Right {
            statement: Some(statement),
            ..Right::default()
        });
    }
    if let Some(statement) = e.first("edition").and_then(text) {
        r.edition.get_or_insert_default().statement = Some(statement);
    }
}

fn subjects(e: &Element) -> Vec<Subject> {
    let mut out = Vec::new();
    let mut words = Vec::new();
    for part in e.elements() {
        let place = |name: Text, ids| SubjectKind::Place {
            place: Place {
                names: vec![name],
                ids,
                coordinates: None,
                ..Place::default()
            },
        };
        let kind = match part.name.as_str() {
            "topic" | "genre" | "occupation" => {
                words.extend(part.value());
                continue;
            }
            "geographic" => text(part).map(|t| place(t, iris(part))),
            "hierarchicalGeographic" => {
                let names: Vec<String> = part.elements().filter_map(Element::value).collect();
                (!names.is_empty()).then(|| place(Text::new(names.join(", ")), Vec::new()))
            }
            "name" => agent(part).map(|agent| SubjectKind::Agent { agent }),
            "titleInfo" => titles(part).map(|(title, _)| SubjectKind::Work {
                link: Link {
                    label: Some(title),
                    uri: iris(part).pop(),
                    record_id: None,
                },
            }),
            "temporal" => text(part).map(|t| {
                let date = DateSpan::parse(t.clone());
                if date.has_bounds() {
                    SubjectKind::Period { date }
                } else {
                    SubjectKind::Concept {
                        concept: Concept {
                            labels: vec![t],
                            ids: Vec::new(),
                            ..Concept::default()
                        },
                    }
                }
            }),
            _ => None,
        };
        out.extend(kind.map(|kind| Subject {
            kind,
            depicted: false,
        }));
    }
    if !words.is_empty() {
        let whole = Concept {
            labels: vec![Text::with_lang(words.join(" -- "), e.lang())],
            ids: iris(e),
            ..Concept::default()
        };
        let single = e.elements().count() == 1;
        let ids = e.elements().filter(|_| single).flat_map(iris);
        let mut concept = whole;
        concept.ids.extend(ids);
        out.insert(0, Subject::concept(concept));
    }
    out
}

fn location(e: &Element, r: &mut Record) {
    for part in e.elements() {
        let Some(value) = part.value() else { continue };
        match part.name.as_str() {
            "physicalLocation" => {
                if r.holder.is_none() {
                    r.holder = Some(Agent::named(value));
                }
            }
            "shelfLocator" => r.identifiers.push(Identifier {
                value,
                kind: IdentifierKind::CallNumber,
                source: None,
            }),
            "url" if ids::is_web(&value) => {
                let kind = match part.attr("access") {
                    Some("preview") => MediaKind::Thumbnail,
                    _ => {
                        dc::identifier(r, &value);
                        continue;
                    }
                };
                r.media.push(Media {
                    url: value,
                    kind,
                    ..Media::default()
                });
            }
            _ => {}
        }
    }
}
