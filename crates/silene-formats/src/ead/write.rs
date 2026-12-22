//! EAD 2002, as its schema defines it.

use crate::{Site, lang, xml::XmlWriter};
use silene_model::*;
use silene_policy::Published;
use std::io;

const NS: &str = "urn:isbn:1-931666-22-9";
const LEVELS: [&str; 10] = [
    "class",
    "collection",
    "file",
    "fonds",
    "item",
    "recordgrp",
    "series",
    "subfonds",
    "subgrp",
    "subseries",
];

/// Writes one finding aid. `units` gives the tree from its top, each unit
/// before those it holds, with its depth: 0 for the fonds, which comes first
/// and alone. A unit whose parent is not published stands under the nearest
/// one that is.
pub fn write(
    units: impl IntoIterator<Item = (usize, Published)>,
    site: &Site,
    out: &mut dyn io::Write,
) -> io::Result<()> {
    let wrong = |reason| io::Error::new(io::ErrorKind::InvalidInput, reason);
    let mut units = units.into_iter();
    let Some((0, fonds)) = units.next() else {
        return Err(wrong("a finding aid starts with its fonds"));
    };
    let mut w = XmlWriter::document();
    w.open("ead")
        .attr("xmlns", NS)
        .attr("xmlns:xlink", "http://www.w3.org/1999/xlink")
        .attr("xmlns:xsi", "http://www.w3.org/2001/XMLSchema-instance")
        .attr(
            "xsi:schemaLocation",
            &format!("{NS} http://www.loc.gov/ead/ead.xsd"),
        );
    header(&mut w, &fonds, site);
    w.open("archdesc");
    level(&mut w, &fonds.record, Some("fonds"));
    unit(&mut w, &fonds);
    // The depths of the components still open.
    let mut open: Vec<usize> = Vec::new();
    let mut inside = false;
    for (depth, item) in units {
        if depth == 0 {
            return Err(wrong("two fonds in one finding aid"));
        }
        if !std::mem::replace(&mut inside, true) {
            w.open("dsc").attr("type", "combined");
        }
        while open.pop_if(|above| *above >= depth).is_some() {
            w.close();
        }
        w.open("c");
        level(&mut w, &item.record, None);
        if is_xml_id(&item.id) {
            w.attr("id", &item.id);
        }
        unit(&mut w, &item);
        open.push(depth);
        out.write_all(w.take().as_bytes())?;
    }
    out.write_all(w.finish().as_bytes())
}

fn is_xml_id(id: &str) -> bool {
    id.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn header(w: &mut XmlWriter, fonds: &Published, site: &Site) {
    let title = fonds.record.title().map_or(fonds.id.as_str(), |t| &t.value);
    w.open("eadheader")
        .open("eadid")
        .attr("url", &site.record_url(&fonds.id))
        .text(&fonds.record.id)
        .close()
        .open("filedesc")
        .open("titlestmt")
        .leaf("titleproper", title)
        .close()
        .open("publicationstmt")
        .leaf("publisher", &site.name)
        .close()
        .close()
        .close();
}

fn level(w: &mut XmlWriter, r: &Record, otherwise: Option<&str>) {
    let word = r.archival.as_ref().and_then(|a| a.level.as_deref());
    let folded = word.map(str::to_lowercase);
    match (folded.as_deref(), otherwise) {
        (Some(level), _) if LEVELS.contains(&level) => {
            w.attr("level", level);
        }
        (Some(word), _) => {
            let token: String = word
                .chars()
                .map(|c| if c.is_alphanumeric() { c } else { '-' })
                .collect();
            w.attr("level", "otherlevel").attr("otherlevel", &token);
        }
        (None, Some(level)) => {
            w.attr("level", level);
        }
        (None, None) => {}
    }
}

fn paragraphs(w: &mut XmlWriter, text: &str) {
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        w.leaf("p", line);
    }
}

fn block<'a>(w: &mut XmlWriter, name: &'static str, texts: impl IntoIterator<Item = &'a Text>) {
    let mut texts = texts
        .into_iter()
        .filter(|t| !t.value.trim().is_empty())
        .peekable();
    if texts.peek().is_some() {
        w.open(name);
        texts.for_each(|t| paragraphs(w, &t.value));
        w.close();
    }
}

fn unit(w: &mut XmlWriter, item: &Published) {
    let r = &item.record;
    identification(w, item);
    for n in &r.notes {
        let name = match n.kind {
            NoteKind::Abstract | NoteKind::Extent => continue,
            NoteKind::Description => "scopecontent",
            NoteKind::Provenance => "custodhist",
            NoteKind::Bibliography => "bibliography",
            _ => "odd",
        };
        w.open(name);
        if let Some(head) = &n.label {
            w.leaf("head", head);
        }
        paragraphs(w, &n.text.value);
        w.close();
    }
    if let Some(a) = &r.archival {
        block(w, "bioghist", &a.history);
        block(w, "arrangement", &a.arrangement);
        block(w, "accessrestrict", &a.access);
    }
    let acquired = r.events_of(EventKind::Acquisition);
    block(w, "acqinfo", acquired.flat_map(|e| &e.descriptions));
    let rights = r.rights.iter();
    let rights = rights.flat_map(|r| r.statement.iter().chain(&r.credit));
    block(w, "userestrict", rights);
    index(w, r);
    for m in &r.media {
        w.open("dao")
            .attr("xlink:type", "simple")
            .attr("xlink:href", &m.url);
        if let Some(label) = &m.label {
            w.attr("xlink:title", &label.value);
        }
        w.close();
    }
}

fn identification(w: &mut XmlWriter, item: &Published) {
    let r = &item.record;
    w.open("did");
    for id in &r.identifiers {
        w.leaf("unitid", &id.value);
    }
    if r.titles.is_empty() {
        w.leaf("unittitle", &item.id);
    }
    for t in &r.titles {
        w.leaf("unittitle", &t.text.value);
    }
    if let Some(date) = r
        .events_of(EventKind::Production)
        .find_map(|e| e.date.as_ref())
    {
        w.open("unitdate");
        if let Some(normal) = normal(date) {
            w.attr("normal", &normal);
        }
        if date.approximate {
            w.attr("certainty", "circa");
        }
        w.text(&date.show()).close();
    }
    for maker in r.makers() {
        w.open("origination");
        agent(w, &maker.agent, None);
        w.close();
    }
    for extent in r.notes.iter().filter(|n| n.kind == NoteKind::Extent) {
        w.open("physdesc")
            .leaf("extent", &extent.text.value)
            .close();
    }
    if !r.languages.is_empty() {
        w.open("langmaterial");
        for tag in &r.languages {
            w.open("language");
            w.attr_opt("langcode", lang::iso639_2b(tag))
                .text(tag)
                .close();
        }
        w.close();
    }
    if let Some(name) = r.holder.as_ref().and_then(Agent::first_name) {
        w.open("repository").leaf("corpname", name).close();
    }
    for n in r.notes.iter().filter(|n| n.kind == NoteKind::Abstract) {
        w.leaf("abstract", &n.text.value);
    }
    w.close();
}

/// The schema takes years of four digits only, none before our era.
fn normal(date: &DateSpan) -> Option<String> {
    let iso = |p: Option<Point>| {
        p.filter(|p| (1..=2999).contains(&p.year))
            .map(|p| p.to_iso())
    };
    let (begin, end) = (iso(date.begin)?, iso(date.end)?);
    Some(if begin == end {
        begin
    } else {
        format!("{begin}/{end}")
    })
}

fn agent(w: &mut XmlWriter, agent: &Agent, role: Option<&str>) {
    let Some(name) = agent.first_name() else {
        return;
    };
    w.open(match agent.kind {
        AgentKind::Person => "persname",
        AgentKind::Group => "corpname",
        AgentKind::Unknown => "name",
    })
    .attr_opt("authfilenumber", agent.known_as().next())
    .attr_opt("role", role)
    .text(name)
    .close();
}

fn index(w: &mut XmlWriter, r: &Record) {
    let mut terms = XmlWriter::default();
    let mut term = |name: &'static str, label: Option<&str>, id: Option<&str>| {
        if let Some(label) = label {
            terms
                .open(name)
                .attr_opt("authfilenumber", id)
                .text(label)
                .close();
        }
    };
    for t in &r.types {
        term("genreform", t.first_label(), t.known_as().next());
    }
    for s in &r.subjects {
        match &s.kind {
            SubjectKind::Concept { concept } => {
                term("subject", concept.first_label(), concept.known_as().next())
            }
            SubjectKind::Place { place } => {
                term("geogname", place.first_name(), place.known_as().next())
            }
            SubjectKind::Agent { agent } => {
                let name = match agent.kind {
                    AgentKind::Person => "persname",
                    AgentKind::Group => "corpname",
                    AgentKind::Unknown => "name",
                };
                term(name, agent.first_name(), agent.known_as().next());
            }
            SubjectKind::Work { link } => {
                term("title", link.label.as_ref().map(|l| l.value.as_str()), None);
            }
            SubjectKind::Period { date } => term("subject", Some(&date.show()), None),
        }
    }
    // The others who took part, by what they did.
    let others = r.events.iter().flat_map(|e| &e.participations);
    for p in
        others.filter(|p| !p.is_maker() && p.attribution.is_direct() && p.certainty.is_stated())
    {
        let Some(role) = p.role_label.as_ref().and_then(Concept::first_label) else {
            continue;
        };
        agent(&mut terms, &p.agent, Some(role));
    }
    if !terms.is_empty() {
        w.open("controlaccess").fragment(terms).close();
    }
}
