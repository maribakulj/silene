//! The export of the museums of France to Joconde, in the two forms their
//! software writes: tagged ("ASCII étiqueté", "ajout piloté") and delimited.
//!
//! The ministry changed how the fields are written between its specifications
//! of April 2021 ("PETIT Victor (graveur)") and of June 2026 ("Petit Victor
//! (1805-1840) ; graveur"): both are read.

use crate::table::{self, Allowance, Decoded, Options, Row, encoding_for};
use crate::{FileKind, ReadError, ReadSummary, Sink, ids, mapping, text::fold};
use silene_model::*;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::ops::ControlFlow;

/// The fields of a notice, and what is made of each.
const FIELDS: &[(&str, Field)] = &[
    ("REF", Field::Id),
    ("INV", Field::Inventory),
    ("DOMN", Field::Kind),
    ("DENO", Field::Kind),
    ("APPL", Field::Name),
    ("TITR", Field::Title),
    ("AUTR", Field::Makers),
    ("PAUT", Field::Told("Précisions sur l’auteur")),
    ("ECOL", Field::School),
    ("ATTR", Field::Told("Anciennes attributions")),
    ("LIEUX", Field::Places),
    ("PLIEUX", Field::Told("Précisions sur le lieu")),
    ("PERI", Field::Period),
    ("MILL", Field::Year),
    ("EPOQ", Field::School),
    ("PEOC", Field::Told("Période de l’original copié")),
    ("UTIL", Field::Told("Utilisation")),
    ("PUTI", Field::Told("Précisions sur l’utilisation")),
    ("PERU", Field::Told("Période d’utilisation")),
    ("MILU", Field::Told("Millésime d’utilisation")),
    ("TECH", Field::Making),
    ("DIMS", Field::Size),
    ("ETAT", Field::Note(NoteKind::Condition)),
    ("INSC", Field::Note(NoteKind::Inscription)),
    ("PINS", Field::Note(NoteKind::Inscription)),
    ("DESC", Field::Note(NoteKind::Description)),
    ("REPR", Field::Shown("Représentation")),
    ("PREP", Field::Shown("Précisions sur la représentation")),
    ("DREP", Field::Told("Date de la représentation")),
    ("SREP", Field::Told("Source de la représentation")),
    ("ONOM", Field::Told("Onomastique")),
    ("GENE", Field::Told("Genèse")),
    // It may tell who gave or sold.
    ("HIST", Field::Note(NoteKind::Provenance)),
    ("GEOHI", Field::Told("Géographie historique")),
    ("DECV", Field::Find),
    ("PDEC", Field::Find),
    ("LOCA", Field::Holder),
    ("STAT", Field::Acquisition),
    ("DACQ", Field::AcquisitionDate),
    ("DEPO", Field::Told("Dépôt")),
    ("DDPT", Field::Told("Date de dépôt")),
    ("ADPT", Field::Note(NoteKind::Provenance)),
    ("APTN", Field::Owners),
    ("EXPO", Field::Note(NoteKind::Exhibition)),
    ("BIBL", Field::Note(NoteKind::Bibliography)),
    ("COMM", Field::Told("Commentaires")),
    ("COPY", Field::Copyright),
    ("PHOT", Field::Credit),
    ("REFIM", Field::Pictures),
    ("WWW", Field::Links),
    ("LVID", Field::Links),
    ("REDA", Field::Staff),
    // Of use to the ministry alone.
    ("MUSEO", Field::Passed),
    ("NSDA", Field::Passed),
    ("REFMIS", Field::Passed),
    ("IMAGE", Field::Passed),
];

#[derive(Clone, Copy)]
enum Field {
    Id,
    Inventory,
    Kind,
    Name,
    Title,
    Makers,
    School,
    Places,
    Period,
    Year,
    Making,
    Size,
    Find,
    Holder,
    Acquisition,
    AcquisitionDate,
    Owners,
    Copyright,
    Credit,
    Pictures,
    Links,
    Staff,
    Passed,
    Note(NoteKind),
    /// A description under this heading.
    Shown(&'static str),
    /// Any other text, under this heading.
    Told(&'static str),
}

fn field(tag: &str) -> Option<Field> {
    let mut all = FIELDS.iter();
    all.find(|(name, _)| *name == tag).map(|(_, f)| *f)
}

fn is_tagged(text: &str) -> bool {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let tags = |l: &&str| field(l).is_some();
    lines.next() == Some("REF") && lines.skip(1).filter(tags).take(2).count() == 2
}

fn is_delimited(text: &str) -> bool {
    let first = text.lines().next().unwrap_or_default();
    let names: Vec<&str> = first
        .split(['|', '\t', ';', ','])
        .map(|n| n.trim().trim_matches('"'))
        .collect();
    ["REF", "INV", "DOMN"].iter().all(|n| names.contains(n))
}

/// Whether a text begins as one of the two forms does.
pub(crate) fn begins(text: &str) -> bool {
    is_tagged(text) || is_delimited(text)
}

/// What several exports of one museum say together. Once a notice is known to
/// Joconde, the software marks it (REFMIS) and exports only the fields that
/// changed since, an emptied one without content: alone, such a notice has lost
/// nearly everything.
#[derive(Debug, Default)]
pub struct Exports {
    /// The notices some export completes, by reference.
    marked: HashSet<String>,
    /// What is known of those by now.
    known: HashMap<String, Row>,
}

impl Exports {
    /// Notes what `input` completes. Every export of the folder is looked at
    /// before the first is read.
    pub fn look(&mut self, input: impl Read + Seek) -> Result<(), ReadError> {
        rows(input, &mut |row| {
            if value_of(&row, "REFMIS").is_some()
                && let Some(id) = value_of(&row, "REF")
            {
                self.marked.insert(id.to_owned());
            }
            ControlFlow::Continue(())
        })
    }

    /// The row with what the exports before it said.
    fn complete(&mut self, row: Row) -> Row {
        let Some(id) = value_of(&row, "REF").filter(|id| self.marked.contains(*id)) else {
            return row;
        };
        let id = id.to_owned();
        let whole = match self.known.remove(&id) {
            Some(mut before) if value_of(&row, "REFMIS").is_some() => {
                before.retain(|(tag, _)| row.iter().all(|(new, _)| new != tag));
                before.extend(row);
                before
            }
            _ => row,
        };
        self.known.insert(id, whole.clone());
        whole
    }
}

fn value_of<'a>(row: &'a Row, tag: &str) -> Option<&'a str> {
    let (_, values) = row.iter().find(|(name, _)| name == tag)?;
    values.first().map(|v| v.trim()).filter(|v| !v.is_empty())
}

/// Reads the notices of `input`, from its start, in either form. Those without
/// a reference are told of in the summary. The exports of one folder are read
/// from the oldest to the newest, with the same `exports`.
pub fn read(
    input: impl Read + Seek,
    exports: &mut Exports,
    sink: Sink<'_>,
) -> Result<ReadSummary, ReadError> {
    let mut out = ReadSummary::default();
    let mut position = 0;
    rows(input, &mut |row| {
        position += 1;
        let record = record(&exports.complete(row));
        if record.record.id.is_empty() {
            out.failed
                .push((position, "a notice without REF".to_owned()));
            return ControlFlow::Continue(());
        }
        out.read += 1;
        sink(record)
    })?;
    Ok(out)
}

fn rows(mut input: impl Read + Seek, give: table::RowSink) -> Result<(), ReadError> {
    let mut start = Vec::new();
    input.seek(SeekFrom::Start(0))?;
    input.by_ref().take(64 * 1024).read_to_end(&mut start)?;
    input.seek(SeekFrom::Start(0))?;
    if is_tagged(&table::decode_prefix(&start).unwrap_or_default()) {
        return tagged(input, give);
    }
    let layout = table::inspect(&mut input, FileKind::Csv, &Options::default())?;
    table::read(input, &layout, give).map(drop)
}

/// A line that has the look of a tag: one of a field added since would
/// otherwise be published as the end of the one before.
fn looks_like_a_tag(line: &str) -> bool {
    let mut bytes = line.bytes();
    (3..=7).contains(&line.len())
        && bytes.next().is_some_and(|b| b.is_ascii_uppercase())
        && bytes.all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

fn tagged(mut input: impl Read + Seek, give: table::RowSink) -> Result<(), ReadError> {
    let encoding = encoding_for(&mut input, &Options::default())?;
    let allowance = Allowance::new();
    let mut lines = BufReader::new(allowance.over(Decoded::new(input, encoding)));
    let mut row = Row::new();
    let mut line = String::new();
    loop {
        line.clear();
        let ended = lines.read_line(&mut line)? == 0;
        let told = line.trim();
        if ended || told == "//" {
            allowance.renew();
            let says = row.iter().any(|(_, values)| !values.is_empty());
            if says && give(std::mem::take(&mut row)).is_break() {
                return Ok(());
            }
            row.clear();
            if ended {
                return Ok(());
            }
            continue;
        }
        if told.is_empty() {
            continue;
        }
        // What follows a tag is its content, even "ARMAN" or "VASE".
        let waiting = row.last().is_some_and(|(_, values)| values.is_empty());
        if field(told).is_some() || (!waiting && looks_like_a_tag(told)) {
            row.push((told.to_owned(), Vec::new()));
        } else if let Some((_, values)) = row.last_mut() {
            match values.first_mut() {
                Some(text) => {
                    text.push('\n');
                    text.push_str(told);
                }
                None => values.push(told.to_owned()),
            }
        }
    }
}

fn text(value: &str) -> Text {
    Text::with_lang(value, Some("fr"))
}

fn concept(value: &str) -> Concept {
    Concept {
        labels: vec![text(value)],
        ..Concept::default()
    }
}

fn parts(value: &str, separators: &[char]) -> Vec<String> {
    let parts = value.split(separators).map(str::trim);
    parts.filter(|p| !p.is_empty()).map(str::to_owned).collect()
}

/// "Rouen (lieu de fabrication)": what stands before, and within.
fn bracketed(value: &str) -> Option<(&str, &str)> {
    let (before, inside) = value.strip_suffix(')')?.rsplit_once('(')?;
    Some((before.trim(), inside.trim()))
}

/// The same, or "1617 : vers".
fn precise(value: &str) -> (&str, Option<&str>) {
    let after_colon = || value.rsplit_once(" : ").map(|(a, b)| (a.trim(), b.trim()));
    match bracketed(value).or_else(after_colon) {
        Some((before, precision)) if !before.is_empty() => (before, Some(precision)),
        _ => (value, None),
    }
}

fn record(row: &Row) -> SourceRecord {
    let record = Record {
        domain: Domain::Museum,
        kind: Kind::Object,
        ..Record::default()
    };
    let mut out = SourceRecord::new(record, Visibility::Unknown);
    let mut periods = None;
    for (tag, values) in row {
        let value = values.join("\n");
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        match field(tag) {
            Some(Field::Period) => periods = Some(value.to_owned()),
            Some(field) => take(&mut out, tag, field, value),
            None => out.not_read(tag, "not a field of Joconde known here"),
        }
    }
    if let Some(value) = periods {
        period(&mut out.record, &value);
    }
    let r = &mut out.record;
    // Many objects have a name and no title.
    if r.titles.iter().all(|t| t.kind != TitleKind::Preferred)
        && let Some(first) = r.titles.first_mut()
    {
        first.kind = TitleKind::Preferred;
    }
    out
}

fn take(out: &mut SourceRecord, tag: &str, field: Field, value: &str) {
    let r = &mut out.record;
    // The sign stands for the end of a line.
    let whole = value.replace('#', "\n");
    let mut note = |kind, label: Option<&str>| {
        r.notes.push(Note {
            kind,
            text: text(&whole),
            label: label.map(str::to_owned),
        });
    };
    match field {
        Field::Id => value.clone_into(&mut r.id),
        Field::Inventory => {
            for (n, part) in parts(value, &[';']).iter().enumerate() {
                let (number, precision) = precise(part);
                r.identifiers.push(Identifier {
                    value: number.to_owned(),
                    kind: match n {
                        0 => IdentifierKind::Inventory,
                        _ => IdentifierKind::Other,
                    },
                    source: precision.map(str::to_owned),
                });
            }
        }
        Field::Kind => {
            let mut whole = true;
            for part in parts(value, &[';', '#', '\n']) {
                let (name, precision) = precise(&part);
                // "tasse ; 6 ; soucoupe ; 6"
                let is_name = name.chars().any(char::is_alphabetic);
                whole &= is_name && precision.is_none();
                if is_name {
                    r.types.push(concept(name));
                }
            }
            if !whole {
                note(NoteKind::Other, Some("Dénomination"));
            }
        }
        Field::Name => {
            for part in parts(value, &[';', '#', '\n']) {
                r.titles.push(Title {
                    text: text(&part),
                    kind: TitleKind::Alternative,
                });
            }
        }
        Field::Title => {
            for (n, part) in parts(value, &[';', '#', '\n']).iter().enumerate() {
                let (name, precision) = precise(part);
                let told = precision.map(fold).filter(|p| p.contains("titre"));
                let (name, kind) = match &told {
                    Some(p) if p.contains("ancien") => (name, TitleKind::Former),
                    Some(p) if p.contains("traduit") => (name, TitleKind::Translated),
                    Some(_) if n > 0 => (name, TitleKind::Alternative),
                    Some(_) => (name, TitleKind::Preferred),
                    // "Rouen : le port"
                    None if n > 0 => (part.as_str(), TitleKind::Alternative),
                    None => (part.as_str(), TitleKind::Preferred),
                };
                r.titles.push(Title {
                    text: text(name),
                    kind,
                });
            }
        }
        Field::Makers => makers(r, value),
        Field::School => {
            let making = r.event_mut(EventKind::Production);
            let parts = parts(value, &[';', '#', '\n']);
            making.cultures.extend(parts.iter().map(|p| concept(p)));
        }
        Field::Places => places(r, value),
        Field::Period => {}
        Field::Year => r.event_mut(EventKind::Production).date = Some(years(&whole)),
        Field::Making => making(r, value),
        Field::Size => r.dimensions.push(Dimension {
            display: Some(text(&whole)),
            ..Dimension::default()
        }),
        // A place, a site, who found it and when, in one field: it is opened
        // or withheld as a whole.
        Field::Find => r.event_mut(EventKind::Find).descriptions.push(text(&whole)),
        Field::Holder => {
            let name = parts(value, &[';']).join(", ");
            r.holder = Some(Agent {
                names: vec![text(&name)],
                kind: AgentKind::Group,
                ..Agent::default()
            });
        }
        Field::Acquisition => {
            let label = parts(value, &[';']).join(" ; ");
            r.event_mut(EventKind::Acquisition).label = Some(concept(&label));
        }
        Field::AcquisitionDate => {
            // "1905 : date d'acquisition ; 1907 : entrée matérielle"
            let first = parts(value, &[';', '#', '\n']);
            let first = first.first().map_or("", String::as_str);
            let end = first.find(|c: char| !(c.is_ascii_digit() || " /-.".contains(c)));
            let bare = first[..end.unwrap_or(first.len())].trim();
            let date = DateSpan::parse(bare);
            r.event_mut(EventKind::Acquisition).date = Some(DateSpan {
                display: Some(text(&whole)),
                ..date
            });
        }
        Field::Owners => {
            let event = r.event_mut(EventKind::Provenance);
            event.participations.push(Participation {
                agent: Agent {
                    names: vec![text(&whole)],
                    ..Agent::default()
                },
                role: Role::PreviousOwner,
                ..Participation::default()
            });
        }
        Field::Copyright => r.rights.push(Right {
            scope: RightScope::Metadata,
            statement: Some(text(&whole)),
            ..Right::default()
        }),
        Field::Credit => r.rights.push(Right {
            scope: RightScope::Image,
            credit: Some(text(&whole)),
            ..Right::default()
        }),
        Field::Pictures => {
            for part in parts(value, &[';', '\n']) {
                // "M016207_2004-03-1_P.JPG,DS1,,2004-03-1.jpg": the last one
                // is the museum's own, unless it gave the first.
                let mut names = part.split(',').map(str::trim);
                let first = names.next().unwrap_or_default();
                let own = names.next_back().filter(|n| !n.is_empty());
                r.media.push(Media {
                    url: own.unwrap_or(first).to_owned(),
                    kind: MediaKind::LocalFile,
                    ..Media::default()
                });
            }
        }
        Field::Links => {
            let (pages, others): (Vec<String>, Vec<String>) = parts(value, &[';', '\n'])
                .into_iter()
                .partition(|part| ids::is_web(part));
            r.media.extend(pages.into_iter().map(|url| Media {
                url,
                kind: MediaKind::Page,
                ..Media::default()
            }));
            if !others.is_empty() {
                out.not_read(tag, "not an address on the web");
            }
        }
        Field::Staff => out.withhold(SensitiveKind::Other, tag),
        Field::Passed => {}
        Field::Note(kind) => note(kind, None),
        Field::Shown(label) => note(NoteKind::Description, Some(label)),
        Field::Told(label) => note(NoteKind::Other, Some(label)),
    }
}

/// What someone did, when it made the thing.
const MAKING: &[&str] = &[
    "affichiste",
    "architecte",
    "armurier",
    "auteur",
    "brodeur",
    "bronzier",
    "carrossier",
    "cartographe",
    "ceramiste",
    "ciseleur",
    "couturier",
    "createur",
    "decorateur",
    "dessinateur",
    "dinandier",
    "doreur",
    "ebeniste",
    "emailleur",
    "fabricant",
    "faiencier",
    "ferronnier",
    "fondeur",
    "graveur",
    "horloger",
    "illustrateur",
    "imagier",
    "inventeur",
    "joaillier",
    "lithographe",
    "luthier",
    "maitre",
    "manufacture",
    "marqueteur",
    "medailleur",
    "menuisier",
    "miniaturiste",
    "modeleur",
    "orfevre",
    "ornemaniste",
    "peintre",
    "plasticien",
    "porcelainier",
    "potier",
    "relieur",
    "sculpteur",
    "styliste",
    "tailleur",
    "tapissier",
    "tisserand",
    "tourneur",
    "verrier",
];

fn role(word: &str) -> Role {
    let folded = fold(word);
    let first = folded.split([' ', ',']).next().unwrap_or_default();
    match first {
        "photographe" => Role::Photographer,
        "editeur" => Role::Publisher,
        "imprimeur" => Role::Printer,
        "commanditaire" => Role::Commissioner,
        _ if MAKING.contains(&first) => Role::Creator,
        _ => Role::Other,
    }
}

/// "1594-1665", "1809-?", "vers 1790-1862": a birth and a death, but not
/// "actif 1820-1840".
fn life(inside: &str) -> Option<(DateSpan, DateSpan)> {
    let (birth, death) = inside.split_once('-')?;
    let is_life = !fold(inside).starts_with("actif") && inside.bytes().any(|b| b.is_ascii_digit());
    let read = |side: &str| DateSpan::parse(side.trim());
    is_life.then(|| (read(birth), read(death)))
}

/// Ties what is said of an author to them: a role, or a reserve.
fn qualify(maker: &mut Participation, said: &str) {
    if let Some((attribution, certainty)) = mapping::reserve(said) {
        maker.attribution = attribution;
        maker.certainty = certainty;
        maker.attribution_label = Some(text(said));
        return;
    }
    let first = maker.role_label.take();
    let before = first.as_ref().and_then(|c| c.labels.first());
    let whole = match before {
        Some(before) => format!("{}, {said}", before.value),
        None => {
            maker.role = role(said);
            said.to_owned()
        }
    };
    maker.role_label = Some(concept(&whole));
}

fn makers(r: &mut Record, value: &str) {
    let mut found: Vec<Participation> = Vec::new();
    for part in parts(value, &[';', '#', '\n']) {
        // Names begin with a capital; what follows one without is of them.
        let is_small = part.chars().next().is_some_and(char::is_lowercase);
        let is_alone =
            is_small && bracketed(&part).is_none() && !fold(&part).starts_with("anonyme");
        let is_said = is_alone && !part.chars().any(char::is_uppercase);
        if let Some(last) = found.last_mut().filter(|_| is_said) {
            qualify(last, &part);
            continue;
        }
        let (mut name, mut said) = (part.as_str(), Vec::new());
        if let Some((before, after)) = part.rsplit_once(" : ") {
            name = before.trim();
            said.push(after.trim());
        }
        let mut dates = None;
        while let Some((before, inside)) = bracketed(name).filter(|(b, _)| !b.is_empty()) {
            name = before;
            match life(inside) {
                Some(both) => dates = Some(both),
                None => said
                    .splice(0..0, inside.split(',').map(str::trim))
                    .for_each(drop),
            }
        }
        let (name, reserve) = mapping::qualified(name);
        let mut maker = Participation {
            agent: Agent {
                names: vec![Text::new(name)],
                ..Agent::default()
            },
            role: Role::Creator,
            ..Participation::default()
        };
        if let Some((birth, death)) = dates {
            maker.agent.birth = Some(birth).filter(DateSpan::has_bounds);
            maker.agent.death = Some(death).filter(DateSpan::has_bounds);
        }
        if let Some((attribution, certainty, label)) = reserve {
            maker.attribution = attribution;
            maker.certainty = certainty;
            maker.attribution_label = Some(text(&label));
        }
        for one in said.into_iter().filter(|s| !s.is_empty()) {
            qualify(&mut maker, one);
        }
        found.push(maker);
    }
    for maker in found {
        let kind = match maker.role {
            Role::Publisher | Role::Printer => EventKind::Publication,
            _ => EventKind::Production,
        };
        r.event_mut(kind).participations.push(maker);
    }
}

fn places(r: &mut Record, value: &str) {
    let of_2021 = !value.contains(['#', '\n']) && value.contains(',');
    let separators: &[char] = if of_2021 { &[';'] } else { &['#', '\n'] };
    for part in parts(value, separators) {
        let (name, precision) = match bracketed(&part) {
            Some((name, said)) if !name.is_empty() => (name, Some(fold(said))),
            _ => (part.as_str(), None),
        };
        let says = |words: &[&str]| {
            let said = precision.as_deref().unwrap_or_default();
            words.iter().any(|w| said.contains(w))
        };
        // Where it served is not where it was made.
        let kind = match says(&["utilis", "destination"]) {
            true => EventKind::Use,
            false => EventKind::Production,
        };
        let known = kind == EventKind::Use || says(&["creation", "execution", "fabrication"]);
        let name = if known { name } else { part.as_str() };
        r.event_mut(kind).places.push(Place {
            names: vec![text(&parts(name, &[';']).join(", "))],
            ..Place::default()
        });
    }
}

/// One span from the first of several dates to the last, shown as written.
fn spanning(whole: &str, dates: &[DateSpan]) -> DateSpan {
    let every = !dates.is_empty() && dates.iter().all(DateSpan::has_bounds);
    let begins = dates.iter().filter_map(|d| d.begin.or(d.end));
    let ends = dates.iter().filter_map(|d| d.end.or(d.begin));
    let begin = begins.min_by_key(|p| p.first_key()).filter(|_| every);
    let end = ends.max_by_key(|p| p.last_key()).filter(|_| every);
    DateSpan {
        approximate: dates.iter().any(|d| d.approximate),
        ..DateSpan::stated(Some(text(whole)), begin, end)
    }
}

/// "1850-1860", "1617 : vers", "1803 : date de début ; 1810 : date de fin".
fn years(value: &str) -> DateSpan {
    let parts = parts(value, &[';', '\n']);
    let dates: Vec<DateSpan> = parts
        .iter()
        .map(|part| match precise(part) {
            (year, Some(said)) if !fold(said).starts_with("date") => {
                DateSpan::parse(format!("{said} {year}").as_str())
            }
            (year, _) => DateSpan::parse(year),
        })
        .collect();
    match dates.as_slice() {
        [one] => DateSpan {
            display: Some(text(value)),
            ..one.clone()
        },
        _ => spanning(value, &dates),
    }
}

/// The century dates the thing when no year does.
fn period(r: &mut Record, value: &str) {
    let making = r.event_mut(EventKind::Production);
    let mut parts = parts(value, &[';', '#', '\n']);
    if making.date.is_some() {
        making.cultures.extend(parts.iter().map(|p| concept(p)));
        return;
    }
    let doubted = parts.pop_if(|p| matches!(fold(p).as_str(), "incertain" | "?"));
    let dates: Vec<DateSpan> = parts.iter().map(|p| DateSpan::parse(p.as_str())).collect();
    let mut date = spanning(&value.replace('#', "\n"), &dates);
    if doubted.is_some() || dates.iter().any(|d| d.certainty == Certainty::Uncertain) {
        date.certainty = Certainty::Uncertain;
    }
    making.date = Some(date);
}

/// The first letters of what is done to a material.
const DONE: &[&str] = &[
    "argent",
    "assembl",
    "brod",
    "burin",
    "cis",
    "coul",
    "cous",
    "cuit",
    "decoup",
    "dor",
    "eau-forte",
    "emaill",
    "estamp",
    "fond",
    "forg",
    "grav",
    "imprim",
    "impression",
    "incis",
    "lithographi",
    "marquet",
    "martel",
    "model",
    "moul",
    "peint",
    "perc",
    "photograph",
    "poli",
    "pein",
    "sculpt",
    "sertis",
    "taill",
    "technique",
    "teint",
    "tiss",
    "tirage",
    "tourn",
    "tress",
    "vern",
];

/// "ivoire (gravé) ; laiton (argenté, gravé)", "ivoire ; gravé#laiton ;
/// argenté", or "peinture à l'huile ; toile".
fn making(r: &mut Record, value: &str) {
    let mut add = |name: &str| {
        let folded = fold(name);
        // "doré", but not "or"; "argenté", but not "argent".
        let is_done = DONE.iter().any(|d| folded.starts_with(d)) && folded != "argent";
        let list = match is_done {
            true => &mut r.techniques,
            false => &mut r.materials,
        };
        let new = concept(name);
        if !list.contains(&new) {
            list.push(new);
        }
    };
    for part in parts(value, &[';', '#', '\n']) {
        match bracketed(&part) {
            Some((name, inside)) if !name.is_empty() => {
                let done = |w: &&str| DONE.iter().any(|d| fold(w).starts_with(d));
                let inside = || inside.split(',').map(str::trim).filter(|w| !w.is_empty());
                if inside().all(|w| done(&w)) {
                    add(name);
                    inside().for_each(&mut add);
                } else {
                    // "papier (bleu)" is one material.
                    add(&part);
                }
            }
            _ => add(&part),
        }
    }
}
