//! What stands for a record in a list, an exporter or a page header.

use silene_formats::names;
use silene_model::{
    Agent, Certainty, Concept, DateSpan, EventKind, Kind, Link, Media, MediaKind, Place, Record,
    Relation, SubjectKind,
};
use silene_policy::Published;
use silene_store::{EntityKind, Picture};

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
    let mut out = Citations(Vec::new());
    for e in &r.events {
        if let Some(label) = e.label.as_ref().filter(|_| e.kind == EventKind::Exhibition) {
            out.named(EntityKind::Event, label);
        }
        e.participations.iter().for_each(|p| out.agent(&p.agent));
        e.places.iter().for_each(|p| out.place(p));
        for c in e.materials.iter().chain(&e.techniques).chain(&e.cultures) {
            out.named(EntityKind::Concept, c);
        }
    }
    for s in &r.subjects {
        match &s.kind {
            SubjectKind::Agent { agent } => out.agent(agent),
            SubjectKind::Place { place } => out.place(place),
            SubjectKind::Concept { concept } => out.named(EntityKind::Concept, concept),
            SubjectKind::Period { .. } | SubjectKind::Work { .. } => {}
        }
    }
    r.holder.iter().for_each(|h| out.agent(h));
    for c in r.types.iter().chain(&r.materials).chain(&r.techniques) {
        out.named(EntityKind::Concept, c);
    }
    for c in &r.collections {
        out.named(EntityKind::Set, c);
    }
    out.0
}

struct Citations(Vec<Cited>);

impl Citations {
    fn add(&mut self, kind: EntityKind, id: Option<String>, iris: &[String], label: Option<&str>) {
        if let Some(id) = id.filter(|id| !self.0.iter().any(|c| c.id == *id)) {
            let label = label.or(iris.first().map(String::as_str));
            self.0.push(Cited {
                kind,
                id,
                label: label.unwrap_or_default().to_owned(),
            });
        }
    }

    fn agent(&mut self, a: &Agent) {
        self.add(
            EntityKind::Agent,
            names::agent_id(a),
            &a.ids,
            a.first_name(),
        );
    }

    fn place(&mut self, p: &Place) {
        self.add(
            EntityKind::Place,
            names::place_id(p),
            &p.ids,
            p.first_name(),
        );
    }

    fn named(&mut self, kind: EntityKind, c: &Concept) {
        let id = names::entity_id(kind, &c.ids, c.first_label());
        self.add(kind, id, &c.ids, c.first_label());
    }
}

/// Every link of a record to another.
pub(crate) fn links_of(r: &Record) -> impl Iterator<Item = &Link> {
    let subjects = r.subjects.iter().filter_map(|s| match &s.kind {
        SubjectKind::Work { link } => Some(link),
        _ => None,
    });
    r.archival
        .iter()
        .flat_map(|a| &a.ancestors)
        .chain(r.relations.iter().map(relation_link))
        .chain(subjects)
}

pub(crate) fn relation_link(relation: &Relation) -> &Link {
    match relation {
        Relation::PartOf { link }
        | Relation::HasPart { link }
        | Relation::Reproduces { link }
        | Relation::ShownIn { link }
        | Relation::Shows { link }
        | Relation::Related { link, .. } => link,
    }
}
