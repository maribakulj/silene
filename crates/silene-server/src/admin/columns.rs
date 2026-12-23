//! The columns of a table, or the fields of an unknown interface: what Silene
//! proposes, and what the person says they hold.

use super::{
    draft::{Draft, Step},
    view::{Fields, Page},
};
use minijinja::{Value, context};
use silene_formats::{
    mapping::{Column, Confidence, Mapping, Target, suggest},
    table::Row,
};
use silene_sources::{
    config::{Kind, Source},
    sync::Report,
};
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

/// The columns that may say who sees each record: a person answers for each.
fn asked(draft: &Draft, rows: &[Row]) -> BTreeSet<String> {
    let guessed;
    let proposal = match &draft.proposal {
        Some(proposal) => proposal,
        None => {
            guessed = suggest(rows, draft.source.as_ref().map(|s| s.domain));
            &guessed
        }
    };
    let asked = proposal.columns.iter().filter(|c| c.asked);
    let met = draft.unanswered.keys().cloned();
    asked.map(|c| c.path.clone()).chain(met).collect()
}

/// Whether a column that may say who sees each record was never answered for.
pub fn waits(draft: &Draft, rows: &[Row]) -> bool {
    let mapping = draft.source.as_ref().and_then(|s| s.mapping.as_ref());
    let mut asked = asked(draft, rows).into_iter();
    mapping.is_some_and(|m| asked.any(|path| !m.columns.contains_key(&path)))
}

/// The answers shown for a column: those of the rows looked at, and those the
/// last reading met.
fn answers(draft: &Draft, rows: &[Row], path: &str) -> Vec<String> {
    let mut all = values(rows, path);
    for value in draft.unanswered.get(path).into_iter().flatten() {
        if !all.contains(value) {
            // Never beyond the end of the list.
            all.insert(0, value.clone());
        }
    }
    all.truncate(MOST_VALUES);
    all
}

/// What a reading met that nobody has answered for since.
pub fn unanswered(source: &Source, report: &Report) -> Vec<(String, Vec<String>)> {
    let mapping = source.mapping.as_ref();
    let mut out = Vec::new();
    for (path, values) in &report.unanswered {
        let column = mapping.and_then(|m| Some((m, m.columns.get(path)?)));
        let mut values = values.clone();
        match column {
            Some((_, c)) if c.target != Target::Visibility => continue,
            Some((m, c)) if !values.is_empty() => values.retain(|v| m.is_unanswered(c, v)),
            _ => {}
        }
        if !values.is_empty() || report.unanswered[path].is_empty() {
            out.push((path.clone(), values));
        }
    }
    out
}

fn deciding(mapping: &Mapping) -> BTreeSet<String> {
    let columns = mapping.columns.iter();
    let columns = columns.filter(|(_, c)| c.target == Target::Visibility);
    columns.map(|(path, _)| path.clone()).collect()
}

/// The values of a visibility column that open a record.
fn opening<'a>(mapping: &'a Mapping, column: &'a Column) -> &'a [String] {
    // An older mapping has one list for the whole table.
    match column.public_values.is_empty() {
        true => &mapping.public_values,
        false => &column.public_values,
    }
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
        let asked = asked(draft, rows);
        let listed: BTreeSet<&String> = paths.iter().map(|p| p.0).collect();
        let new: Vec<_> = asked.iter().filter(|p| !listed.contains(p)).collect();
        paths.extend(new.into_iter().map(|p| (p, None, Confidence::None)));
        let mut deciding = Vec::new();
        for (path, guessed, confidence) in paths {
            let held = values(rows, path);
            let column = mapping.and_then(|m| m.columns.get(path));
            let chosen = column.map(|c| c.target);
            if asked.contains(path) || chosen == Some(Target::Visibility) {
                let guess = draft.proposal.iter().flat_map(|p| &p.columns);
                let guess = guess.filter(|_| !answered).find(|c| c.path == *path);
                // Nothing is chosen for the person but what the name of the
                // column says: a wrong guess would publish what their file
                // holds back.
                let (says, open) = match (guess, mapping.zip(column)) {
                    (Some(guess), _) => (
                        (guess.target == Target::Visibility).then_some(true),
                        guess.public_values.as_slice(),
                    ),
                    (None, Some((m, c))) if c.target == Target::Visibility => {
                        (Some(true), opening(m, c))
                    }
                    (None, found) => (found.map(|_| false), &[][..]),
                };
                let target = match (says, guess) {
                    (Some(false), _) => chosen,
                    (_, guess) => guess.map(|c| c.target).filter(|t| *t != Target::Visibility),
                };
                let answers = answers(draft, rows, path);
                let new = mapping.zip(column).filter(|(_, c)| {
                    draft.unanswered.contains_key(path) && c.target == Target::Visibility
                });
                let all: Vec<Value> = answers
                    .iter()
                    .map(|v| {
                        let new = new.is_some_and(|(m, c)| m.is_unanswered(c, v));
                        context!(value => v, on => open.contains(v), new)
                    })
                    .collect();
                deciding.push(context! {
                    column => path,
                    decides => true,
                    says,
                    gone => says == Some(true) && all.is_empty() && !rows.is_empty(),
                    values => all,
                    target => target.unwrap_or(Target::Ignore).name(),
                });
                continue;
            }
            let target = match confidence {
                Confidence::Doubtful if !answered => guessed,
                _ => chosen,
            };
            let target = target.unwrap_or(Target::Ignore);
            let hide = target.is_sensitive() || guessed.is_some_and(Target::is_sensitive);
            let examples: Vec<String> = held
                .iter()
                .take(if hide { 0 } else { EXAMPLES })
                .map(|v| super::setup::short(v, 100))
                .collect();
            let row = context! {
                column => path,
                target => target.name(),
                reads => self.say(&format!("target.{}", target.name())),
                sensitive => hide,
                never => never_kept(target),
                examples,
            };
            match confidence {
                Confidence::Doubtful => doubtful.push(row),
                Confidence::None => unknown.push(row),
                Confidence::Sure => known.push(row),
            }
        }
        context! {
            doubtful, unknown, known, deciding,
            numbered => draft.source.as_ref().is_some_and(numbered),
            targets => self.targets(),
        }
    }
}

/// Writes what the page says of the columns. `Some`: what is still missing.
pub fn take(draft: &mut Draft, fields: &Fields, rows: &[Row]) -> Option<&'static str> {
    let unsaid = |path: &String| !matches!(fields.get(&format!("who:{path}")), "yes" | "no");
    let unanswered: Vec<String> = asked(draft, rows).into_iter().filter(unsaid).collect();
    let decided = draft.source.as_ref().and_then(|s| s.mapping.as_ref());
    let decided = decided.map(deciding).unwrap_or_default();
    let missing = write(draft, fields);
    let seen: Vec<(String, Vec<String>)> = {
        let mapping = draft.source.as_ref()?.mapping.as_ref()?;
        let now = deciding(mapping).into_iter();
        now.map(|p| (p.clone(), answers(draft, rows, &p))).collect()
    };
    let source = draft.source.as_mut()?;
    let mapping = source.mapping.as_mut()?;
    for path in &unanswered {
        mapping.columns.remove(path);
    }
    for (path, seen) in seen {
        if let Some(column) = mapping.columns.get_mut(&path) {
            let closed = seen
                .into_iter()
                .filter(|v| !column.public_values.contains(v));
            column.closed_values = closed.collect();
        }
    }
    if !decided.is_subset(&deciding(mapping)) {
        // That all lines may be seen was said, if at all, while it decided.
        source.policy.unknown_visibility_is_public = false;
    }
    // The page shows what was answered so far.
    draft.done.insert(Step::Columns);
    match unanswered.is_empty() {
        true => missing,
        false => Some("columns.unanswered"),
    }
}

/// The same, from the advanced settings: every column is there with what it
/// is read as.
pub fn write(draft: &mut Draft, fields: &Fields) -> Option<&'static str> {
    let source = draft.source.as_mut()?;
    let mapping = source.mapping.get_or_insert_default();
    let said = |prefix: &str, path: &str| fields.some(&format!("{prefix}{path}"));
    for (path, target) in fields.under("column:") {
        let who = said("who:", path);
        let target = match who.as_deref() {
            Some("yes") => Some(Target::Visibility),
            _ => Target::from_name(target),
        };
        let Some(target) = target else {
            continue;
        };
        let suggested = draft.proposal.as_ref();
        let suggested = suggested.and_then(|p| p.columns.iter().find(|c| c.path == path));
        if target == Target::Ignore
            && who.is_none()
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
        let open = format!("public_value:{path}");
        let before = std::mem::take(&mut column.public_values);
        if target == Target::Visibility {
            column.public_values = fields.all(&open).map(str::to_owned).collect();
        }
        column.closed_values.extend(before);
        let (open, closed) = (&column.public_values, &mut column.closed_values);
        closed.retain(|v| target == Target::Visibility && !open.contains(v));
        // Only the advanced settings ask for the rest.
        if fields.has(&format!("separator:{path}")) {
            let raw = fields.0.iter().find(|f| f.0 == format!("separator:{path}"));
            column.separator = raw.map(|f| f.1.clone()).filter(|s| !s.is_empty());
            column.language = said("language:", path);
            column.unit = said("unit:", path);
            column.label = said("label:", path);
        }
    }
    // Each column has its own.
    mapping.public_values.clear();
    let says_who = |c: &&Column| c.target == Target::Visibility;
    let mut deciding = mapping.columns.values().filter(says_who);
    if deciding.any(|c| c.public_values.is_empty()) {
        return Some("columns.public_missing");
    }
    (!numbered(source)).then_some("columns.number")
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
                public => mapping.zip(column).filter(|(_, c)| c.target == Target::Visibility).map(|(m, c)| opening(m, c).to_vec()),
            }
        })
        .collect()
}
