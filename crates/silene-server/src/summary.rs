//! What stands for a record in a list, an exporter or a page header.

use silene_model::{Certainty, DateSpan, EventKind, Kind, Media, MediaKind, Relation, SubjectKind};
use silene_policy::Published;
use silene_store::{EntityKind, Picture, entity_id};

/// The record's title, or its shelf mark, or its identifier: never empty.
pub(crate) fn title(item: &Published) -> String {
    let r = &item.record;
    r.title()
        .map(|t| t.value.trim())
        .filter(|t| !t.is_empty())
        .or(r.identifiers.first().map(|i| i.value.as_str()))
        .unwrap_or(&item.id)
        .to_owned()
}

pub(crate) fn makers(item: &Published) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    for name in item.record.makers().filter_map(|p| p.agent.first_name()) {
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// The date of the thing: its making, else its conception; when an exhibition
/// was held.
pub(crate) fn first_date(item: &Published) -> Option<&DateSpan> {
    let order: &[EventKind] = if item.record.kind == Kind::Exhibition {
        &[EventKind::Exhibition, EventKind::Production]
    } else {
        &[
            EventKind::Production,
            EventKind::Capture,
            EventKind::Publication,
            EventKind::Conception,
        ]
    };
    order.iter().find_map(|kind| {
        item.record
            .events_of(*kind)
            .filter_map(|e| e.date.as_ref())
            .find(|d| d.certainty != Certainty::Superseded)
    })
}

fn is_shown(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://") || Picture::parse(url).is_some()
}

/// The address of a picture `side` pixels wide or high at most, when the
/// source can make it; the picture itself otherwise.
fn picture(media: &Media, side: u32) -> Option<String> {
    let url = media.url.trim();
    match media.kind {
        _ if !is_shown(url) => None,
        MediaKind::IiifImage => Some(format!(
            "{}/full/!{side},{side}/0/default.jpg",
            url.trim_end_matches('/')
        )),
        MediaKind::Image | MediaKind::Thumbnail => Some(url.to_owned()),
        _ => None,
    }
}

fn best(item: &Published, order: [MediaKind; 3], side: u32) -> Option<String> {
    order.into_iter().find_map(|kind| {
        item.record
            .media
            .iter()
            .filter(|m| m.kind == kind)
            .find_map(|m| picture(m, side))
    })
}

pub(crate) fn thumbnail(item: &Published) -> Option<String> {
    use MediaKind::{IiifImage, Image, Thumbnail};
    best(item, [Thumbnail, IiifImage, Image], 300)
}

pub(crate) fn media_url(item: &Published) -> Option<String> {
    use MediaKind::{IiifImage, Image, Thumbnail};
    best(item, [IiifImage, Image, Thumbnail], 1000)
}

/// One entity a record cites.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Cited {
    pub kind: EntityKind,
    pub id: String,
    pub label: String,
}

/// The entities a record cites, once each, in the order it cites them.
pub(crate) fn cited(item: &Published) -> Vec<Cited> {
    let r = &item.record;
    let mut out: Vec<Cited> = Vec::new();
    let mut add = |kind, iris: &[String], label: Option<&str>| {
        if let Some(id) = entity_id(kind, iris, label)
            && !out.iter().any(|c| c.id == id)
        {
            out.push(Cited {
                kind,
                id,
                label: label
                    .or(iris.first().map(String::as_str))
                    .unwrap_or_default()
                    .to_owned(),
            });
        }
    };
    use EntityKind::{Agent, Concept, Place};
    for e in &r.events {
        for p in &e.participations {
            add(Agent, &p.agent.ids, p.agent.first_name());
        }
        for p in &e.places {
            add(Place, &p.ids, p.first_name());
        }
        for c in e.materials.iter().chain(&e.techniques).chain(&e.cultures) {
            add(Concept, &c.ids, c.first_label());
        }
    }
    for s in &r.subjects {
        match &s.kind {
            SubjectKind::Agent { agent } => add(Agent, &agent.ids, agent.first_name()),
            SubjectKind::Place { place } => add(Place, &place.ids, place.first_name()),
            SubjectKind::Concept { concept } => add(Concept, &concept.ids, concept.first_label()),
            SubjectKind::Period { .. } | SubjectKind::Work { .. } => {}
        }
    }
    if let Some(h) = &r.holder {
        add(Agent, &h.ids, h.first_name());
    }
    for c in r
        .types
        .iter()
        .chain(&r.materials)
        .chain(&r.techniques)
        .chain(&r.collections)
    {
        add(Concept, &c.ids, c.first_label());
    }
    out
}

pub(crate) fn relation_link(relation: &Relation) -> &silene_model::Link {
    match relation {
        Relation::PartOf { link }
        | Relation::HasPart { link }
        | Relation::Reproduces { link }
        | Relation::ShownIn { link }
        | Relation::Shows { link }
        | Relation::Related { link, .. } => link,
    }
}
