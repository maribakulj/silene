//! Dublin Core: `oai_dc`, plain elements, qualified terms; and MODS, which
//! library repositories serve beside it.

use crate::{
    ReadError, ReadSummary, Sink, Site, ids, lang, mods,
    xml::{self, Element, XmlWriter},
};
use silene_model::*;
use silene_policy::Published;
use std::{io::BufRead, ops::ControlFlow};

const DC: &str = "http://purl.org/dc/elements/1.1/";
const DCTERMS: &str = "http://purl.org/dc/terms/";
const OAI: &str = "http://www.openarchives.org/OAI/2.0/";
const OAI_DC: &str = "http://www.openarchives.org/OAI/2.0/oai_dc/";

/// Reads every Dublin Core or MODS record of a file: a bare record, a list
/// under any root, or a saved OAI-PMH answer.
pub fn read(input: impl BufRead, sink: Sink) -> Result<ReadSummary, ReadError> {
    let mut summary = ReadSummary::default();
    let mut position = 0;
    xml::read_elements(
        input,
        |ns, name| (ns == OAI && name == "record") || is_record(ns, name),
        |e| {
            position += 1;
            let read = if &*e.ns == OAI {
                from_oai(&e)
            } else {
                from_xml(&e).and_then(|r| match r.record.id.is_empty() {
                    true => Err(malformed("no identifier")),
                    false => Ok(r),
                })
            };
            match read {
                Ok(record) => {
                    summary.read += 1;
                    sink(record)
                }
                Err(reason) => {
                    summary.failed.push((position, reason.to_string()));
                    ControlFlow::Continue(())
                }
            }
        },
    )?;
    Ok(summary)
}

/// Whether an element of that name holds one Dublin Core or MODS record.
pub fn is_record(ns: &str, name: &str) -> bool {
    match name {
        "mods" => ns == mods::NS,
        "dc" | "qualifieddc" | "simpledc" | "dcterms" => true,
        "Description" => ns == "http://www.w3.org/1999/02/22-rdf-syntax-ns#",
        "record" | "metadata" => ns.is_empty(),
        _ => false,
    }
}

fn malformed(reason: &str) -> ReadError {
    ReadError::Malformed {
        format: "Dublin Core",
        reason: reason.to_owned(),
    }
}

fn from_oai(record: &Element) -> Result<SourceRecord, ReadError> {
    let header = record.first("header");
    let id = header
        .and_then(|h| h.first("identifier")?.value())
        .ok_or_else(|| malformed("no OAI-PMH identifier"))?;
    if header.and_then(|h| h.attr("status")) == Some("deleted") {
        let record = Record {
            id,
            ..Record::default()
        };
        let hidden = Visibility::Hidden("deleted in the source".to_owned());
        return Ok(SourceRecord::new(record, hidden));
    }
    let inner = record
        .first("metadata")
        .and_then(|m| m.elements().next())
        .ok_or_else(|| malformed("no metadata"))?;
    let mut read = from_xml(inner)?;
    read.record.id = id;
    read.record.modified = header.and_then(|h| h.first("datestamp")?.value());
    Ok(read)
}

/// One Dublin Core or MODS record already parsed. Its id is the first
/// identifier it gives, empty when it gives none: a harvester has a better one.
pub fn from_xml(record: &Element) -> Result<SourceRecord, ReadError> {
    if &*record.ns == mods::NS {
        return Ok(mods::from_xml(record));
    }
    let (mut elements, others): (Vec<&Element>, Vec<&Element>) = record
        .elements()
        .partition(|e| matches!(&*e.ns, DC | DCTERMS));
    if elements.is_empty() {
        return Err(malformed("no Dublin Core element"));
    }
    let id = record.attr("about").map(str::to_owned).or_else(|| {
        let mut ids = elements.iter().filter(|e| e.name == "identifier");
        ids.find_map(|e| e.value())
    });
    let mut out = SourceRecord::new(
        Record {
            id: id.unwrap_or_default(),
            ..Record::default()
        },
        Visibility::Unknown,
    );
    elements.sort_by_key(|e| e.name == "date");
    for e in elements {
        let value = Text::with_lang(e.text(), e.lang());
        if !add(&mut out, &e.name, value, e.attr("resource")) {
            out.not_read(e.name.clone(), "no place for it in the record");
        }
    }
    for e in others {
        out.not_read(e.name.clone(), "not a Dublin Core element");
    }
    Ok(out)
}

/// Adds one Dublin Core statement. `term` is the local name of an element or
/// of a DCTERMS property, or a DSpace qualified one ("contributor.author");
/// `uri` is the address the source gives the value. `false`: the term is not
/// known, for the caller to report.
///
/// A plain `date` is the publication's when a publisher is already there, else
/// the making's: add it last.
pub fn add(out: &mut SourceRecord, term: &str, value: Text, uri: Option<&str>) -> bool {
    let value = Text {
        value: value.value.trim().to_owned(),
        lang: value.lang,
    };
    let uri = uri.filter(|u| ids::is_web(u)).map(str::to_owned);
    if value.value.is_empty() && uri.is_none() {
        return true;
    }
    let r = &mut out.record;
    let labels: Vec<Text> = Some(value.clone())
        .filter(|t| !t.value.is_empty())
        .into_iter()
        .collect();
    let address = uri
        .clone()
        .or_else(|| ids::is_web(&value.value).then(|| value.value.clone()));
    let text = || value.clone();
    let agent = || Agent {
        names: labels.clone(),
        ids: uri.iter().cloned().collect(),
        ..Agent::default()
    };
    let concept = || Concept {
        labels: labels.clone(),
        ids: uri.iter().cloned().collect(),
        ..Concept::default()
    };
    let link = || Link {
        label: labels.first().filter(|t| !ids::is_web(&t.value)).cloned(),
        uri: address.clone(),
        record_id: None,
    };
    let related = |label: Option<&str>| Relation::Related {
        link: link(),
        label: label.map(|l| Text::with_lang(l, Some("en"))),
    };
    let taking_part = |role, label: Option<&str>| Participation {
        agent: agent(),
        role,
        role_label: label.map(Concept::label),
        ..Participation::default()
    };
    let mut note = |kind, label: Option<&str>| {
        if let Some(text) = labels.first() {
            r.notes.push(Note {
                kind,
                text: text.clone(),
                label: label.map(str::to_owned),
            });
        }
    };
    match term.to_lowercase().as_str() {
        "title" => r.titles.push(Title {
            text: text(),
            kind: match r.titles.is_empty() {
                true => TitleKind::Preferred,
                false => TitleKind::Alternative,
            },
        }),
        "alternative" | "title.alternative" => r.titles.push(Title {
            text: text(),
            kind: TitleKind::Alternative,
        }),
        "title.translated" => r.titles.push(Title {
            text: text(),
            kind: TitleKind::Translated,
        }),
        "creator" | "contributor.author" => making(r).push(taking_part(Role::Creator, None)),
        "contributor" | "contributor.other" => {
            making(r).push(taking_part(Role::Contributor, None));
        }
        "contributor.editor"
        | "contributor.advisor"
        | "contributor.illustrator"
        | "contributor.translator" => {
            let word = term.rsplit('.').next();
            making(r).push(taking_part(Role::Contributor, word));
        }
        "publisher" => r
            .event_mut(EventKind::Publication)
            .participations
            .push(taking_part(Role::Publisher, None)),
        "date" => {
            let published = r.events_of(EventKind::Publication).next().is_some();
            let kind = if published {
                EventKind::Publication
            } else {
                EventKind::Production
            };
            date(r, kind, text());
        }
        "created" | "date.created" => date(r, EventKind::Production, text()),
        "issued" | "date.issued" => date(r, EventKind::Publication, text()),
        "type" => r.types.push(concept()),
        "medium" | "format.medium" => r.materials.push(concept()),
        "format" | "extent" | "format.extent" => note(NoteKind::Extent, None),
        "description" => note(NoteKind::Description, None),
        "abstract" | "description.abstract" => note(NoteKind::Abstract, None),
        "tableofcontents" | "description.tableofcontents" => {
            note(NoteKind::TableOfContents, None);
        }
        "provenance" => note(NoteKind::Provenance, None),
        // DSpace's own journal of deposits: names and mail addresses.
        "description.provenance" => out.withhold(SensitiveKind::Contact, term),
        "bibliographiccitation" | "identifier.citation" => note(NoteKind::Bibliography, None),
        "audience" => note(NoteKind::Other, Some("Audience")),
        "description.sponsorship" => note(NoteKind::Other, Some("Funding")),
        "subject" | "subject.other" | "subject.lcsh" | "subject.mesh" => {
            r.subjects.push(Subject::concept(concept()));
        }
        "spatial" | "coverage.spatial" => {
            let mut place = place(text());
            place.ids.extend(uri.clone());
            place.names.retain(|n| !n.value.is_empty());
            r.subjects.push(Subject {
                kind: SubjectKind::Place { place },
                depicted: false,
            });
        }
        // A period, a place, a jurisdiction: only a date shows itself.
        "temporal" | "coverage" | "coverage.temporal" => {
            let date = DateSpan::parse(text());
            r.subjects.push(match date.has_bounds() {
                true => Subject {
                    kind: SubjectKind::Period { date },
                    depicted: false,
                },
                false => Subject::concept(concept()),
            });
        }
        "language" | "language.iso" => {
            let code = uri.as_deref().and_then(|u| u.rsplit('/').next());
            match lang::bcp47(&value.value).or_else(|| lang::bcp47(code?)) {
                Some(tag) if r.languages.contains(&tag) => {}
                Some(tag) => r.languages.push(tag),
                None => out.not_read(term, "not a known language"),
            }
        }
        "identifier" | "identifier.uri" | "identifier.isbn" | "identifier.issn"
        | "identifier.doi" | "identifier.other" => {
            identifier(r, uri.as_deref().unwrap_or(&value.value));
        }
        "source" | "source.uri" => r.relations.push(related(Some("Source"))),
        "relation.ispartofseries" => {
            let edition = r.edition.get_or_insert_default();
            edition.series.extend(labels);
        }
        "ispartof" | "relation.ispartof" => r.relations.push(Relation::PartOf { link: link() }),
        "haspart" | "relation.haspart" => r.relations.push(Relation::HasPart { link: link() }),
        "relation" | "relation.uri" | "isformatof" | "isversionof" | "hasformat" | "hasversion"
        | "references" | "isreferencedby" | "replaces" | "isreplacedby" | "requires"
        | "isrequiredby" | "conformsto" => r.relations.push(related(None)),
        "rights" | "license" | "accessrights" | "rights.uri" | "rights.license" => {
            let link = link();
            r.rights.push(Right {
                statement: link.label,
                uri: link.uri,
                ..Right::default()
            });
        }
        "rightsholder" | "rights.holder" => r.rights.push(Right {
            holder: Some(agent()),
            ..Right::default()
        }),
        _ => return false,
    }
    true
}

fn making(r: &mut Record) -> &mut Vec<Participation> {
    &mut r.event_mut(EventKind::Production).participations
}

/// The first date is kept with its bounds; another is kept as text beside it.
fn date(r: &mut Record, kind: EventKind, text: Text) {
    let event = r.event_mut(kind);
    if event.date.is_none() {
        event.date = Some(DateSpan::parse(text));
    } else {
        event.descriptions.push(text);
    }
}

/// The DCMI Point and Box encodings ("name=Paris; east=2.35; north=48.85").
pub(crate) fn place(text: Text) -> Place {
    let part = |key: &str| {
        text.value.split(';').find_map(|p| {
            let (k, v) = p.split_once('=')?;
            (k.trim() == key).then(|| v.trim().to_owned())
        })
    };
    let number = |key| part(key)?.parse::<f64>().ok();
    match (number("north"), number("east")) {
        (Some(lat), Some(lon)) if lat.abs() <= 90.0 && lon.abs() <= 180.0 => Place {
            names: part("name").map(Text::new).into_iter().collect(),
            ids: Vec::new(),
            coordinates: Some((lat, lon)),
            ..Place::default()
        },
        _ => Place {
            names: vec![text],
            ..Place::default()
        },
    }
}

/// An identifier, and what its address opens when it is one.
pub(crate) fn identifier(r: &mut Record, value: &str) {
    if ids::is_web(value) {
        let path = value.split(['?', '#']).next().unwrap_or(value);
        let lower = path.to_lowercase();
        let kind = if [".jpg", ".jpeg", ".png", ".gif", ".webp"]
            .iter()
            .any(|e| lower.ends_with(e))
        {
            MediaKind::Image
        } else if lower.ends_with(".pdf") {
            MediaKind::Document
        } else if lower.ends_with("/manifest.json") || lower.ends_with("/manifest") {
            MediaKind::IiifManifest
        } else {
            MediaKind::Page
        };
        r.media.push(Media {
            url: value.to_owned(),
            kind,
            ..Media::default()
        });
        if ids::ark(value).is_none() && ids::doi(value).is_none() {
            return;
        }
    }
    let id = ids::identify(value, IdentifierKind::Other);
    if !r.identifiers.contains(&id) {
        r.identifiers.push(id);
    }
}

/// Writes one record as `oai_dc:dc`. Dublin Core has one word for an author:
/// a doubtful attribution is told as a description, never as a creator.
pub fn write(item: &Published, site: &Site) -> String {
    let mut w = XmlWriter::default();
    write_into(&mut w, item, site);
    w.finish()
}

fn write_into(w: &mut XmlWriter, item: &Published, site: &Site) {
    let r = &item.record;
    w.open("oai_dc:dc")
        .attr("xmlns:oai_dc", OAI_DC)
        .attr("xmlns:dc", DC)
        .attr("xmlns:xsi", "http://www.w3.org/2001/XMLSchema-instance")
        .attr(
            "xsi:schemaLocation",
            &format!("{OAI_DC} http://www.openarchives.org/OAI/2.0/oai_dc.xsd"),
        );
    let mut put = |name: &'static str, text: &Text| {
        if !text.value.trim().is_empty() {
            w.open(name)
                .attr_opt("xml:lang", text.lang.as_deref().filter(|l| is_tag(l)))
                .text(&text.value)
                .close();
        }
    };
    let plain = |value: &str| Text::new(value);
    let subtitle = r.titles.iter().find(|t| t.kind == TitleKind::Subtitle);
    for (i, t) in r.titles.iter().enumerate() {
        match (t.kind, subtitle) {
            (TitleKind::Subtitle, _) if i > 0 => {}
            (TitleKind::Preferred, Some(rest)) => put(
                "dc:title",
                &Text {
                    value: format!("{} : {}", t.text.value, rest.text.value),
                    lang: t.text.lang.clone(),
                },
            ),
            _ => put("dc:title", &t.text),
        }
    }
    let mut told: Vec<(&str, &str)> = Vec::new();
    for event in &r.events {
        for p in &event.participations {
            let Some(name) = p.agent.names.first() else {
                continue;
            };
            let element = match p.role {
                _ if p.is_maker() => "dc:creator",
                Role::Publisher => "dc:publisher",
                Role::Creator | Role::Photographer => {
                    let how = p
                        .attribution_label
                        .as_ref()
                        .map(|l| l.value.as_str())
                        .or(p.role_label.as_ref().and_then(Concept::first_label))
                        .unwrap_or(attribution(p));
                    put("dc:description", &plain(&format!("{how}: {}", name.value)));
                    continue;
                }
                _ if !p.attribution.is_direct() || !p.certainty.is_stated() => continue,
                Role::PreviousOwner | Role::Acquirer | Role::Other => continue,
                _ => "dc:contributor",
            };
            if !told.contains(&(element, name.value.as_str())) {
                told.push((element, name.value.as_str()));
                put(element, name);
            }
        }
    }
    for kind in [
        EventKind::Publication,
        EventKind::Production,
        EventKind::Capture,
    ] {
        for date in r.events_of(kind).filter_map(|e| e.date.as_ref()) {
            let shown = plain(&date.show());
            put("dc:date", date.display.as_ref().unwrap_or(&shown));
        }
    }
    for t in &r.types {
        t.labels.iter().for_each(|l| put("dc:type", l));
    }
    for n in &r.notes {
        let name = match n.kind {
            NoteKind::Extent => "dc:format",
            _ => "dc:description",
        };
        put(name, &n.text);
    }
    for c in r.materials.iter().chain(&r.techniques) {
        c.labels.iter().take(1).for_each(|l| put("dc:format", l));
    }
    for d in r.dimensions.iter().filter_map(|d| d.display.as_ref()) {
        put("dc:format", d);
    }
    for s in &r.subjects {
        let shown;
        let (name, texts) = match &s.kind {
            SubjectKind::Concept { concept } => ("dc:subject", &concept.labels[..]),
            SubjectKind::Agent { agent } => ("dc:subject", agent.names.get(..1).unwrap_or(&[])),
            SubjectKind::Place { place } => ("dc:coverage", place.names.get(..1).unwrap_or(&[])),
            SubjectKind::Period { date } => {
                shown = [plain(&date.show())];
                (
                    "dc:coverage",
                    date.display
                        .as_ref()
                        .map_or(&shown[..], std::slice::from_ref),
                )
            }
            SubjectKind::Work { link } => ("dc:subject", link.label.as_slice()),
        };
        texts.iter().for_each(|t| put(name, t));
    }
    r.languages
        .iter()
        .for_each(|l| put("dc:language", &plain(l)));
    put("dc:identifier", &plain(&site.record_url(&item.id)));
    for id in &r.identifiers {
        put("dc:identifier", &plain(&id.value));
    }
    for m in &r.media {
        put("dc:relation", &plain(&m.url));
    }
    for relation in &r.relations {
        let (Relation::PartOf { link }
        | Relation::HasPart { link }
        | Relation::Reproduces { link }
        | Relation::ShownIn { link }
        | Relation::Shows { link }
        | Relation::Related { link, .. }) = relation;
        let uri = link.uri.as_deref().map(Text::new);
        if let Some(text) = link.label.as_ref().or(uri.as_ref()) {
            put("dc:relation", text);
        }
    }
    let ancestors = r.archival.iter().flat_map(|a| &a.ancestors);
    for text in ancestors.filter_map(|l| l.label.as_ref()) {
        put("dc:relation", text);
    }
    for c in &r.collections {
        c.labels.iter().take(1).for_each(|l| put("dc:relation", l));
    }
    if let Some(name) = r.holder.as_ref().and_then(|h| h.names.first()) {
        put("dc:source", name);
    }
    for right in &r.rights {
        for text in right.statement.iter().chain(&right.credit) {
            put("dc:rights", text);
        }
        if let Some(uri) = &right.uri {
            put("dc:rights", &plain(uri));
        }
        if let Some(name) = right.holder.as_ref().and_then(|h| h.names.first()) {
            put("dc:rights", name);
        }
    }
    w.close();
}

/// What `xml:lang` accepts.
fn is_tag(lang: &str) -> bool {
    lang.split('-')
        .all(|s| (1..=8).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric()))
        && lang.starts_with(|c: char| c.is_ascii_alphabetic())
}

pub(crate) fn attribution(p: &Participation) -> &'static str {
    match p.attribution {
        Attribution::AttributedTo | Attribution::Direct => "Attributed to",
        Attribution::WorkshopOf => "Workshop of",
        Attribution::CircleOf => "Circle of",
        Attribution::FollowerOf => "Follower of",
        Attribution::MannerOf => "Manner of",
        Attribution::After => "After",
        Attribution::FormerlyAttributedTo => "Formerly attributed to",
    }
}
