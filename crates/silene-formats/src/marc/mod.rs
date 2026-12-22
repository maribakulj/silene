//! MARC 21 and UNIMARC, in ISO 2709 files and in MARCXML.

mod charset;
mod marc21;
mod relators;
mod unimarc;

pub use charset::Encoding;
pub use relators::{by_code as role_of_code, by_term as role_of_term, doubtful};

use crate::{ReadError, ReadSummary, Sink, ids, xml, xml::Element};
use silene_model::*;
use std::{
    cell::RefCell,
    collections::BTreeSet,
    io::{BufRead, Read},
    ops::ControlFlow,
};

const FORMAT: &str = "MARC";
/// The standard stops at 99 999 bytes; real exports with items go past it.
const MAX_RECORD: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flavour {
    Marc21,
    Unimarc,
}

/// What the operator knows of the file. By default each record tells.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Options {
    pub flavour: Option<Flavour>,
    /// For ISO 2709 only.
    pub encoding: Option<Encoding>,
}

/// Reads ISO 2709 or MARCXML, told apart by the first byte.
pub fn read(
    mut input: impl BufRead,
    options: &Options,
    sink: Sink,
) -> Result<ReadSummary, ReadError> {
    let start = input.fill_buf()?;
    let start = start.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(start);
    match start.iter().find(|b| !b.is_ascii_whitespace()) {
        Some(b'<') | Some(0) => read_xml(input, options, sink),
        Some(0xFE | 0xFF) => read_xml(input, options, sink),
        _ => read_iso2709(input, options, sink),
    }
}

pub fn read_xml(
    input: impl BufRead,
    options: &Options,
    sink: Sink,
) -> Result<ReadSummary, ReadError> {
    let mut summary = ReadSummary::default();
    let mut position = 0;
    xml::read_elements(input, is_record, |e| {
        position += 1;
        hand_over(
            convert(from_element(&e), options.flavour),
            position,
            &mut summary,
            sink,
        )
    })?;
    Ok(summary)
}

fn hand_over(
    record: Result<SourceRecord, String>,
    position: usize,
    summary: &mut ReadSummary,
    sink: &mut dyn FnMut(SourceRecord) -> ControlFlow<()>,
) -> ControlFlow<()> {
    match record {
        Ok(record) => {
            summary.read += 1;
            sink(record)
        }
        Err(reason) => {
            summary.failed.push((position, reason));
            ControlFlow::Continue(())
        }
    }
}

/// Whether an element of that name is a MARC record: the Library of Congress's
/// schema, ISO 25577 (marcxchange), or no namespace at all.
pub fn is_record(ns: &str, name: &str) -> bool {
    name == "record"
        && (ns.is_empty()
            || ns == "http://www.loc.gov/MARC21/slim"
            || ns.starts_with("info:lc/xmlns/marcxchange-v"))
}

/// One MARCXML `<record>` already parsed.
pub fn from_xml(record: &Element, options: &Options) -> Result<SourceRecord, ReadError> {
    convert(from_element(record), options.flavour).map_err(|reason| ReadError::Malformed {
        format: FORMAT,
        reason,
    })
}

fn from_element(record: &Element) -> Raw {
    let mut raw = Raw::default();
    let text = |e: &Element| {
        let mut out = String::new();
        for node in &e.children {
            if let xml::Node::Text(t) = node {
                out.push_str(t);
            }
        }
        charset::tidy(&out)
    };
    for e in record.elements() {
        let tag = e.attr("tag").unwrap_or_default().trim().to_owned();
        match e.name.as_str() {
            "leader" => raw.leader = text(e).chars().collect(),
            "controlfield" => raw.control.push((tag, text(e))),
            "datafield" => {
                let ind = |name| e.attr(name).and_then(|v| v.chars().next()).unwrap_or(' ');
                let subs = e
                    .all("subfield")
                    .filter_map(|s| Some((s.attr("code")?.chars().next()?, text(s))))
                    .collect();
                raw.fields
                    .push(Field::new(tag, [ind("ind1"), ind("ind2")], subs));
            }
            _ => {}
        }
    }
    raw
}

pub fn read_iso2709(
    mut input: impl BufRead,
    options: &Options,
    sink: Sink,
) -> Result<ReadSummary, ReadError> {
    let mut summary = ReadSummary::default();
    let mut position = 0;
    let mut buf = Vec::new();
    loop {
        buf.clear();
        (&mut input).take(MAX_RECORD).read_until(0x1D, &mut buf)?;
        let ended = buf.last() == Some(&0x1D);
        if buf.len() as u64 >= MAX_RECORD && !ended {
            return Err(ReadError::TooLarge("one MARC record of more than 8 MB"));
        }
        let start = buf
            .iter()
            .position(|b| b.is_ascii_digit() || b.is_ascii_alphabetic())
            .unwrap_or(buf.len());
        let record = buf[start..].strip_suffix(b"\x1D").unwrap_or(&buf[start..]);
        if !record.is_empty() {
            position += 1;
            let read = parse_iso2709(record, options.encoding)
                .and_then(|raw| convert(raw, options.flavour));
            if summary.read == 0 && position == 1 && !ended && read.is_err() {
                return Err(ReadError::Malformed {
                    format: FORMAT,
                    reason: read.err().unwrap_or_default(),
                });
            }
            if hand_over(read, position, &mut summary, sink).is_break() {
                return Ok(summary);
            }
        }
        if !ended {
            return Ok(summary);
        }
    }
}

fn parse_iso2709(record: &[u8], encoding: Option<Encoding>) -> Result<Raw, String> {
    let leader = record.get(..24).ok_or("shorter than a MARC leader")?;
    let number = |b: &[u8]| std::str::from_utf8(b).ok()?.trim().parse::<usize>().ok();
    let directory_end = record[24..]
        .iter()
        .position(|b| *b == 0x1E)
        .ok_or("no directory")?
        + 24;
    let base = number(&leader[12..17]).filter(|b| *b == directory_end + 1);
    let entries: Vec<&[u8]> = record[24..directory_end].chunks_exact(12).collect();
    if entries.is_empty()
        || !entries
            .iter()
            .all(|e| e[3..].iter().all(u8::is_ascii_digit))
    {
        return Err("the directory is not readable".to_owned());
    }
    let body = &record[directory_end + 1..];
    let addressed = || -> Option<Vec<&[u8]>> {
        base?;
        entries
            .iter()
            .map(|e| {
                let start = number(&e[7..12])?;
                let field = body.get(start..start.checked_add(number(&e[3..7])?)?)?;
                let fresh = start == 0 || body[start - 1] == 0x1E;
                field
                    .strip_suffix(b"\x1E")
                    .filter(|f| fresh && !f.contains(&0x1E))
            })
            .collect()
    };
    // Lengths counted in characters, or past 9999, are frequent: the fields
    // then follow the order of the directory.
    let in_order = || -> Option<Vec<&[u8]>> {
        let body = body.strip_suffix(b"\x1E").unwrap_or(body);
        let fields: Vec<&[u8]> = body.split(|b| *b == 0x1E).collect();
        (fields.len() == entries.len()).then_some(fields)
    };
    let fields = addressed()
        .or_else(in_order)
        .ok_or("the directory does not match the fields")?;
    let encoding = encoding.unwrap_or_else(|| {
        let announced = if leader[9] == b'a' {
            Encoding::Utf8
        } else if &leader[20..22] == b"45"
            && entries.iter().any(|e| &e[..3] == b"200")
            && !entries.iter().any(|e| &e[..3] == b"245")
        {
            Encoding::Iso5426
        } else {
            Encoding::Marc8
        };
        charset::detect(body, announced)
    });
    let mut raw = Raw {
        leader: leader.iter().map(|b| char::from(*b)).collect(),
        ..Raw::default()
    };
    let mut decode = |bytes: &[u8]| {
        let (text, lost) = charset::decode(bytes, encoding);
        raw.lost_characters |= lost;
        text
    };
    for (entry, field) in entries.iter().zip(fields) {
        let tag: String = entry[..3].iter().map(|b| char::from(*b)).collect();
        if tag.starts_with("00") {
            let value = decode(field);
            raw.control.push((tag, value));
            continue;
        }
        let mut parts = field.split(|b| *b == 0x1F);
        let head = parts.next().unwrap_or_default();
        let ind = |i: usize| head.get(i).map_or(' ', |b| char::from(*b));
        let subs = parts
            .filter_map(|p| {
                let (code, value) = p.split_first()?;
                Some((char::from(*code), decode(value)))
            })
            .collect();
        raw.fields.push(Field::new(tag, [ind(0), ind(1)], subs));
    }
    Ok(raw)
}

/// A record as MARC holds it.
#[derive(Default)]
struct Raw {
    leader: Vec<char>,
    control: Vec<(String, String)>,
    fields: Vec<Field>,
    lost_characters: bool,
}

/// Where a code stands, with the code itself: a person may know it.
fn code_place(tag: &str, code: &str) -> String {
    let short = code.len() <= 8 && code.chars().all(char::is_alphanumeric);
    if short {
        format!("{tag}$4 {code}")
    } else {
        format!("{tag}$4")
    }
}

struct Field {
    tag: String,
    ind: [char; 2],
    subs: Vec<(char, String)>,
    /// The codes something was made of: the others are reported.
    read: RefCell<BTreeSet<char>>,
}

impl Raw {
    fn leader(&self, at: usize) -> char {
        self.leader.get(at).copied().unwrap_or(' ')
    }

    fn control(&self, tag: &str) -> Option<&str> {
        self.control
            .iter()
            .find(|(t, _)| t == tag)
            .map(|(_, v)| v.trim())
            .filter(|v| !v.is_empty())
    }

    /// Positions of a coded field; `None` when it is shorter.
    fn control_at(&self, tag: &str, from: usize, to: usize) -> Option<String> {
        let (_, value) = self.control.iter().find(|(t, _)| t == tag)?;
        let part: String = value.chars().skip(from).take(to - from).collect();
        (part.chars().count() == to - from).then_some(part)
    }

    fn all<'a>(&'a self, tag: &'a str) -> impl Iterator<Item = &'a Field> {
        self.fields.iter().filter(move |f| f.tag == tag)
    }

    fn has(&self, tag: &str) -> bool {
        self.all(tag).next().is_some()
    }
}

impl Field {
    fn new(tag: String, ind: [char; 2], subs: Vec<(char, String)>) -> Self {
        let subs = subs
            .into_iter()
            .map(|(c, v)| (c, v.split_whitespace().collect::<Vec<_>>().join(" ")))
            .filter(|(_, v)| !v.is_empty())
            .collect();
        Self {
            tag,
            ind,
            subs,
            read: RefCell::default(),
        }
    }

    /// The values of any of these codes, in the field's order.
    fn all(&self, codes: &str) -> Vec<&str> {
        self.with_codes(codes).into_iter().map(|(_, v)| v).collect()
    }

    fn with_codes(&self, codes: &str) -> Vec<(char, &str)> {
        self.read.borrow_mut().extend(codes.chars());
        self.subs
            .iter()
            .filter(|(c, _)| codes.contains(*c))
            .map(|(c, v)| (*c, v.as_str()))
            .collect()
    }

    fn one(&self, code: char) -> Option<&str> {
        self.read.borrow_mut().insert(code);
        self.subs
            .iter()
            .find(|(c, _)| *c == code)
            .map(|(_, v)| v.as_str())
    }

    fn join(&self, codes: &str, by: &str) -> Option<String> {
        Some(self.all(codes).join(by)).filter(|t| !t.is_empty())
    }
}

/// The record being built, with the few gestures both formats share.
struct Draft {
    out: SourceRecord,
}

impl Draft {
    fn title(&mut self, kind: TitleKind, text: Option<String>) {
        let Some(text) = text.map(|t| clean(&t)).filter(|t| !t.is_empty()) else {
            return;
        };
        let title = Title {
            text: Text::new(text),
            kind,
        };
        if !self.out.record.titles.contains(&title) {
            self.out.record.titles.push(title);
        }
    }

    fn note(&mut self, kind: NoteKind, label: Option<&str>, text: Option<String>) {
        if let Some(text) = text {
            self.out.record.notes.push(Note {
                kind,
                text: Text::new(text),
                label: label.map(str::to_owned),
            });
        }
    }

    fn identifier(&mut self, identifier: Identifier) {
        if !identifier.value.is_empty() && !self.out.record.identifiers.contains(&identifier) {
            self.out.record.identifiers.push(identifier);
        }
    }

    fn number(&mut self, kind: IdentifierKind, value: &str, source: Option<&str>) {
        self.identifier(Identifier {
            value: value.trim().to_owned(),
            kind,
            source: source.map(str::to_owned),
        });
    }

    fn isbn(&mut self, value: &str) {
        let first = value.split([' ', '(']).next().unwrap_or(value);
        match ids::isbn(value).or_else(|| ids::isbn(first)) {
            Some(isbn) => self.number(IdentifierKind::Isbn, &isbn, None),
            None => self.number(IdentifierKind::Other, value, Some("ISBN")),
        }
    }

    fn issn(&mut self, value: &str) {
        match ids::issn(value) {
            Some(issn) => self.number(IdentifierKind::Issn, &issn, None),
            None => self.number(IdentifierKind::Other, value, Some("ISSN")),
        }
    }

    /// Puts an agent in the event its role belongs to.
    fn agent(&mut self, participation: Participation) {
        let kind = match participation.role {
            Role::PreviousOwner => EventKind::Provenance,
            Role::Publisher | Role::Printer => EventKind::Publication,
            Role::Curator | Role::Organizer => EventKind::Other,
            _ => EventKind::Production,
        };
        let held = &mut self.out.record.event_mut(kind).participations;
        if !held.contains(&participation) {
            held.push(participation);
        }
    }

    fn subject(&mut self, kind: SubjectKind) {
        let subject = Subject {
            kind,
            depicted: false,
        };
        if !self.out.record.subjects.contains(&subject) {
            self.out.record.subjects.push(subject);
        }
    }

    fn language(&mut self, code: &str) {
        // Old records run the codes together: "engfre".
        let codes: Vec<String> =
            if code.len() > 3 && code.is_ascii() && code.len().is_multiple_of(3) {
                (0..code.len())
                    .step_by(3)
                    .map(|i| code[i..i + 3].to_owned())
                    .collect()
            } else {
                vec![code.to_owned()]
            };
        for tag in codes.iter().filter_map(|c| crate::lang::bcp47(c)) {
            if !self.out.record.languages.contains(&tag) {
                self.out.record.languages.push(tag);
            }
        }
    }

    /// An address: a picture or a document by its form, else a link.
    fn link(&mut self, url: &str, label: Option<String>) {
        if !ids::is_web(url) {
            self.out.not_read("856$u", "not a web address");
            return;
        }
        if let Some(ark) = ids::ark(url) {
            self.number(IdentifierKind::Ark, ark, None);
        }
        let label = label.map(Text::new);
        let path = url.split(['?', '#']).next().unwrap_or(url).to_lowercase();
        let ends = |list: &[&str]| list.iter().any(|e| path.ends_with(e));
        let kind = if ends(&[".jpg", ".jpeg", ".png", ".gif", ".webp"]) {
            MediaKind::Image
        } else if ends(&[".pdf", ".epub", ".djvu"]) {
            MediaKind::Document
        } else {
            self.out.record.relations.push(Relation::Related {
                link: Link {
                    label,
                    uri: Some(url.to_owned()),
                    record_id: None,
                },
                label: None,
            });
            return;
        };
        self.out.record.media.push(Media {
            url: url.to_owned(),
            kind,
            label,
            ..Media::default()
        });
    }

    /// The date of publication: the text shown, the bounds the record codes.
    fn date(&mut self, kind: EventKind, text: Option<&str>, coded: Option<Coded>) {
        let mut date = match text {
            Some(t) => DateSpan::parse(clean(t).as_str()),
            None => DateSpan::default(),
        };
        if let Some(coded) = coded {
            // "2002-": the text says more than a single coded year.
            let open = date.begin.is_some() && date.end.is_none() && coded.begin == coded.end;
            date.begin = coded.begin;
            date.end = coded.end.filter(|_| !open);
            date.certainty = coded.certainty;
        }
        if date.has_bounds() || date.display.is_some() {
            self.out.record.event_mut(kind).date = Some(date);
        }
    }

    /// Reports what no arm of the format's reader took.
    fn report(&mut self, raw: &Raw, silent: &str, unmapped: impl Fn(&str) -> &'static str) {
        let mut told = BTreeSet::new();
        for field in &raw.fields {
            let read = field.read.borrow();
            if read.is_empty() {
                if told.insert(field.tag.clone()) {
                    self.out.not_read(field.tag.clone(), unmapped(&field.tag));
                }
                continue;
            }
            for (code, _) in &field.subs {
                let path = format!("{}${code}", field.tag);
                if !read.contains(code) && !silent.contains(*code) && told.insert(path.clone()) {
                    self.out.not_read(path, "no place for it in the record");
                }
            }
        }
        if raw.lost_characters {
            self.out
                .not_read("characters", "some are not known in this character set");
        }
    }
}

struct Coded {
    begin: Option<Point>,
    end: Option<Point>,
    certainty: Certainty,
}

/// Four positions of a coded date: "1999", or "19uu", "19.." for a century.
fn coded_year(text: &str) -> Option<(i32, i32, Certainty)> {
    let known = text.trim_end_matches(['u', '.', ' ', '|', '?', '-']);
    if text.chars().count() != 4 || !known.bytes().all(|b| b.is_ascii_digit()) || text == "9999" {
        return None;
    }
    let year: i32 = known.parse().ok()?;
    match known.len() {
        4 if year > 0 => Some((year, year, Certainty::Stated)),
        3 => Some((year * 10, year * 10 + 9, Certainty::Derived)),
        2 => Some((year * 100, year * 100 + 99, Certainty::Derived)),
        _ => None,
    }
}

impl Coded {
    /// `second` completes the first unless it comes before it.
    fn new(first: &str, second: Option<&str>, open: bool) -> Option<Self> {
        let first = coded_year(first)?;
        let last = second
            .and_then(coded_year)
            .filter(|last| last.1 >= first.1)
            .unwrap_or(first);
        let stated = first.2.is_stated() && last.2.is_stated();
        Some(Self {
            begin: Some(Point::year(first.0)),
            end: (!open).then(|| Point::year(last.1)),
            certainty: if stated {
                Certainty::Stated
            } else {
                Certainty::Derived
            },
        })
    }

    fn doubtful(mut self) -> Self {
        self.certainty = Certainty::Uncertain;
        self
    }
}

/// Without the punctuation that ISBD puts between areas, nor a bracket left
/// alone by the cut into subfields.
fn clean(text: &str) -> String {
    let mut text = text
        .trim()
        .trim_end_matches([' ', '/', ':', ';', ',', '='])
        .to_owned();
    if let Some(short) = text.strip_suffix('.') {
        let last = short.rsplit([' ', '.']).next().unwrap_or_default();
        if last.chars().count() > 3 && !short.ends_with('.') {
            text = short.to_owned();
        }
    }
    for (open, close) in [('[', ']'), ('(', ')')] {
        if text.matches(open).count() != text.matches(close).count() {
            text = text
                .trim_start_matches(open)
                .trim_end_matches(close)
                .to_owned();
        }
    }
    text.trim().to_owned()
}

/// "S.l.", "s.n.", "not identified": words for the absence of a name.
fn is_nobody(name: &str) -> bool {
    let bare: String = name
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    matches!(
        bare.as_str(),
        "" | "sl" | "sn" | "slsn" | "sansnom" | "sanslieu" | "sineloco" | "sinenomine"
    ) || bare.ends_with("notidentified")
        || bare.ends_with("nonidentifié")
}

/// "1802-1885", "1802-", "19..-....": birth and death.
pub(crate) fn life(text: &str) -> (Option<DateSpan>, Option<DateSpan>) {
    let text = clean(text);
    let text = text.trim_end_matches('.');
    let half = |t: &str| {
        let t = t.trim();
        let span = DateSpan::parse(t);
        span.has_bounds().then_some(span)
    };
    if let Some(t) = text.strip_prefix("born ").or(text.strip_prefix("b. ")) {
        return (half(t), None);
    }
    if let Some(t) = text.strip_prefix("died ").or(text.strip_prefix("d. ")) {
        return (None, half(t));
    }
    let Some((birth, death)) = text.split_once('-').filter(|(_, d)| !d.contains('-')) else {
        return (None, None);
    };
    let years = (half(birth), half(death));
    let first = |date: &Option<DateSpan>| date.as_ref().and_then(|d| d.begin.or(d.end));
    match (first(&years.0), first(&years.1)) {
        // "active 1450-1470" is not a life.
        (None, _) if birth.chars().any(char::is_alphabetic) => (None, None),
        // "485-406 B.C.": the era is said once.
        (Some(b), Some(d)) if d.year <= 0 && b.year > 0 => {
            let birth = half(&format!("{} B.C.", birth.trim()));
            match first(&birth).is_some_and(|b| b.first_key() <= d.last_key()) {
                true => (birth, years.1),
                false => (None, None),
            }
        }
        (Some(b), Some(d)) if b.first_key() > d.last_key() => (None, None),
        _ => years,
    }
}

fn convert(raw: Raw, flavour: Option<Flavour>) -> Result<SourceRecord, String> {
    let flavour = flavour
        .or_else(|| detect_flavour(&raw))
        .ok_or("neither MARC 21 nor UNIMARC: no title field of either")?;
    let id = raw.control("001").ok_or("no identifier (field 001)")?;
    let mut draft = Draft {
        out: SourceRecord::new(
            Record {
                id: id.to_owned(),
                domain: Domain::Library,
                kind: Kind::Publication,
                ..Record::default()
            },
            Visibility::Unknown,
        ),
    };
    draft.number(IdentifierKind::Local, id, None);
    if raw.leader(5) == 'd' {
        draft.out.visibility = Visibility::Hidden("deleted in the catalogue".to_owned());
    }
    // Koha: "suppress in OPAC".
    if raw.all("942").any(|f| f.all("n").iter().any(|v| *v != "0")) {
        draft.out.visibility =
            Visibility::Hidden("suppressed from the public catalogue".to_owned());
    }
    if let Some(changed) = raw.control("005") {
        draft.out.record.modified = modified(changed);
    }
    match flavour {
        Flavour::Marc21 => marc21::fill(&raw, &mut draft),
        Flavour::Unimarc => unimarc::fill(&raw, &mut draft),
    }
    draft.out.record.events.retain(|e| !e.is_empty());
    Ok(draft.out)
}

/// `yyyymmddhhmmss.f`
fn modified(stamp: &str) -> Option<String> {
    let d = stamp
        .get(..14)
        .filter(|d| d.bytes().all(|b| b.is_ascii_digit()))?;
    let day = format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..8]);
    Point::parse_iso(&day)?;
    Some(format!("{day}T{}:{}:{}", &d[8..10], &d[10..12], &d[12..14]))
}

fn detect_flavour(raw: &Raw) -> Option<Flavour> {
    if raw.has("245") {
        return Some(Flavour::Marc21);
    }
    if raw.has("200") {
        return Some(Flavour::Unimarc);
    }
    None
}

/// The kind and the general type both formats code in the leader.
fn describe(raw: &Raw, draft: &mut Draft, en: &str, fr: &str, kind: Kind) {
    // Archival control, in either format's own way of using the leader.
    draft.out.record.kind = if raw.leader(8) == 'a' && raw.leader(6) == 'p' {
        Kind::ArchivalUnit
    } else {
        kind
    };
    draft.out.record.types.push(Concept {
        labels: vec![
            Text::with_lang(en, Some("en")),
            Text::with_lang(fr, Some("fr")),
        ],
        ids: Vec::new(),
        ..Concept::default()
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_life_is_what_the_heading_says() {
        for (text, birth, death) in [
            ("1802-1885", Some(1802), Some(1885)),
            ("1802-", Some(1802), None),
            ("-1885", None, Some(1885)),
            ("....-1885", None, Some(1885)),
            ("?-1885", None, Some(1885)),
            ("ca. 1802-1885?", Some(1802), Some(1885)),
            ("active 1450-1470", None, None),
            ("fl. 1450-1470", None, None),
            ("en activité 1450-1470", None, None),
            ("485-406 B.C.", Some(-484), Some(-405)),
            ("63 B.C.-14 A.D.", Some(-62), Some(14)),
            ("1885-1802", None, None),
        ] {
            let (b, d) = life(text);
            let year = |s: Option<DateSpan>| s.and_then(|s| s.begin).map(|p| p.year);
            assert_eq!((year(b), year(d)), (birth, death), "{text}");
        }
    }
}
