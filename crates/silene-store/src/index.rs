//! What of a public record is searched, counted and linked. It only sees a
//! [`PublicRecord`]: nothing withheld can be counted or suggested.

use crate::{Facet, names::collection_slug, plural::singulars, text::fold};
use silene_formats::names::{self, EntityKind, public_id};
use silene_model::{
    Agent, Certainty, Concept, Event, EventKind, Kind, Link, Match, Place, Relation, SubjectKind,
    Text,
};
use silene_policy::PublicRecord;
use std::collections::BTreeSet;

/// Terms are numbered by facet, then by kind of entity.
pub(crate) const ENTITIES: u8 = 100;

pub(crate) fn facet_code(facet: Facet) -> u8 {
    Facet::ALL
        .iter()
        .position(|f| *f == facet)
        .and_then(|p| u8::try_from(p).ok())
        .unwrap_or(u8::MAX)
}

pub(crate) fn entity_code(kind: EntityKind) -> u8 {
    ENTITIES + kind as u8
}

/// What a facet value is compared by.
pub(crate) fn facet_key(facet: Facet, value: &str) -> String {
    match facet {
        Facet::Source | Facet::Domain | Facet::Kind | Facet::HasImage => value.trim().to_owned(),
        Facet::Language => value.trim().to_lowercase(),
        // By its name, or by the slug already made from it.
        Facet::Collection if value.contains('~') => value.trim().to_owned(),
        Facet::Collection => collection_slug(value),
        _ => fold(value),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Term {
    pub kind: u8,
    pub key: String,
    pub label: String,
    pub iris: Vec<String>,
    /// The addresses the institution validated.
    pub validated: Vec<String>,
}

#[derive(Debug, Default)]
pub(crate) struct Indexed {
    pub title: String,
    pub text: String,
    /// The singulars that are in neither of them.
    pub title_one: String,
    pub text_one: String,
    pub title_key: Option<String>,
    pub years: Option<(i32, i32)>,
    /// The public identifier of the record it is part of.
    pub above: Vec<String>,
    pub terms: BTreeSet<Term>,
}

impl Indexed {
    fn say(&mut self, text: &str) {
        for word in crate::text::words(text) {
            self.text.push_str(&word.folded);
            self.text.push(' ');
        }
    }

    fn say_all<'a>(&mut self, texts: impl IntoIterator<Item = &'a Text>) {
        for t in texts {
            self.say(&t.value);
            self.language(t);
        }
    }

    /// Linked Art gives the language of a text a name of its own.
    fn language(&mut self, text: &Text) {
        if let Some(code) = &text.lang {
            self.named(&Concept::label(code.as_str()));
        }
    }

    fn facet(&mut self, facet: Facet, label: &str, iris: &[String]) {
        let label = label.trim();
        let key = facet_key(facet, label);
        if !key.is_empty() && !label.is_empty() {
            self.terms.insert(Term {
                kind: facet_code(facet),
                key,
                label: label.to_owned(),
                iris: iris.to_vec(),
                validated: Vec::new(),
            });
        }
    }

    fn entity(
        &mut self,
        kind: EntityKind,
        id: Option<String>,
        iris: &[String],
        matches: &[Match],
        label: Option<&str>,
    ) {
        if let Some(key) = id {
            self.terms.insert(Term {
                kind: entity_code(kind),
                key,
                label: label
                    .or(iris.first().map(String::as_str))
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
                iris: iris.to_vec(),
                validated: matches.iter().map(|m| m.iri.clone()).collect(),
            });
        }
    }

    fn named(&mut self, c: &Concept) {
        let id = names::concept_id(c);
        self.entity(EntityKind::Concept, id, &c.ids, &c.matches, c.first_label());
    }

    fn concept(&mut self, facet: Option<Facet>, concept: &Concept) {
        self.say_all(&concept.labels);
        if let (Some(facet), Some(label)) = (facet, concept.first_label()) {
            self.facet(facet, label, &concept.ids);
        }
        self.named(concept);
    }

    fn concepts(&mut self, facet: Option<Facet>, concepts: &[Concept]) {
        for c in concepts {
            self.concept(facet, c);
        }
    }

    fn agent(&mut self, facet: Option<Facet>, agent: &Agent) {
        self.say_all(&agent.names);
        if let (Some(facet), Some(name)) = (facet, agent.first_name()) {
            self.facet(facet, name, &[]);
        }
        let id = names::agent_id(agent);
        self.entity(
            EntityKind::Agent,
            id,
            &agent.ids,
            &agent.matches,
            agent.first_name(),
        );
        self.concepts(None, &agent.nationalities);
    }

    fn place(&mut self, place: &Place) {
        self.say_all(&place.names);
        if let Some(name) = place.first_name() {
            self.facet(Facet::Place, name, &[]);
        }
        let id = names::place_id(place);
        self.entity(
            EntityKind::Place,
            id,
            &place.ids,
            &place.matches,
            place.first_name(),
        );
    }

    fn link(&mut self, link: &Link) {
        self.say_all(&link.label);
    }

    fn event(&mut self, event: &Event) {
        let making = is_making(event.kind);
        if let Some(label) = &event.label {
            self.concept(None, label);
            if event.kind == EventKind::Exhibition {
                let id = names::entity_id(EntityKind::Event, &label.ids, label.first_label());
                self.entity(EntityKind::Event, id, &label.ids, &[], label.first_label());
            }
        }
        for p in &event.participations {
            self.agent(p.is_maker().then_some(Facet::Maker), &p.agent);
            p.role_label.iter().for_each(|r| self.named(r));
        }
        if let Some(d) = event.date.as_ref().and_then(|d| d.display.as_ref()) {
            self.say(&d.value);
        }
        for place in &event.places {
            self.place(place);
        }
        // A restoration's materials are not the object's.
        self.concepts(making.then_some(Facet::Material), &event.materials);
        self.concepts(making.then_some(Facet::Technique), &event.techniques);
        self.concepts(None, &event.cultures);
        self.say_all(&event.descriptions);
    }
}

fn is_making(kind: EventKind) -> bool {
    matches!(
        kind,
        EventKind::Production | EventKind::Publication | EventKind::Capture
    )
}

/// The years of the thing described: its making, else its conception; for an
/// exhibition, when it was held.
fn years(record: &PublicRecord) -> Option<(i32, i32)> {
    let of = |wanted: &dyn Fn(EventKind) -> bool| {
        record
            .events
            .iter()
            .filter(|e| wanted(e.kind))
            .filter_map(|e| e.date.as_ref())
            .filter(|d| d.certainty != Certainty::Superseded)
            // One bound is compared as itself: "before 1900" is not all of history.
            .filter_map(|d| Some((d.begin.or(d.end)?.year, d.end.or(d.begin)?.year)))
            .map(|(a, b)| (a.min(b), a.max(b)))
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
    };
    if record.kind == Kind::Exhibition {
        return of(&|k| k == EventKind::Exhibition).or_else(|| of(&is_making));
    }
    of(&is_making).or_else(|| of(&|k| k == EventKind::Conception))
}

/// The snake_case name serde gives a unit variant.
pub(crate) fn name_of(value: &impl serde::Serialize) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// The levels a record names above it, the nearest first, by public
/// identifier: whether they are published or not.
fn above(source: &str, record: &PublicRecord) -> Vec<String> {
    let parts = record.relations.iter().filter_map(|r| match r {
        Relation::PartOf { link } => Some(link),
        _ => None,
    });
    let levels = record
        .archival
        .iter()
        .flat_map(|a| a.ancestors.iter().rev());
    let mut out: Vec<String> = Vec::new();
    for id in parts.chain(levels).filter_map(|l| l.record_id.as_deref()) {
        let public = public_id(source, id);
        if id != record.id && !out.contains(&public) && out.len() < MOST_ABOVE {
            out.push(public);
        }
    }
    out
}

const MOST_ABOVE: usize = 32;

pub(crate) fn index(source: &str, record: &PublicRecord) -> Indexed {
    let mut out = Indexed::default();
    for t in &record.titles {
        if !out.title.is_empty() {
            out.title.push(' ');
        }
        out.title.push_str(&fold(&t.text.value));
        out.language(&t.text);
    }
    out.title_key = record
        .title()
        .map(|t| fold(&t.value).chars().take(64).collect::<String>())
        .filter(|t| !t.is_empty());
    out.years = years(record);
    out.above = above(source, record);

    out.facet(Facet::Source, source, &[]);
    out.facet(Facet::Domain, &name_of(&record.domain), &[]);
    out.facet(Facet::Kind, &name_of(&record.kind), &[]);
    out.concepts(Some(Facet::Type), &record.types);
    for i in &record.identifiers {
        out.say(&i.value);
    }
    for n in &record.notes {
        out.say_all([&n.text]);
    }
    for e in &record.events {
        out.event(e);
    }
    out.concepts(Some(Facet::Material), &record.materials);
    out.concepts(Some(Facet::Technique), &record.techniques);
    for d in &record.dimensions {
        out.say_all(&d.display);
        out.named(&d.kind);
        d.unit
            .iter()
            .for_each(|u| out.named(&Concept::label(u.as_str())));
    }
    for s in &record.subjects {
        match &s.kind {
            SubjectKind::Concept { concept } => out.concept(Some(Facet::Subject), concept),
            SubjectKind::Agent { agent } => out.agent(Some(Facet::Subject), agent),
            SubjectKind::Place { place } => out.place(place),
            SubjectKind::Period { date } => out.say_all(&date.display),
            SubjectKind::Work { link } => out.link(link),
        }
    }
    for l in &record.languages {
        out.facet(Facet::Language, l, &[]);
        out.named(&Concept::label(l.as_str()));
    }
    if let Some(holder) = &record.holder {
        out.agent(None, holder);
    }
    for c in &record.collections {
        out.concept(Some(Facet::Collection), c);
        let id = names::entity_id(EntityKind::Set, &c.ids, c.first_label());
        out.entity(EntityKind::Set, id, &c.ids, &c.matches, c.first_label());
    }
    for r in &record.rights {
        r.holder.iter().for_each(|h| out.agent(None, h));
        r.statement
            .iter()
            .chain(&r.credit)
            .for_each(|t| out.language(t));
    }
    out.say_all(&record.on_display);
    for r in &record.relations {
        let (Relation::PartOf { link }
        | Relation::HasPart { link }
        | Relation::Reproduces { link }
        | Relation::ShownIn { link }
        | Relation::Shows { link }
        | Relation::Related { link, .. }) = r;
        out.link(link);
    }
    for m in &record.media {
        out.say_all(&m.label);
    }
    if let Some(e) = &record.edition {
        out.say_all(&e.statement);
        out.say_all(&e.series);
    }
    if let Some(a) = &record.archival {
        out.say_all(&a.history);
        out.say_all(&a.arrangement);
        out.say_all(&a.access);
        a.level
            .iter()
            .for_each(|l| out.named(&Concept::label(l.as_str())));
        for l in &a.ancestors {
            out.link(l);
        }
    }
    for values in record.extra.values() {
        out.say_all(values);
    }
    if has_picture(record) {
        out.facet(Facet::HasImage, "yes", &[]);
    }
    out.title_one = singulars(&out.title);
    out.text_one = singulars(&out.text);
    out
}

/// Facet terms of one record, grouped: facet, how many, their numbers.
pub(crate) fn pack(mut terms: Vec<(u8, u32)>) -> Vec<u8> {
    terms.sort_unstable();
    terms.dedup();
    let mut out = Vec::with_capacity(terms.len() * 3);
    for group in terms.chunk_by(|a, b| a.0 == b.0) {
        out.push(group[0].0);
        put(&mut out, group.len() as u32);
        for (_, id) in group {
            put(&mut out, *id);
        }
    }
    out
}

fn put(out: &mut Vec<u8>, mut n: u32) {
    while n >= 0x80 {
        out.push((n as u8) | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

pub(crate) fn unpack(mut bytes: &[u8], mut each: impl FnMut(u8, u32)) {
    fn take(bytes: &mut &[u8]) -> Option<u32> {
        let (mut n, mut shift) = (0u32, 0);
        loop {
            let (first, rest) = bytes.split_first()?;
            *bytes = rest;
            n |= u32::from(first & 0x7f).checked_shl(shift)?;
            if first & 0x80 == 0 {
                return Some(n);
            }
            shift += 7;
        }
    }
    while let Some((facet, rest)) = bytes.split_first() {
        bytes = rest;
        let Some(count) = take(&mut bytes) else {
            return;
        };
        for _ in 0..count {
            let Some(id) = take(&mut bytes) else { return };
            each(*facet, id);
        }
    }
}

/// Where a visitor's words can be shown in context: the texts,
/// in the order a reader meets them.
pub(crate) fn passages(record: &PublicRecord) -> impl Iterator<Item = &str> {
    let archival = record
        .archival
        .iter()
        .flat_map(|a| a.history.iter().chain(&a.arrangement).chain(&a.access));
    record
        .notes
        .iter()
        .map(|n| &n.text)
        .chain(record.events.iter().flat_map(|e| &e.descriptions))
        .chain(archival)
        .chain(record.extra.values().flatten())
        .map(|t| t.value.as_str())
}

fn has_picture(record: &PublicRecord) -> bool {
    use silene_model::MediaKind::{IiifImage, IiifManifest, Image, Thumbnail};
    record
        .media
        .iter()
        .any(|m| matches!(m.kind, Image | Thumbnail | IiifImage | IiifManifest))
}
