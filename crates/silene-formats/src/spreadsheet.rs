//! A CSV file for whoever opens the catalogue in a spreadsheet: one record a
//! row, under columns that never change. It says less than the other forms.

use crate::{Site, dc::attribution};
use silene_model::*;
use silene_policy::Published;
use std::io::{self, Write};

/// Between the values of one cell.
const BETWEEN: &str = " | ";

pub const COLUMNS: [&str; 26] = [
    "id",
    "address",
    "title",
    "other_titles",
    "kind",
    "types",
    "makers",
    "attributed",
    "contributors",
    "publishers",
    "date",
    "first_year",
    "last_year",
    "identifiers",
    "descriptions",
    "materials",
    "techniques",
    "dimensions",
    "subjects",
    "places",
    "languages",
    "collections",
    "holder",
    "rights",
    "image",
    "source",
];

/// Writes the records, with the mark by which a spreadsheet knows the
/// accents. `separator`: a comma, or the semicolon that spreadsheets set in
/// French and in most of Europe expect.
pub fn write(
    items: &mut dyn Iterator<Item = Published>,
    site: &Site,
    separator: u8,
    out: &mut dyn Write,
) -> io::Result<()> {
    out.write_all("\u{FEFF}".as_bytes())?;
    let mut rows = csv::WriterBuilder::new()
        .delimiter(separator)
        .terminator(csv::Terminator::CRLF)
        .from_writer(out);
    rows.write_record(COLUMNS)?;
    for item in items {
        rows.write_record(row(&item, site, separator == b';'))?;
    }
    rows.flush()
}

/// `comma`: how a spreadsheet set in French writes a decimal.
fn row(item: &Published, site: &Site, comma: bool) -> [String; COLUMNS.len()] {
    let r = &item.record;
    let (mut makers, mut attributed, mut others, mut publishers) =
        <(Cell, Cell, Cell, Cell)>::default();
    for p in r.events.iter().flat_map(|e| &e.participations) {
        let Some(name) = p.agent.first_name() else {
            continue;
        };
        match p.role {
            _ if p.is_maker() => makers.add(name),
            Role::Creator | Role::Photographer => {
                let own = p.attribution_label.as_ref().map(|l| l.value.as_str());
                let own = own.or(p.role_label.as_ref().and_then(Concept::first_label));
                attributed.add(&format!("{}: {name}", own.unwrap_or(attribution(p))));
            }
            _ if !p.attribution.is_direct() || !p.certainty.is_stated() => {}
            Role::Publisher => publishers.add(name),
            Role::PreviousOwner | Role::Acquirer | Role::Other => {}
            _ => others.add(name),
        }
    }
    let date = date(r);
    let year = |p: Option<Point>| p.map(|p| p.year.to_string()).unwrap_or_default();
    let title = r.title().map(|t| t.value.as_str());
    let labels = |concepts: &[Concept]| Cell::of(concepts.iter().filter_map(Concept::first_label));
    let made = |of: fn(&Event) -> &Vec<Concept>, own: &[Concept]| {
        let inside = r.events_of(EventKind::Production).flat_map(of);
        Cell::of(own.iter().chain(inside).filter_map(Concept::first_label))
    };
    let mut places = Cell::default();
    let mut subjects = Cell::default();
    for e in r.events.iter().filter(|e| is_making(e.kind)) {
        e.places
            .iter()
            .filter_map(Place::first_name)
            .for_each(|p| places.add(p));
    }
    for s in &r.subjects {
        match &s.kind {
            SubjectKind::Concept { concept } => subjects.add(concept.first_label().unwrap_or("")),
            SubjectKind::Agent { agent } => subjects.add(agent.first_name().unwrap_or("")),
            SubjectKind::Place { place } => subjects.add(place.first_name().unwrap_or("")),
            SubjectKind::Period { date } => subjects.add(&date.show()),
            SubjectKind::Work { link } => {
                subjects.add(link.label.as_ref().map_or("", |l| &l.value));
            }
        }
    }
    let rights = r.rights.iter().flat_map(|right| {
        let words = right.statement.iter().chain(&right.credit);
        words.map(|t| t.value.as_str()).chain(right.uri.as_deref())
    });
    let kind = serde_json::to_value(r.kind).ok();
    let kind = kind.as_ref().and_then(|k| k.as_str()).unwrap_or_default();
    let dimensions: Vec<String> = r.dimensions.iter().map(|d| dimension(d, comma)).collect();
    [
        safe(&item.id),
        safe(&site.record_url(&item.id)),
        safe(title.unwrap_or_default()),
        Cell::of(
            r.titles
                .iter()
                .map(|t| t.text.value.as_str())
                .filter(|t| Some(*t) != title),
        )
        .text(),
        kind.to_owned(),
        labels(&r.types).text(),
        makers.text(),
        attributed.text(),
        others.text(),
        publishers.text(),
        safe(&date.map(DateSpan::show).unwrap_or_default()),
        year(date.and_then(|d| d.begin)),
        year(date.and_then(|d| d.end)),
        Cell::of(r.identifiers.iter().map(|i| i.value.as_str())).text(),
        Cell::of(r.notes.iter().map(|n| n.text.value.as_str())).text(),
        made(|e| &e.materials, &r.materials).text(),
        made(|e| &e.techniques, &r.techniques).text(),
        Cell::of(dimensions.iter().map(String::as_str)).text(),
        subjects.text(),
        places.text(),
        Cell::of(r.languages.iter().map(String::as_str)).text(),
        labels(&r.collections).text(),
        safe(r.holder.as_ref().and_then(Agent::first_name).unwrap_or("")),
        Cell::of(rights).text(),
        safe(&image(r)),
        safe(&item.source),
    ]
}

fn is_making(kind: EventKind) -> bool {
    use EventKind::{Capture, Conception, Production, Publication};
    matches!(kind, Production | Capture | Publication | Conception)
}

/// When the thing was made, or the exhibition held.
fn date(r: &Record) -> Option<&DateSpan> {
    let of = |wanted: fn(EventKind) -> bool| {
        let events = r.events.iter().filter(move |e| wanted(e.kind));
        let mut dates = events.filter_map(|e| e.date.as_ref());
        dates.find(|d| d.certainty != Certainty::Superseded)
    };
    match r.kind {
        Kind::Exhibition => of(|k| k == EventKind::Exhibition).or_else(|| of(is_making)),
        _ => of(is_making),
    }
}

/// The words of the source, else "height 32.5 cm (frame)".
fn dimension(d: &Dimension, comma: bool) -> String {
    if let Some(text) = &d.display {
        return text.value.clone();
    }
    let value = d.value.map(|v| match comma {
        true => v.to_string().replace('.', ","),
        false => v.to_string(),
    });
    let part = d.part.as_ref().map(|p| format!("({p})"));
    let kind = d.kind.first_label().map(str::to_owned);
    let unit = d.unit.clone().filter(|_| value.is_some());
    let words: Vec<String> = [kind, value, unit, part].into_iter().flatten().collect();
    words.join(" ")
}

/// The address of a picture a browser shows.
fn image(r: &Record) -> String {
    use MediaKind::{IiifImage, Image, Thumbnail};
    let of = |kind| {
        let mut all = r.media.iter().filter(move |m| m.kind == kind);
        all.find(|m| m.url.starts_with("https://") || m.url.starts_with("http://"))
    };
    let whole = |m: &Media| format!("{}/full/max/0/default.jpg", m.url.trim_end_matches('/'));
    let image = of(Image).map(|m| m.url.clone());
    let image = image.or_else(|| of(IiifImage).map(whole));
    let image = image.or_else(|| of(Thumbnail).map(|m| m.url.clone()));
    image.unwrap_or_default()
}

/// The values of a cell, each once.
#[derive(Default)]
struct Cell(Vec<String>);

impl Cell {
    fn of<'a>(values: impl Iterator<Item = &'a str>) -> Self {
        let mut out = Self::default();
        values.for_each(|v| out.add(v));
        out
    }

    fn add(&mut self, value: &str) {
        let value = value.trim();
        if !value.is_empty() && !self.0.iter().any(|v| v == value) {
            self.0.push(value.to_owned());
        }
    }

    fn text(&self) -> String {
        safe(&self.0.join(BETWEEN))
    }
}

/// What a spreadsheet would run as a formula is quoted.
fn safe(text: &str) -> String {
    match text.starts_with(['=', '+', '-', '@', '\'', '\t', '\r']) {
        true => format!("'{text}"),
        false => text.to_owned(),
    }
}
