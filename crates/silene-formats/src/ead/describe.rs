//! From the elements of one unit to its record.

use super::{
    Unit,
    access::{self, Access},
};
use crate::{
    dc, ids, lang, marc,
    text::fold,
    xml::{Element, Node},
};
use silene_model::*;

const NO_PLACE: &str = "no place for it in the record";

/// The description's elements, those grouped in `descgrp` included.
pub(super) fn flat(own: &[Element]) -> impl Iterator<Item = &Element> {
    own.iter().flat_map(|e| match e.name.as_str() {
        "descgrp" => e.elements().collect(),
        _ => vec![e],
    })
}

/// The text of a block, a line for each paragraph or item, without its heading.
pub(super) fn prose(e: &Element) -> String {
    const LINE: char = '\u{1}';
    fn walk(e: &Element, out: &mut String) {
        for n in &e.children {
            let e = match n {
                Node::Text(t) => {
                    out.push_str(t);
                    continue;
                }
                Node::Element(e) => e,
            };
            let around = match e.name.as_str() {
                "head" => continue,
                "p" | "list" | "item" | "defitem" | "chronitem" | "row" | "blockquote"
                | "event" | "address" | "addressline" | "legalstatus" => LINE,
                "lb" | "label" | "date" | "entry" => ' ',
                _ => {
                    walk(e, out);
                    continue;
                }
            };
            out.push(around);
            walk(e, out);
            out.push(around);
        }
    }
    let mut raw = String::new();
    walk(e, &mut raw);
    raw.split(LINE)
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn line(e: &Element) -> String {
    prose(e).replace('\n', " ")
}

/// A title without the dates written inside it, unless it is but a date.
pub(super) fn title_of(e: &Element) -> String {
    let mut bare = e.clone();
    bare.children
        .retain(|n| !matches!(n, Node::Element(e) if e.name == "unitdate"));
    let title = line(&bare);
    let title = title.trim_end_matches([',', ' ']);
    if title.is_empty() {
        line(e)
    } else {
        title.to_owned()
    }
}

/// A name: EAD3 splits it in parts, EAD 2002 may wrap it.
pub(super) fn name_of(e: &Element) -> Option<Text> {
    let parts: Vec<String> = e.all("part").filter_map(Element::value).collect();
    if !parts.is_empty() {
        return Some(Text::with_lang(parts.join(", "), e.lang()));
    }
    let inner = ["corpname", "persname", "famname", "name"]
        .iter()
        .find_map(|n| e.first(n));
    if let Some(inner) = inner {
        return name_of(inner);
    }
    let mut bare = e.clone();
    bare.children
        .retain(|n| !matches!(n, Node::Element(e) if e.name == "address"));
    let name = line(&bare);
    (!name.is_empty()).then(|| Text::with_lang(name, e.lang()))
}

fn agent_kind(name: &str) -> AgentKind {
    match name {
        "persname" => AgentKind::Person,
        "corpname" | "famname" => AgentKind::Group,
        _ => AgentKind::Unknown,
    }
}

fn authority(e: &Element) -> Vec<String> {
    let Some(number) = e.attr("authfilenumber").or_else(|| e.attr("identifier")) else {
        return Vec::new();
    };
    let source = e.attr("source").unwrap_or_default();
    ids::authority(number)
        .or_else(|| ids::authority(&format!("({source}){number}")))
        .into_iter()
        .collect()
}

pub(super) fn describe(
    unit: &mut Unit,
    ancestors: Vec<Link>,
    today: Option<Point>,
) -> SourceRecord {
    let attr = |name: &str| {
        let held = unit.attrs.iter().find(|a| a.name == name);
        held.map(|a| a.value.clone()).filter(|v| !v.is_empty())
    };
    let level = attr("level")
        .filter(|l| l != "otherlevel")
        .or_else(|| attr("otherlevel"));
    let statement = |t: &Text| Right {
        statement: Some(t.clone()),
        ..Right::default()
    };
    let parent = ancestors.last().cloned();
    let mut out = SourceRecord::new(
        Record {
            id: unit.id.clone(),
            domain: Domain::Archive,
            kind: Kind::ArchivalUnit,
            holder: unit.holder.clone(),
            relations: parent
                .map(|link| Relation::PartOf { link })
                .into_iter()
                .collect(),
            rights: unit.rights.iter().map(statement).collect(),
            archival: Some(Archival {
                level,
                access: unit.access.clone(),
                ancestors,
                ..Archival::default()
            }),
            ..Record::default()
        },
        Visibility::Unknown,
    );
    for path in unit.withheld.drain(..) {
        if path == "accessrestrict" {
            out.not_read(path.clone(), "an internal condition of access: read it");
        }
        out.withhold(SensitiveKind::Other, path);
    }
    for text in &unit.access {
        match access::judge(&text.value, today) {
            Access::Open => {}
            Access::Closed => {
                let short: String = text.value.chars().take(120).collect();
                out.visibility = Visibility::Hidden(format!("not communicable: {short}"));
            }
            Access::Unclear => out.not_read(
                "accessrestrict",
                "a condition of access Silene cannot judge: read it before publishing",
            ),
        }
    }
    if let Some(reason) = &unit.hidden {
        out.visibility = Visibility::Hidden(reason.clone());
    }
    for e in flat(&unit.own) {
        if e.name == "did" {
            e.elements().for_each(|e| identification(e, &mut out));
        } else {
            block(e, &mut out);
        }
    }
    if out.record.titles.is_empty()
        && let Some(label) = &unit.label
    {
        // Only a call number names it.
        out.record.titles.push(Title {
            text: label.clone(),
            kind: TitleKind::Preferred,
        });
    }
    out
}

/// What stands in `did`.
fn identification(e: &Element, out: &mut SourceRecord) {
    let r = &mut out.record;
    match e.name.as_str() {
        "unitid" => {
            let Some(value) = e.value() else { return };
            let mut id = ids::told(&value, IdentifierKind::Other);
            if id.kind == IdentifierKind::Other {
                let called = |i: &Identifier| i.kind == IdentifierKind::CallNumber;
                let source = e.attr("repositorycode").or(e.attr("type"));
                // ArchivesSpace adds its own address: "aspace_uri".
                let inner = source.is_some_and(|s| s.contains("uri"));
                if !inner && !r.identifiers.iter().any(called) {
                    id.kind = IdentifierKind::CallNumber;
                }
                id.source = source.map(str::to_owned);
            }
            r.identifiers.push(id);
        }
        "unittitle" => {
            let title = title_of(e);
            if !title.is_empty() {
                let kind = if r.titles.is_empty() {
                    TitleKind::Preferred
                } else {
                    TitleKind::Alternative
                };
                r.titles.push(Title {
                    text: Text::with_lang(title, e.lang()),
                    kind,
                });
            }
            for d in e.descendants("unitdate") {
                dated(d, r);
            }
        }
        "unitdate" | "unitdatestructured" => dated(e, r),
        "origination" => origination(e, r),
        "physdesc" | "physdescset" | "physdescstructured" => {
            for genre in e.descendants("genreform") {
                r.types.extend(name_of(genre).map(|name| Concept {
                    labels: vec![name],
                    ids: authority(genre),
                    ..Concept::default()
                }));
            }
            let joined = |e: &Element, between: &str| {
                let parts = e
                    .elements()
                    .filter(|p| !matches!(p.name.as_str(), "genreform" | "head"))
                    .map(line);
                let parts: Vec<String> = parts.filter(|p| !p.is_empty()).collect();
                parts.join(between)
            };
            let structured = e.name == "physdescstructured";
            let sets: Vec<String> = e
                .all("physdescstructured")
                .map(|s| joined(s, " "))
                .collect();
            let written =
                |n: &Node| matches!(n, Node::Text(t) if t.chars().any(char::is_alphanumeric));
            let text = if e.children.iter().any(written) {
                line(e)
            } else if structured {
                joined(e, " ")
            } else if !sets.is_empty() {
                sets.join(" ; ")
            } else {
                joined(e, " ; ")
            };
            if !text.is_empty() {
                r.notes.push(Note {
                    kind: NoteKind::Extent,
                    text: Text::with_lang(text, e.lang()),
                    label: None,
                });
            }
        }
        "langmaterial" => {
            for l in e.descendants("language") {
                let code = l.attr("langcode").map(str::to_owned).or_else(|| l.value());
                if let Some(tag) = code.as_deref().and_then(lang::bcp47)
                    && !r.languages.contains(&tag)
                {
                    r.languages.push(tag);
                }
            }
        }
        "abstract" => note(e, NoteKind::Abstract, r),
        "note" | "didnote" | "materialspec" => note(e, NoteKind::Other, r),
        "dao" | "daogrp" | "daoset" => digital(e, out),
        "physloc" | "container" => {
            out.withhold(SensitiveKind::Storage, format!("did/{}", e.name));
        }
        "repository" | "head" => {}
        name => out.not_read(format!("did/{name}"), NO_PLACE),
    }
}

fn dated(e: &Element, r: &mut Record) {
    let range = |r: &Element| {
        let ends: Vec<String> = r.elements().filter_map(Element::value).collect();
        ends.join("-")
    };
    let shown = Some(match e.descendants("daterange").as_slice() {
        [] => line(e),
        ranges => ranges
            .iter()
            .map(|r| range(r))
            .collect::<Vec<_>>()
            .join(", "),
    });
    let shown = shown
        .filter(|t| !t.is_empty())
        .map(|t| Text::with_lang(t, e.lang()));
    let iso = Point::parse_iso;
    let (begin, end) = match e.attr("normal").or(e.attr("standarddate")) {
        Some(normal) => match normal.split_once('/') {
            Some((a, b)) => (iso(a), iso(b)),
            None => (iso(normal), iso(normal)),
        },
        None => {
            let day = |name: &str| {
                let found = e.descendants(name);
                let d = found.first()?;
                iso(&d.attr("standarddate").map(str::to_owned).or(d.value())?)
            };
            match day("datesingle") {
                Some(day) => (Some(day), Some(day)),
                None => (day("fromdate"), day("todate")),
            }
        }
    };
    let span = if begin.is_some() || end.is_some() {
        let mut span = DateSpan::stated(shown, begin, end);
        span.approximate = matches!(e.attr("certainty"), Some("circa" | "approximate"));
        span
    } else if let Some(text) = shown {
        DateSpan::parse(text)
    } else {
        return;
    };
    let event = r.event_mut(EventKind::Production);
    match &event.date {
        None => event.date = Some(span),
        // Bulk dates, or a second one, do not replace the first.
        Some(first) if (first.begin, first.end) != (span.begin, span.end) => {
            event.descriptions.extend(span.display);
        }
        Some(_) => {}
    }
}

fn origination(e: &Element, r: &mut Record) {
    let mut named: Vec<&Element> = e
        .elements()
        .filter(|c| {
            matches!(
                c.name.as_str(),
                "persname" | "corpname" | "famname" | "name"
            )
        })
        .collect();
    if named.is_empty() {
        named.push(e);
    }
    for n in named {
        let Some(name) = name_of(n) else { continue };
        let word = n
            .attr("role")
            .or(n.attr("relator"))
            .or(e.attr("label"))
            .map(str::trim)
            .filter(|w| !w.is_empty());
        let coded = word.and_then(marc::role_of_code);
        let (role, role_label) = match (coded, word) {
            (Some((role, label)), _) => (role, Some(label)),
            // Origination without a word is the producer of the fonds.
            (None, None) => (Role::Creator, None),
            (None, Some(word)) => {
                let folded = fold(word);
                let producer = ["creat", "produc", "origin"]
                    .iter()
                    .any(|p| folded.contains(p));
                let role = if producer {
                    Role::Creator
                } else {
                    marc::role_of_term(word).unwrap_or(Role::Other)
                };
                (role, Some(Concept::label(word)))
            }
        };
        let kind = match role {
            Role::PreviousOwner => EventKind::Provenance,
            _ => EventKind::Production,
        };
        r.event_mut(kind).participations.push(Participation {
            agent: Agent {
                names: vec![name],
                kind: agent_kind(&n.name),
                ids: authority(n),
                ..Agent::default()
            },
            role,
            role_label,
            ..Participation::default()
        });
    }
}

fn note(e: &Element, kind: NoteKind, r: &mut Record) {
    let text = prose(e);
    if !text.is_empty() {
        r.notes.push(Note {
            kind,
            text: Text::with_lang(text, e.lang()),
            label: e
                .first("head")
                .and_then(Element::value)
                .or_else(|| e.attr("label").map(str::to_owned)),
        });
    }
}

/// The blocks beside `did`.
fn block(e: &Element, out: &mut SourceRecord) {
    let r = &mut out.record;
    let text = Some(prose(e))
        .filter(|t| !t.is_empty())
        .map(|t| Text::with_lang(t, e.lang()));
    let archival = r.archival.get_or_insert_default();
    match e.name.as_str() {
        "scopecontent" => note(e, NoteKind::Description, r),
        "bioghist" => archival.history.extend(text),
        "arrangement" | "fileplan" => archival.arrangement.extend(text),
        "custodhist" => note(e, NoteKind::Provenance, r),
        "acqinfo" => {
            if let Some(text) = text {
                r.event_mut(EventKind::Acquisition).descriptions.push(text);
            }
        }
        "bibliography" => note(e, NoteKind::Bibliography, r),
        // How AtoM writes that a description is a draft.
        "odd" if e.attr("type") == Some("publicationStatus") => {
            if text.is_none_or(|t| fold(&t.value) != "published") {
                out.visibility = Visibility::Hidden("not published in the source".to_owned());
            }
        }
        "odd" | "note" | "phystech" | "prefercite" | "otherfindaid" | "relatedmaterial"
        | "separatedmaterial" | "originalsloc" | "altformavail" | "accruals" | "appraisal"
        | "legalstatus" => note(e, NoteKind::Other, r),
        "processinfo" => out.withhold(SensitiveKind::Other, "processinfo"),
        "controlaccess" => indexed(e, out),
        "dao" | "daogrp" | "daoset" => digital(e, out),
        // Read with the conditions the unit inherits.
        "accessrestrict" | "userestrict" | "head" | "runner" => {}
        name => out.not_read(name, NO_PLACE),
    }
}

fn indexed(e: &Element, out: &mut SourceRecord) {
    for term in e.elements() {
        if term.name == "controlaccess" {
            indexed(term, out);
            continue;
        }
        if matches!(term.name.as_str(), "head" | "p" | "list" | "note") {
            continue;
        }
        let Some(name) = name_of(term) else { continue };
        let mut ids = authority(term);
        let kind = match term.name.as_str() {
            "persname" | "corpname" | "famname" | "name" => SubjectKind::Agent {
                agent: Agent {
                    names: vec![name],
                    kind: agent_kind(&term.name),
                    ids,
                    ..Agent::default()
                },
            },
            "geogname" => SubjectKind::Place {
                place: Place {
                    names: vec![name],
                    ids,
                    coordinates: None,
                    ..Place::default()
                },
            },
            "title" => SubjectKind::Work {
                link: Link {
                    label: Some(name),
                    uri: ids.pop(),
                    record_id: None,
                },
            },
            "genreform" | "subject" | "function" | "occupation" => {
                let concept = Concept {
                    labels: vec![name],
                    ids,
                    ..Concept::default()
                };
                if term.name == "genreform" {
                    out.record.types.push(concept);
                    continue;
                }
                SubjectKind::Concept { concept }
            }
            other => {
                out.not_read(format!("controlaccess/{other}"), NO_PLACE);
                continue;
            }
        };
        out.record.subjects.push(Subject {
            kind,
            depicted: false,
        });
    }
}

/// Links to digital objects. A path within the archives' own storage is not
/// one the public can follow.
fn digital(e: &Element, out: &mut SourceRecord) {
    let mut described = e.descendants("daodesc");
    described.extend(e.descendants("descriptivenote"));
    let label = described
        .first()
        .and_then(|d| d.value())
        .or_else(|| e.attr("title").or(e.attr("linktitle")).map(str::to_owned));
    let mut links = e.descendants("daoloc");
    links.extend(e.descendants("dao"));
    if links.is_empty() {
        links.push(e);
    }
    for l in links {
        let Some(url) = l.attr("href").map(str::trim).filter(|u| !u.is_empty()) else {
            continue;
        };
        if !ids::is_web(url) {
            out.not_read("dao", "not a web address");
            continue;
        }
        let at = out.record.media.len();
        dc::identifier(&mut out.record, url);
        if let Some(media) = out.record.media.get_mut(at) {
            let role = l.attr("role").or(l.attr("linkrole")).unwrap_or_default();
            let role = role.to_lowercase();
            if role.contains("thumb") || role.contains("vignette") {
                media.kind = MediaKind::Thumbnail;
            }
            media.label = label.clone().map(Text::new);
        }
    }
}
