//! A row into a record, as a mapping says.

use super::{Column, Mapping, Target, values};
use crate::{ids, lang, table::Row, text::fold};
use silene_model::*;

/// The record of one row. Without a column for [`Target::Id`], its inventory
/// or call number is its key; a row without a key gets none, and the policy
/// refuses it.
pub fn apply(row: &Row, mapping: &Mapping) -> SourceRecord {
    let kind = match mapping.domain {
        Domain::Library => Kind::Publication,
        Domain::Archive => Kind::ArchivalUnit,
        Domain::Photo => Kind::Image,
        _ => Kind::Object,
    };
    let record = Record {
        domain: mapping.domain,
        kind,
        ..Record::default()
    };
    let mut reading = Reading {
        out: SourceRecord::new(record, Visibility::Unknown),
        photo: mapping.domain == Domain::Photo,
        ..Reading::default()
    };
    for (path, cells) in row {
        let Some(column) = mapping.columns.get(path) else {
            reading.out.not_read(path, "no column of the mapping");
            continue;
        };
        if let Some(kind) = column.target.withheld() {
            reading.out.withhold(kind, path);
            continue;
        }
        for value in split(cells, column) {
            reading.take(path, value, column, mapping);
        }
    }
    let has = |t| mapping.columns.values().any(|c| c.target == t);
    // A row where a column of visibility is empty, or missing, does not say it
    // is public, whatever the others say.
    let says = |path: &String| {
        let cells = row.iter().filter(|(name, _)| name == path);
        let mut cells = cells.flat_map(|(_, cells)| cells);
        cells.any(|cell| !cell.trim().is_empty())
    };
    let mut deciding = mapping.columns.iter();
    let silent = deciding.any(|(path, c)| c.target == Target::Visibility && !says(path));
    if silent && !matches!(reading.out.visibility, Visibility::Hidden(_)) {
        reading.out.visibility = Visibility::Hidden("its visibility is not given".to_owned());
    }
    reading.finish(has(Target::Id))
}

fn split<'a>(cells: &'a [String], column: &'a Column) -> impl Iterator<Item = &'a str> {
    let separator = column.separator.as_deref().filter(|s| !s.is_empty());
    let parts = cells.iter().flat_map(move |cell| match separator {
        Some(separator) => cell.split(separator).collect::<Vec<_>>(),
        None => vec![cell.as_str()],
    });
    parts.map(str::trim).filter(|v| !v.is_empty())
}

#[derive(Default)]
struct Reading {
    out: SourceRecord,
    photo: bool,
    /// The authors, with the number of their column: "2" for "auteur_2".
    authors: Vec<(String, Participation)>,
    /// Number, path and text of each qualifier.
    qualifiers: Vec<(String, String, String)>,
    birth: Option<(String, DateSpan)>,
    death: Option<(String, DateSpan)>,
    begin: Option<DateSpan>,
    end: Option<DateSpan>,
    periods: Vec<Text>,
    latitude: Option<f64>,
    longitude: Option<f64>,
    position: Option<(f64, f64)>,
    work: Right,
    image: Right,
}

fn concept(text: Text) -> Concept {
    Concept {
        labels: vec![text],
        ids: Vec::new(),
        ..Concept::default()
    }
}

fn place(text: Text) -> Place {
    Place {
        names: vec![text],
        ..Place::default()
    }
}

fn agent(text: Text) -> Agent {
    Agent {
        names: vec![text],
        ..Agent::default()
    }
}

fn participation(name: Text, role: Role) -> Participation {
    Participation {
        agent: agent(name),
        role,
        ..Participation::default()
    }
}

/// The last number in a path: what ties "precision_auteur_2" to "auteur_2".
fn number_of(path: &str) -> String {
    let digit = |c: char| c.is_ascii_digit();
    let to_end = path.trim_end_matches(|c| !digit(c));
    let start = to_end.trim_end_matches(digit).len();
    to_end[start..].trim_start_matches('0').to_owned()
}

fn is_of_a_picture(path: &str) -> bool {
    let path = fold(path);
    ["photo", "image", "bild", "foto", "imag", "thumbnail"]
        .iter()
        .any(|word| path.contains(word))
}

/// A bound of a span as software exports it: "12e siècle : entre", "1797.0".
fn bound(value: &str) -> DateSpan {
    DateSpan::parse(values::bare_date(value))
}

impl Reading {
    fn take(&mut self, path: &str, value: &str, column: &Column, mapping: &Mapping) {
        let text = Text::with_lang(value, column.language.as_deref());
        let r = &mut self.out.record;
        let label = || column.label.clone().unwrap_or_else(|| path.to_owned());
        let mut note = |kind, label: Option<String>| {
            r.notes.push(Note {
                kind,
                text: text.clone(),
                label,
            });
        };
        match column.target {
            Target::Ignore => {}
            Target::Extra => r.extra.entry(label()).or_default().push(text),
            Target::Visibility => {
                // One value that hides is enough.
                if !mapping.opens(column, value) {
                    let why = format!("{path} does not say it is public");
                    self.out.visibility = Visibility::Hidden(why);
                } else if self.out.visibility == Visibility::Unknown {
                    self.out.visibility = Visibility::Public;
                }
            }
            Target::Modified => match value.get(..10).and_then(Point::parse_iso) {
                Some(_) => r.modified = Some(value.replacen(' ', "T", 1)),
                None => self.out.not_read(path, "not an ISO 8601 date"),
            },

            Target::Id if r.id.is_empty() => value.clone_into(&mut r.id),
            Target::Id | Target::OtherIdentifier => {
                let mut id = ids::told(value, IdentifierKind::Other);
                id.source = (column.target == Target::OtherIdentifier).then(label);
                r.identifiers.push(id);
            }
            Target::Inventory | Target::CallNumber => r.identifiers.push(Identifier {
                value: value.to_owned(),
                kind: match column.target {
                    Target::Inventory => IdentifierKind::Inventory,
                    _ => IdentifierKind::CallNumber,
                },
                source: None,
            }),
            Target::Isbn | Target::Issn | Target::Ark | Target::Doi => {
                let kind = match column.target {
                    Target::Isbn => IdentifierKind::Isbn,
                    Target::Issn => IdentifierKind::Issn,
                    Target::Ark => IdentifierKind::Ark,
                    _ => IdentifierKind::Doi,
                };
                let id = ids::identify(value, IdentifierKind::Other);
                if id.kind == kind {
                    r.identifiers.push(id);
                } else {
                    let reason = format!("not a valid {}", column.target.name());
                    self.out.not_read(path, reason);
                }
            }

            Target::Title
            | Target::Subtitle
            | Target::AlternativeTitle
            | Target::FormerTitle
            | Target::TranslatedTitle => {
                let first = r.titles.iter().all(|t| t.kind != TitleKind::Preferred);
                let kind = match column.target {
                    Target::Title if first => TitleKind::Preferred,
                    Target::Subtitle => TitleKind::Subtitle,
                    Target::FormerTitle => TitleKind::Former,
                    Target::TranslatedTitle => TitleKind::Translated,
                    _ => TitleKind::Alternative,
                };
                r.titles.push(Title { text, kind });
            }
            Target::Type => r.types.push(concept(text)),

            Target::Creator => self.author(path, text, Role::Creator),
            Target::Photographer => self.author(path, text, Role::Photographer),
            Target::CreatorAttribution => {
                let named = (number_of(path), path.to_owned(), value.to_owned());
                self.qualifiers.push(named);
            }
            Target::CreatorBirth => self.birth = Some((path.to_owned(), DateSpan::parse(text))),
            Target::CreatorDeath => self.death = Some((path.to_owned(), DateSpan::parse(text))),
            Target::Contributor
            | Target::OtherAgent
            | Target::Publisher
            | Target::Printer
            | Target::Commissioner
            | Target::Finder
            | Target::PreviousOwner => {
                let (kind, role) = match column.target {
                    Target::Contributor => (EventKind::Production, Role::Contributor),
                    Target::Publisher => (EventKind::Publication, Role::Publisher),
                    Target::Printer => (EventKind::Publication, Role::Printer),
                    Target::Commissioner => (EventKind::Production, Role::Commissioner),
                    Target::Finder => (EventKind::Find, Role::Finder),
                    Target::PreviousOwner => (EventKind::Provenance, Role::PreviousOwner),
                    _ => (EventKind::Production, Role::Other),
                };
                let mut part = participation(text, role);
                if column.target == Target::OtherAgent {
                    part.role_label = Some(Concept::label(label()));
                }
                r.event_mut(kind).participations.push(part);
            }

            Target::CreationDate => self.date(path, EventKind::Production, text),
            Target::PublicationDate => self.date(path, EventKind::Publication, text),
            Target::CaptureDate => self.date(path, EventKind::Capture, text),
            Target::AcquisitionDate => self.date(path, EventKind::Acquisition, text),
            Target::FindDate => self.date(path, EventKind::Find, text),
            Target::CreationDateBegin => self.begin = Some(bound(value)),
            Target::CreationDateEnd => self.end = Some(bound(value)),
            Target::Period => self.periods.push(text),
            Target::Culture => {
                let making = r.event_mut(EventKind::Production);
                making.cultures.push(concept(text));
            }
            Target::CreationPlace
            | Target::PublicationPlace
            | Target::FindPlace
            | Target::CapturePlace => {
                let kind = match column.target {
                    Target::CreationPlace => EventKind::Production,
                    Target::PublicationPlace => EventKind::Publication,
                    Target::FindPlace => EventKind::Find,
                    _ => EventKind::Capture,
                };
                r.event_mut(kind).places.push(place(text));
            }
            Target::AcquisitionMethod => {
                r.event_mut(EventKind::Acquisition).label = Some(concept(text));
            }
            Target::Provenance => note(NoteKind::Provenance, None),

            Target::Material => r.materials.push(concept(text)),
            Target::Technique => r.techniques.push(concept(text)),
            Target::Dimensions => r.dimensions.push(Dimension {
                display: Some(text),
                ..Dimension::default()
            }),
            Target::Height
            | Target::Width
            | Target::Depth
            | Target::Length
            | Target::Diameter
            | Target::Weight => r.dimensions.push(dimension(column, value)),
            Target::Extent => note(NoteKind::Extent, None),
            Target::Description => note(NoteKind::Description, column.label.clone()),
            Target::Abstract => note(NoteKind::Abstract, None),
            Target::Inscription => note(NoteKind::Inscription, None),
            Target::Bibliography => note(NoteKind::Bibliography, None),
            Target::Exhibition => note(NoteKind::Exhibition, None),
            Target::TableOfContents => note(NoteKind::TableOfContents, None),
            Target::Note => note(NoteKind::Other, Some(label())),
            Target::Condition => note(NoteKind::Condition, None),
            Target::InternalNote => note(NoteKind::Internal, Some(label())),

            Target::Subject => r.subjects.push(Subject::concept(concept(text))),
            Target::PersonShown => r.subjects.push(Subject {
                kind: SubjectKind::Agent { agent: agent(text) },
                depicted: true,
            }),
            Target::PlaceShown => r.subjects.push(Subject {
                kind: SubjectKind::Place { place: place(text) },
                depicted: true,
            }),
            Target::Language => match lang::bcp47(value) {
                Some(tag) if r.languages.contains(&tag) => {}
                Some(tag) => r.languages.push(tag),
                None => self.out.not_read(path, "not a language known here"),
            },
            Target::Collection => r.collections.push(concept(text)),
            Target::Series => r.edition.get_or_insert_default().series.push(text),
            Target::Edition => r.edition.get_or_insert_default().statement = Some(text),
            Target::Level => r.archival.get_or_insert_default().level = Some(value.to_owned()),
            Target::PartOf => r.relations.push(Relation::PartOf {
                link: Link {
                    label: Some(text),
                    ..Link::default()
                },
            }),
            Target::Holder => r.holder = Some(agent(text)),
            Target::OnDisplay => match fold(value).as_str() {
                "0" | "false" | "no" | "non" | "nein" | "non expose" | "not on view"
                | "not on display" | "nicht ausgestellt" | "no expuesto" | "non esposto" => {}
                "1" | "true" | "yes" | "oui" | "ja" | "si" => {
                    r.on_display = Some(Text::new(label()));
                }
                _ => r.on_display = Some(text),
            },

            Target::Image
            | Target::Thumbnail
            | Target::Document
            | Target::Page
            | Target::IiifManifest => {
                let kind = match column.target {
                    _ if !ids::is_web(value) && values::is_picture_name(value) => {
                        // Beside the table: the source looks for it.
                        MediaKind::LocalFile
                    }
                    _ if !ids::is_web(value) => {
                        self.out.not_read(path, "not an address on the web");
                        return;
                    }
                    Target::Image => MediaKind::Image,
                    Target::Thumbnail => MediaKind::Thumbnail,
                    Target::Document => MediaKind::Document,
                    Target::Page => MediaKind::Page,
                    _ => MediaKind::IiifManifest,
                };
                r.media.push(Media {
                    url: value.to_owned(),
                    kind,
                    ..Media::default()
                });
            }

            Target::Rights | Target::Licence | Target::Credit | Target::RightsHolder => {
                self.right(path, value, text, column.target);
            }

            Target::Coordinates => match position(value) {
                Some(position) => self.position = Some(position),
                None => self.out.withhold(SensitiveKind::Other, path),
            },
            Target::Latitude | Target::Longitude => {
                let most = match column.target {
                    Target::Latitude => 90.0,
                    _ => 180.0,
                };
                let read = values::degrees(value).filter(|d| d.abs() <= most);
                match column.target {
                    _ if read.is_none() => self.out.withhold(SensitiveKind::Other, path),
                    Target::Latitude => self.latitude = read,
                    _ => self.longitude = read,
                }
            }
            // Withheld before their values are looked at.
            Target::Insurance
            | Target::Price
            | Target::Storage
            | Target::LoanTerms
            | Target::Contact
            | Target::Patron
            | Target::Confidential => {}
        }
    }

    fn author(&mut self, path: &str, text: Text, role: Role) {
        let (name, reserve) = values::qualified(&text.value);
        let name = Text {
            value: name,
            lang: text.lang,
        };
        let mut part = participation(name, role);
        if let Some((attribution, certainty, label)) = reserve {
            part.attribution = attribution;
            part.certainty = certainty;
            part.attribution_label = Some(Text::new(label));
        }
        self.authors.push((number_of(path), part));
    }

    fn date(&mut self, path: &str, kind: EventKind, text: Text) {
        let event = self.out.record.event_mut(kind);
        if event.date.is_some() {
            self.out.not_read(path, "a second date of the same event");
            return;
        }
        event.date = Some(match Point::parse_iso(&text.value) {
            Some(day) => DateSpan::stated(Some(text), Some(day), Some(day)),
            None => DateSpan::parse(text),
        });
    }

    fn right(&mut self, path: &str, value: &str, text: Text, target: Target) {
        let right = match self.photo || is_of_a_picture(path) {
            true => &mut self.image,
            false => &mut self.work,
        };
        match target {
            Target::Credit if right.credit.is_none() => right.credit = Some(text),
            Target::RightsHolder if right.holder.is_none() => right.holder = Some(agent(text)),
            Target::Credit | Target::RightsHolder => self.out.not_read(path, "a second one"),
            _ => {
                let uri = values::licence(value);
                let bare = uri.as_deref() == Some(value);
                if right.uri.is_none() {
                    right.uri = uri;
                }
                match &mut right.statement {
                    _ if bare => {}
                    Some(held) => held.value = format!("{}\n{value}", held.value),
                    empty => *empty = Some(text),
                }
            }
        }
    }

    fn finish(mut self, has_id: bool) -> SourceRecord {
        self.attribute();
        for (life, is_birth) in [(self.birth.take(), true), (self.death.take(), false)] {
            let Some((path, date)) = life else { continue };
            match self.authors.as_mut_slice() {
                [(_, only)] if is_birth => only.agent.birth = Some(date),
                [(_, only)] => only.agent.death = Some(date),
                _ => self.out.not_read(path, "not one author it could be of"),
            }
        }
        let r = &mut self.out.record;
        for (_, part) in self.authors {
            let kind = match part.role {
                Role::Photographer if self.photo => EventKind::Capture,
                _ => EventKind::Production,
            };
            r.event_mut(kind).participations.push(part);
        }
        if self.begin.is_some() || self.end.is_some() {
            let making = r.event_mut(EventKind::Production);
            making.date = Some(between(self.begin, self.end, making.date.take()));
        }
        for text in self.periods {
            let making = r.event_mut(EventKind::Production);
            let date = DateSpan::parse(text.clone());
            if making.date.is_none() && date.has_bounds() {
                making.date = Some(date);
            } else {
                making.cultures.push(concept(text));
            }
        }
        let position = self.position.or(self.latitude.zip(self.longitude));
        if let Some(position) = position {
            let kind = match self.photo {
                true => EventKind::Capture,
                false => EventKind::Find,
            };
            let places = &mut r.event_mut(kind).places;
            if places.is_empty() {
                places.push(Place::default());
            }
            places[0].coordinates = Some(position);
        }
        let empty = Right::default();
        for (right, scope) in [
            (self.work, RightScope::Work),
            (self.image, RightScope::Image),
        ] {
            if right != empty {
                r.rights.push(Right { scope, ..right });
            }
        }
        if !has_id {
            let kinds = [IdentifierKind::Inventory, IdentifierKind::CallNumber];
            let own = kinds
                .iter()
                .find_map(|kind| r.identifiers.iter().find(|i| i.kind == *kind));
            r.id = own.map(|i| i.value.clone()).unwrap_or_default();
        }
        self.out
    }

    /// Ties each qualifier to the author of the same number, to all when there
    /// is none such: better a doubt too many than a false author.
    fn attribute(&mut self) {
        for (number, path, value) in std::mem::take(&mut self.qualifiers) {
            let (attribution, certainty) = values::attribution(&value);
            let paired = self.authors.iter().any(|(n, _)| *n == number);
            let mut used = false;
            for (n, part) in &mut self.authors {
                if (paired && *n != number) || part.attribution_label.is_some() {
                    continue;
                }
                part.attribution = attribution;
                part.certainty = certainty;
                part.attribution_label = Some(Text::new(value.clone()));
                used = true;
            }
            if !used {
                self.out.not_read(path, "no author it could be of");
            }
        }
    }
}

/// The span two columns bound, shown as a third one says if there is one.
fn between(begin: Option<DateSpan>, end: Option<DateSpan>, shown: Option<DateSpan>) -> DateSpan {
    let texts: Vec<String> = [&begin, &end]
        .into_iter()
        .flatten()
        .filter_map(|d| d.display.as_ref().map(|t| t.value.clone()))
        .collect();
    let own = shown.and_then(|d| d.display);
    let display = own.unwrap_or_else(|| Text::new(texts.join(" – ")));
    let approximate = [&begin, &end].into_iter().flatten().any(|d| d.approximate);
    let doubted = |d: &DateSpan| d.certainty == Certainty::Uncertain;
    let doubted = [&begin, &end].into_iter().flatten().any(doubted);
    let mut span = DateSpan::stated(
        Some(display),
        begin.and_then(|d| d.begin),
        end.and_then(|d| d.end),
    );
    span.approximate = approximate;
    if doubted {
        span.certainty = Certainty::Uncertain;
    }
    // Exchanged or mistaken: only the text is left.
    if let (Some(b), Some(e)) = (span.begin, span.end)
        && b.first_key() > e.last_key()
    {
        (span.begin, span.end) = (None, None);
    }
    span
}

/// "48.85, 2.35", as one cell gives both.
fn position(value: &str) -> Option<(f64, f64)> {
    let (latitude, longitude) = value
        .trim_matches(['(', ')', '[', ']', ' '])
        .split_once(',')?;
    let (latitude, longitude) = (values::degrees(latitude)?, values::degrees(longitude)?);
    (latitude.abs() <= 90.0 && longitude.abs() <= 180.0).then_some((latitude, longitude))
}

fn dimension(column: &Column, value: &str) -> Dimension {
    let (label, aat) = match column.target {
        Target::Height => ("height", 300_055_644),
        Target::Width => ("width", 300_055_647),
        Target::Depth => ("depth", 300_072_633),
        Target::Length => ("length", 300_055_645),
        Target::Diameter => ("diameter", 300_055_624),
        _ => ("weight", 300_056_240),
    };
    let (figure, own) = values::measure(value).unzip();
    let own = own.flatten();
    let unit = own.map(str::to_owned).or_else(|| column.unit.clone());
    let display = match &unit {
        Some(unit) if own.is_none() => format!("{value} {unit}"),
        _ => value.to_owned(),
    };
    Dimension {
        kind: Concept {
            labels: vec![Text::with_lang(label, Some("en"))],
            ids: vec![format!("http://vocab.getty.edu/aat/{aat}")],
            ..Concept::default()
        },
        unit: unit.filter(|_| figure.is_some()),
        value: figure,
        part: None,
        display: Some(Text::new(display)),
    }
}
