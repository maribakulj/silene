//! What a record holds, field by field, as a person reads it. The policy
//! itself sorts the values, so that what is shown under a field is exactly what
//! that field lets out.

use silene_model::*;
use silene_policy::{Context, Field, Policy, PublicRecord};
use std::collections::{BTreeSet, HashSet};

fn only(record: &Record, fields: BTreeSet<Field>, context: &Context) -> Option<PublicRecord> {
    let policy = Policy {
        fields,
        ..Policy::default()
    };
    policy
        .apply(
            SourceRecord::new(record.clone(), Visibility::Public),
            context,
        )
        .published()
}

/// The values one field holds.
pub fn of_field(record: &Record, field: &Field, context: &Context) -> Vec<String> {
    if *field == Field::Coordinates {
        return coordinates(record);
    }
    let Some(kept) = only(record, BTreeSet::from([field.clone()]), context) else {
        return Vec::new();
    };
    texts(&kept)
}

fn places(record: &Record) -> impl Iterator<Item = &Place> {
    let shown = record.subjects.iter().filter_map(|s| match &s.kind {
        SubjectKind::Place { place } => Some(place),
        _ => None,
    });
    record.events.iter().flat_map(|e| &e.places).chain(shown)
}

fn coordinates(record: &Record) -> Vec<String> {
    places(record)
        .filter_map(|p| p.coordinates)
        .map(|(lat, long)| format!("{lat:.5}, {long:.5}"))
        .collect()
}

fn concept(c: &Concept) -> Option<String> {
    let text = c.first_label().or(c.ids.first().map(String::as_str))?;
    Some(text.to_owned())
}

fn agent(a: &Agent) -> Option<String> {
    let text = a.first_name().or(a.ids.first().map(String::as_str))?;
    Some(text.to_owned())
}

fn place(p: &Place) -> Option<String> {
    let text = p.first_name().or(p.ids.first().map(String::as_str))?;
    Some(text.to_owned())
}

fn link(l: &Link) -> Option<String> {
    let label = l.label.as_ref().map(|t| t.value.clone());
    label.or(l.uri.clone()).or(l.record_id.clone())
}

fn dimension(d: &Dimension) -> String {
    if let Some(text) = &d.display {
        return text.value.clone();
    }
    let kind = d.kind.first_label().unwrap_or_default();
    let value = d.value.map(|v| v.to_string()).unwrap_or_default();
    let unit = d.unit.as_deref().unwrap_or_default();
    format!("{kind} {value} {unit}").trim().to_owned()
}

fn event(e: &Event, out: &mut Vec<String>) {
    out.extend(e.label.as_ref().and_then(concept));
    for p in &e.participations {
        out.extend(agent(&p.agent));
    }
    out.extend(e.date.as_ref().map(DateSpan::show));
    out.extend(e.places.iter().filter_map(place));
    for list in [&e.materials, &e.techniques, &e.cultures] {
        out.extend(list.iter().filter_map(concept));
    }
    out.extend(e.descriptions.iter().map(|t| t.value.clone()));
}

/// Every text of a record, once.
fn texts(r: &Record) -> Vec<String> {
    let mut out = Vec::new();
    out.extend(r.titles.iter().map(|t| t.text.value.clone()));
    out.extend(r.identifiers.iter().map(|i| i.value.clone()));
    for list in [&r.types, &r.materials, &r.techniques, &r.collections] {
        out.extend(list.iter().filter_map(concept));
    }
    out.extend(r.notes.iter().map(|n| n.text.value.clone()));
    for e in &r.events {
        event(e, &mut out);
    }
    out.extend(r.dimensions.iter().map(dimension));
    out.extend(r.subjects.iter().filter_map(|s| match &s.kind {
        SubjectKind::Concept { concept: c } => concept(c),
        SubjectKind::Agent { agent: a } => agent(a),
        SubjectKind::Place { place: p } => place(p),
        SubjectKind::Period { date } => Some(date.show()),
        SubjectKind::Work { link: l } => link(l),
    }));
    out.extend(r.languages.iter().cloned());
    out.extend(r.holder.as_ref().and_then(agent));
    out.extend(r.on_display.iter().map(|t| t.value.clone()));
    out.extend(r.relations.iter().filter_map(|x| match x {
        Relation::PartOf { link: l }
        | Relation::HasPart { link: l }
        | Relation::Reproduces { link: l }
        | Relation::ShownIn { link: l }
        | Relation::Shows { link: l }
        | Relation::Related { link: l, .. } => link(l),
    }));
    out.extend(r.media.iter().map(|m| m.url.clone()));
    for x in &r.rights {
        out.extend(x.statement.iter().map(|t| t.value.clone()));
        out.extend(x.uri.clone());
        out.extend(x.holder.as_ref().and_then(agent));
        out.extend(x.credit.iter().map(|t| t.value.clone()));
    }
    if let Some(e) = &r.edition {
        out.extend(e.statement.iter().chain(&e.series).map(|t| t.value.clone()));
    }
    if let Some(a) = &r.archival {
        out.extend(a.level.clone());
        let parts = [&a.history, &a.arrangement, &a.access];
        out.extend(parts.into_iter().flatten().map(|t| t.value.clone()));
        out.extend(a.ancestors.iter().filter_map(link));
    }
    out.extend(r.extra.values().flatten().map(|t| t.value.clone()));
    out.extend(r.modified.clone());
    let mut seen = HashSet::new();
    out.retain(|t| !t.trim().is_empty() && seen.insert(t.clone()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_value_stands_under_the_field_that_lets_it_out() {
        let mut record = Record {
            id: "1".into(),
            titles: vec![Title {
                text: "A cup".into(),
                ..Title::default()
            }],
            ..Record::default()
        };
        record.event_mut(EventKind::Acquisition).participations = vec![Participation {
            agent: Agent::named("Mrs Giver"),
            role: Role::PreviousOwner,
            ..Participation::default()
        }];
        let owned = record.event_mut(EventKind::Provenance);
        owned.participations = vec![Participation {
            agent: Agent::named("Mr Owner"),
            role: Role::PreviousOwner,
            ..Participation::default()
        }];
        owned.descriptions = vec!["Sold in 1920".into()];
        record.event_mut(EventKind::Find).places = vec![Place {
            coordinates: Some((48.5, 2.25)),
            ..Place::named("Here")
        }];
        let context = Context {
            today: Point::parse_iso("2026-12-22").expect("a date"),
        };
        let of = |f: Field| of_field(&record, &f, &context);
        assert_eq!(of(Field::Titles), ["A cup"]);
        assert_eq!(of(Field::PreviousOwners), ["Mrs Giver", "Mr Owner"]);
        assert_eq!(of(Field::Provenance), ["Sold in 1920"]);
        assert_eq!(of(Field::FindPlaces), ["Here"]);
        assert_eq!(of(Field::Coordinates), ["48.50000, 2.25000"]);
        assert!(of(Field::Makers).is_empty());
    }
}
