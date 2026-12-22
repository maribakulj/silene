//! The columns of a table, or the fields of an unknown interface: what Silene
//! proposes, and what the person says they hold.

use super::{
    draft::Draft,
    view::{Fields, Page},
};
use minijinja::{Value, context};
use silene_formats::{
    mapping::{Column, Confidence, Target},
    table::Row,
};
use silene_sources::config::{Kind, Source};
use std::collections::BTreeSet;

const EXAMPLES: usize = 3;
/// More answers than this, and the column does not say what is public.
const MOST_VALUES: usize = 30;

/// The targets, as a person would look for them.
#[rustfmt::skip]
const GROUPS: &[(&str, &[Target])] = {
    use Target::*;
    &[
        ("names", &[Title, Subtitle, AlternativeTitle, FormerTitle, TranslatedTitle, Type]),
        ("numbers", &[Id, Inventory, CallNumber, Isbn, Issn, Ark, Doi, OtherIdentifier]),
        ("people", &[
            Creator, CreatorAttribution, CreatorBirth, CreatorDeath, Photographer, Contributor,
            Publisher, Printer, Commissioner, Finder, OtherAgent,
        ]),
        ("dates", &[
            CreationDate, CreationDateBegin, CreationDateEnd, PublicationDate, CaptureDate,
            AcquisitionDate, FindDate, Period, Modified,
        ]),
        ("places", &[
            CreationPlace, PublicationPlace, CapturePlace, FindPlace, PlaceShown, Culture,
            AcquisitionMethod, Provenance,
        ]),
        ("matter", &[
            Material, Technique, Dimensions, Height, Width, Depth, Length, Diameter, Weight, Extent,
        ]),
        ("texts", &[
            Description, Abstract, Inscription, Bibliography, Exhibition, TableOfContents, Note,
        ]),
        ("about", &[
            Subject, PersonShown, Language, Collection, Series, Edition, Level, PartOf, Holder,
            OnDisplay,
        ]),
        ("links", &[Image, Thumbnail, Document, Page, IiifManifest]),
        ("rights", &[Rights, Licence, Credit, RightsHolder]),
        ("careful", &[
            PreviousOwner, Condition, InternalNote, Coordinates, Latitude, Longitude,
        ]),
        ("never", &[Insurance, Price, Storage, LoanTerms, Contact, Patron, Confidential]),
    ]
};

/// What is dropped as soon as it is read, whatever anyone answers.
fn never_kept(target: Target) -> bool {
    let mut never = GROUPS.iter().filter(|(name, _)| *name == "never");
    never.any(|(_, targets)| targets.contains(&target))
}

/// Whether each record can be told from the others: a table needs a column
/// for it, all other sources number theirs.
fn numbered(source: &Source) -> bool {
    use Target::{CallNumber, Id, Inventory};
    let table = matches!(source.connection.kind, Kind::File | Kind::Folder);
    let numbers = |c: &Column| matches!(c.target, Id | Inventory | CallNumber);
    let mapping = source.mapping.as_ref();
    !table || mapping.is_some_and(|m| m.columns.values().any(numbers))
}

/// Whether a column nobody recognised answers yes or no: it may be the one
/// that says what the public may see.
fn says_yes_or_no(values: &[String]) -> bool {
    const ANSWERS: &[&str] = &[
        "yes", "no", "y", "n", "oui", "non", "o", "x", "0", "1", "true", "false", "vrai", "faux",
        "public", "private", "privé", "interne", "internal", "ja", "nein", "si", "sí",
    ];
    let known = |v: &String| ANSWERS.contains(&v.to_lowercase().as_str());
    !values.is_empty() && values.iter().all(known)
}

/// The different values of a column, in the rows looked at.
fn values(rows: &[Row], path: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    rows.iter()
        .flatten()
        .filter(|(name, _)| name == path)
        .flat_map(|(_, cells)| cells)
        .map(|v| v.trim())
        .filter(|v| !v.is_empty() && seen.insert(*v))
        .map(str::to_owned)
        .collect()
}

fn read_as(source: &Source, target: Target) -> Option<&String> {
    let columns = source.mapping.as_ref()?.columns.iter();
    let mut found = columns.filter(|(_, c)| c.target == target);
    found.next().map(|(path, _)| path)
}

impl Page {
    pub(super) fn targets(&self) -> Vec<Value> {
        let option = |t: &Target| {
            let label = self.say(&format!("target.{}", t.name()));
            context!(name => t.name(), label)
        };
        let mut out = vec![context! {
            options => [Target::Ignore, Target::Extra, Target::Visibility].iter().map(option).collect::<Vec<_>>(),
        }];
        out.extend(GROUPS.iter().map(|(name, targets)| {
            let label = self.say(&format!("target.group.{name}"));
            context!(label, options => targets.iter().map(option).collect::<Vec<_>>())
        }));
        out
    }

    pub(super) fn columns_page(&self, draft: &Draft, rows: &[Row]) -> Value {
        let (Some(source), answered) = (&draft.source, draft.has_answered_columns()) else {
            return context!();
        };
        let mapping = source.mapping.as_ref();
        let (mut doubtful, mut unknown, mut known) = (Vec::new(), Vec::new(), Vec::new());
        let mut paths: Vec<(&String, Option<Target>, Confidence)> = Vec::new();
        match (&draft.proposal, mapping) {
            (Some(proposal), _) => paths.extend(
                proposal
                    .columns
                    .iter()
                    .map(|c| (&c.path, Some(c.target), c.confidence)),
            ),
            (None, Some(m)) => paths.extend(m.columns.keys().map(|p| (p, None, Confidence::Sure))),
            _ => {}
        }
        for (path, guessed, confidence) in paths {
            let held = values(rows, path);
            let chosen = mapping.and_then(|m| m.columns.get(path)).map(|c| c.target);
            let target = match confidence {
                Confidence::Doubtful if !answered => guessed,
                _ => chosen,
            };
            let yes_or_no = confidence == Confidence::None && says_yes_or_no(&held);
            // Nothing is chosen for the person: a wrong guess would publish
            // what their file holds back.
            let open = yes_or_no && !answered && chosen.is_none();
            let target = target.unwrap_or(Target::Ignore);
            let hide = target.is_sensitive() || guessed.is_some_and(Target::is_sensitive);
            let examples: Vec<String> = held
                .iter()
                .take(if hide { 0 } else { EXAMPLES })
                .map(|v| super::setup::short(v, 100))
                .collect();
            let row = context! {
                column => path,
                target => if open { "" } else { target.name() },
                reads => self.say(&format!("target.{}", target.name())),
                sensitive => hide,
                never => never_kept(target),
                examples,
            };
            match confidence {
                Confidence::Doubtful => doubtful.push(row),
                Confidence::None if yes_or_no => doubtful.push(row),
                Confidence::None => unknown.push(row),
                Confidence::Sure => known.push(row),
            }
        }
        let guess = || {
            let columns = &draft.proposal.as_ref()?.columns;
            let found = columns.iter().find(|c| c.target == Target::Visibility);
            found.map(|c| &c.path).filter(|_| !answered)
        };
        let public = read_as(source, Target::Visibility).or_else(guess);
        let public = public.map(|path| {
            let proposal = draft.proposal.as_ref();
            let chosen = match mapping.map(|m| &m.public_values).filter(|v| !v.is_empty()) {
                Some(values) => values.clone(),
                None => proposal
                    .map(|p| p.public_values.clone())
                    .unwrap_or_default(),
            };
            let all: Vec<Value> = values(rows, path)
                .iter()
                .take(MOST_VALUES)
                .map(|v| context!(value => v, on => chosen.contains(v)))
                .collect();
            context!(column => path, all)
        });
        context! {
            doubtful, unknown, known, public,
            numbered => draft.source.as_ref().is_some_and(numbered),
            targets => self.targets(),
        }
    }
}

/// Writes what the page says of the columns. `Some`: what is still missing.
pub fn take(draft: &mut Draft, fields: &Fields) -> Option<&'static str> {
    let source = draft.source.as_mut()?;
    let mapping = source.mapping.get_or_insert_default();
    let said = |prefix: &str, path: &str| fields.some(&format!("{prefix}{path}"));
    if fields
        .under("column:")
        .iter()
        .any(|(_, target)| target.is_empty())
    {
        return Some("columns.unanswered");
    }
    for (path, target) in fields.under("column:") {
        let Some(target) = Target::from_name(target) else {
            continue;
        };
        let suggested = draft.proposal.as_ref();
        let suggested = suggested.and_then(|p| p.columns.iter().find(|c| c.path == path));
        if target == Target::Ignore
            && !mapping.columns.contains_key(path)
            && suggested.is_some_and(|s| s.confidence == Confidence::None)
        {
            // Left out by nobody's choice: the reports go on naming it.
            continue;
        }
        let column = mapping
            .columns
            .entry(path.to_owned())
            .or_insert_with(|| Column {
                separator: suggested.and_then(|s| s.separator.clone()),
                language: suggested.and_then(|s| s.language.clone()),
                unit: suggested.and_then(|s| s.unit.clone()),
                ..target.into()
            });
        column.target = target;
        // Only the advanced settings ask for the rest.
        if fields.has(&format!("separator:{path}")) {
            let raw = fields.0.iter().find(|f| f.0 == format!("separator:{path}"));
            column.separator = raw.map(|f| f.1.clone()).filter(|s| !s.is_empty());
            column.language = said("language:", path);
            column.unit = said("unit:", path);
            column.label = said("label:", path);
        }
    }
    let chosen: Vec<String> = fields.all("public_value").map(str::to_owned).collect();
    let visibility = read_as(source, Target::Visibility).cloned();
    let asked = fields.some("public_of");
    let mapping = source.mapping.as_mut()?;
    match visibility {
        None => mapping.public_values.clear(),
        Some(path) if asked.as_ref() == Some(&path) && !chosen.is_empty() => {
            mapping.public_values = chosen;
        }
        Some(_) => return Some("columns.public_missing"),
    }
    (!numbered(source)).then_some("columns.number")
}

/// The column that says which rows are public.
pub fn says_public(source: &Source) -> Option<&String> {
    read_as(source, Target::Visibility)
}

/// Every column with all that is known of its reading, for the advanced
/// settings.
pub fn with_options(draft: &Draft) -> Vec<Value> {
    let mapping = draft.source.as_ref().and_then(|s| s.mapping.as_ref());
    let mapped = mapping.map(|m| &m.columns);
    let mut paths: BTreeSet<&String> = mapped.into_iter().flat_map(|m| m.keys()).collect();
    let proposed = draft.proposal.iter().flat_map(|p| &p.columns);
    paths.extend(proposed.map(|c| &c.path));
    paths
        .into_iter()
        .map(|path| {
            let column = mapped.and_then(|m| m.get(path));
            context! {
                column => path,
                target => column.map_or(Target::Ignore, |c| c.target).name(),
                separator => column.and_then(|c| c.separator.as_ref()),
                language => column.and_then(|c| c.language.as_ref()),
                unit => column.and_then(|c| c.unit.as_ref()),
                label => column.and_then(|c| c.label.as_ref()),
            }
        })
        .collect()
}
