//! The page of one record. What it shows, and in which order, follows what the
//! record describes; what the source says with a reserve is shown with it.

use super::{Visit, paged, vary, words::language_name};
use crate::{
    AppState, Language, Settings,
    answer::{Problem, ask},
    api::in_form,
    direct,
    formats::{LINKED_ART, outgoing},
    guard::Who,
    linked_art::preferred,
    params::Params,
    summary::{first_date, links_of, makers, media_url, relation_link, title},
};
use axum::{
    Extension,
    extract::{Path, State},
    http::{HeaderMap, Uri},
    response::{IntoResponse, Response},
};
use minijinja::{Value, context};
use serde::Serialize;
use serde_json::{Value as Json, json};
use silene_formats::names;
use silene_model::{
    Agent, Attribution, Certainty, Concept, DateSpan, Dimension, Event, EventKind, IdentifierKind,
    Kind, Link, MediaKind, Note, NoteKind, Participation, Place, Relation, RightScope, Role,
    SubjectKind, Text,
};
use silene_policy::Published;
use silene_store::{Change, Page, Store};
use std::{collections::HashMap, sync::Arc};

const PARTS: u32 = 20;
/// Links to other records looked up for one page.
const MAX_LINKS: usize = 200;
const MAX_LEVELS: usize = 24;

/// The model's name of a value, as in the API.
fn code(value: impl Serialize) -> String {
    json!(value).as_str().unwrap_or_default().to_owned()
}

/// A link to another site, or plain text when it is no web address.
pub(super) fn outside(url: &str, text: Option<&str>) -> Value {
    let web = url.starts_with("https://") || url.starts_with("http://");
    context!(text => text.unwrap_or(url), href => web.then_some(url), outside => true)
}

fn plain(text: &Text) -> Value {
    context!(text => text.value.as_str(), lang => text.lang.as_deref())
}

/// What the store adds to a record: where it stands, and the names of the
/// records it links to.
struct Around {
    item: Published,
    /// The same, as others receive it.
    outgoing: Published,
    ancestors: Vec<(Option<String>, String)>,
    /// Public identifier and title, by the source's own identifier.
    linked: HashMap<String, (String, String)>,
    parts: Page,
}

fn label(link: &Link) -> Option<String> {
    let text = link.label.as_ref().map(|l| l.value.clone());
    // A record that is not published is not hinted at by its number.
    text.or(link.uri.clone())
}

fn parent(item: &Published) -> Option<&Link> {
    item.record.relations.iter().find_map(|r| match r {
        Relation::PartOf { link } => Some(link),
        _ => None,
    })
}

fn look(store: &Store, settings: &Settings, id: &str, page: (u32, u32)) -> Result<Around, Problem> {
    if let Some(item) = direct::get(settings, id)? {
        let ancestors = item.record.archival.iter().flat_map(|a| &a.ancestors);
        let ancestors = ancestors.filter_map(|l| Some((None, label(l)?))).collect();
        return Ok(Around {
            outgoing: item.clone(),
            item,
            ancestors,
            linked: HashMap::new(),
            parts: Page::default(),
        });
    }
    let item = match store.change(id)? {
        None => return Err(Problem::not_found()),
        Some(Change::Deleted { .. }) => return Err(crate::api::gone()),
        Some(Change::Present(item)) => *item,
    };
    let given = item.record.archival.iter().flat_map(|a| &a.ancestors);
    let ids: Vec<&str> = links_of(&item.record)
        .filter_map(|l| l.record_id.as_deref())
        .take(MAX_LINKS)
        .collect();
    let linked: HashMap<String, (String, String)> = ids
        .iter()
        .zip(store.resolve(&item.source, &ids)?)
        .filter_map(|(id, found)| Some(((*id).to_owned(), found?)))
        .collect();
    let mut ancestors: Vec<(Option<String>, String)> = given
        .filter_map(|l| {
            let found = l.record_id.as_ref().and_then(|id| linked.get(id));
            let name = found.map(|f| f.1.clone()).or_else(|| label(l))?;
            Some((found.map(|f| f.0.clone()), name))
        })
        .collect();
    if ancestors.is_empty() {
        ancestors = climb(store, &item)?;
    }
    let parts = store.children(id, (page.0 - 1) * page.1, page.1)?;
    Ok(Around {
        outgoing: outgoing(store, settings, &item)?,
        item,
        ancestors,
        linked,
        parts,
    })
}

/// The levels above, by the parents the records name, from the top.
fn climb(store: &Store, item: &Published) -> Result<Vec<(Option<String>, String)>, Problem> {
    let mut out: Vec<(Option<String>, String)> = Vec::new();
    let mut link = parent(item).cloned();
    while let Some(l) = link.take()
        && out.len() < MAX_LEVELS
    {
        let above = match &l.record_id {
            Some(id) => store.get(&silene_store::public_id(&item.source, id))?,
            None => None,
        };
        match above {
            Some(above) => {
                if above.id == item.id || out.iter().any(|o| o.0.as_ref() == Some(&above.id)) {
                    break;
                }
                link = parent(&above).cloned();
                out.push((Some(above.id.clone()), title(&above)));
            }
            None => out.extend(label(&l).map(|name| (None, name))),
        }
    }
    out.reverse();
    Ok(out)
}

/// Rows of a table of labels and values: a label met again gathers its values.
#[derive(Default)]
struct Rows(Vec<(String, Vec<Value>)>);

impl Rows {
    fn add(&mut self, label: impl Into<String>, value: Value) {
        let label = label.into();
        match self.0.iter_mut().find(|r| r.0 == label) {
            Some(row) => row.1.push(value),
            None => self.0.push((label, vec![value])),
        }
    }

    fn values(self) -> Vec<Value> {
        self.0
            .into_iter()
            .map(|(label, values)| context!(label, values))
            .collect()
    }
}

struct Sections<'a> {
    visit: &'a Visit,
    linked: &'a HashMap<String, (String, String)>,
    /// Whether the record is published, and what it cites with it.
    linking: bool,
    out: Vec<Value>,
}

impl Sections<'_> {
    fn entity(&self, id: Option<String>) -> Option<String> {
        id.filter(|_| self.linking).map(|id| self.visit.entity(&id))
    }

    fn say(&self, key: &str) -> &'static str {
        self.visit.say(key)
    }

    fn push(&mut self, key: &str, rows: Rows, texts: Vec<Value>) {
        if !rows.0.is_empty() || !texts.is_empty() {
            let label = self.say(key);
            let rows = rows.values();
            self.out.push(context!(label, rows, texts));
        }
    }

    fn concept(&self, c: &Concept) -> Value {
        let id = names::concept_id(c);
        context! {
            text => c.first_label().or(c.ids.first().map(String::as_str)),
            lang => c.labels.first().and_then(|l| l.lang.as_deref()),
            href => self.entity(id),
        }
    }

    fn place(&self, p: &Place) -> Value {
        let id = names::place_id(p);
        context! {
            text => p.first_name().or(p.ids.first().map(String::as_str)),
            href => self.entity(id),
        }
    }

    fn agent(&self, a: &Agent, before: Option<String>, mut after: Vec<String>) -> Value {
        let life = |d: &Option<DateSpan>| d.as_ref().map(DateSpan::show).unwrap_or_default();
        if a.birth.is_some() || a.death.is_some() {
            let life = format!("{} – {}", life(&a.birth), life(&a.death));
            after.insert(0, life.trim().to_owned());
        }
        let id = names::agent_id(a);
        context! {
            before,
            text => a.first_name().or(a.ids.first().map(String::as_str)),
            href => self.entity(id),
            after => (!after.is_empty()).then(|| after.join(", ")),
        }
    }

    fn reserve(&self, certainty: Certainty) -> Option<String> {
        match certainty {
            Certainty::Uncertain | Certainty::Superseded => {
                let key = format!("certainty.{}", code(certainty));
                Some(self.say(&key).to_owned())
            }
            // The bounds were computed, not the words shown.
            Certainty::Stated | Certainty::Derived => None,
        }
    }

    /// The agent, never without what the source holds back.
    fn participant(&self, p: &Participation) -> Value {
        let before = (p.attribution != Attribution::Direct).then(|| {
            self.say(&format!("attribution.{}", code(p.attribution)))
                .to_owned()
        });
        let mut after: Vec<String> = Vec::new();
        after.extend(p.attribution_label.as_ref().map(|l| l.value.clone()));
        after.extend(self.reserve(p.certainty));
        after.extend(p.extent.clone());
        self.agent(&p.agent, before, after)
    }

    fn role(&self, p: &Participation, kind: Kind) -> String {
        if let Some(label) = p.role_label.as_ref().and_then(Concept::first_label) {
            let mut chars = label.chars();
            return chars
                .next()
                .map(|c| c.to_uppercase().chain(chars).collect())
                .unwrap_or_default();
        }
        if p.role == Role::Creator && kind == Kind::Publication {
            return self.say("role.creator.publication").to_owned();
        }
        self.say(&format!("role.{}", code(p.role))).to_owned()
    }

    fn date(&self, d: &DateSpan) -> Value {
        context! {
            text => d.show(),
            lang => d.display.as_ref().and_then(|t| t.lang.as_deref()),
            after => self.reserve(d.certainty),
        }
    }

    fn link(&self, link: &Link) -> Option<Value> {
        let found = link.record_id.as_ref().and_then(|id| self.linked.get(id));
        if let Some((id, name)) = found {
            return Some(context!(text => name, href => self.visit.record(id)));
        }
        match &link.uri {
            Some(uri) => Some(outside(uri, link.label.as_ref().map(|l| l.value.as_str()))),
            // A record that is not published is not hinted at by its number.
            None => link.label.as_ref().map(plain),
        }
    }

    /// The events that made the thing: who, when, where.
    fn making(&mut self, item: &Published) {
        let kind = item.record.kind;
        let key = match kind {
            Kind::Publication => "section.publication",
            Kind::Image => "section.capture",
            Kind::Exhibition => "section.exhibition",
            _ => "section.making",
        };
        let events: Vec<&Event> = item
            .record
            .events
            .iter()
            .filter(|e| is_making(e.kind, kind))
            .collect();
        let dated = events.iter().filter(|e| e.date.is_some()).count();
        let (mut rows, mut texts) = (Rows::default(), Vec::new());
        for e in events {
            let named = e.label.as_ref().and_then(Concept::first_label);
            for p in &e.participations {
                rows.add(self.role(p, kind), self.participant(p));
            }
            if let Some(d) = &e.date {
                // Several dates: each says what it is the date of.
                let label = if dated > 1 {
                    let own = self.say(&format!("event.{}", code(e.kind)));
                    named.unwrap_or(own)
                } else {
                    self.say("field.date")
                };
                rows.add(label, self.date(d));
            }
            for p in &e.places {
                rows.add(self.say("field.place"), self.place(p));
            }
            for (label, terms) in [
                ("field.culture", &e.cultures),
                ("field.material", &e.materials),
                ("field.technique", &e.techniques),
            ] {
                for c in terms {
                    rows.add(self.say(label), self.concept(c));
                }
            }
            texts.extend(e.descriptions.iter().map(plain));
        }
        self.push(key, rows, texts);
    }

    /// The rest of its life, one line an event, in the order of the source.
    fn history(&mut self, item: &Published) {
        let mut rows = Rows::default();
        for e in &item.record.events {
            if is_making(e.kind, item.record.kind) {
                continue;
            }
            let label = e
                .label
                .as_ref()
                .and_then(Concept::first_label)
                .unwrap_or_else(|| self.say(&format!("event.{}", code(e.kind))))
                .to_owned();
            if let Some(d) = &e.date {
                rows.add(label.clone(), self.date(d));
            }
            for p in &e.places {
                rows.add(label.clone(), self.place(p));
            }
            for p in &e.participations {
                let mut after = vec![self.role(p, item.record.kind)];
                after.extend(self.reserve(p.certainty));
                rows.add(label.clone(), self.agent(&p.agent, None, after));
            }
            for c in e.materials.iter().chain(&e.techniques).chain(&e.cultures) {
                rows.add(label.clone(), self.concept(c));
            }
            for d in &e.descriptions {
                rows.add(label.clone(), plain(d));
            }
        }
        let texts = self.notes(
            item,
            &[
                NoteKind::Provenance,
                NoteKind::Exhibition,
                NoteKind::Bibliography,
            ],
        );
        self.push("section.history", rows, texts);
    }

    fn notes(&self, item: &Published, kinds: &[NoteKind]) -> Vec<Value> {
        let own = |n: &Note| match n.kind {
            NoteKind::Abstract
            | NoteKind::TableOfContents
            | NoteKind::Provenance
            | NoteKind::Exhibition
            | NoteKind::Bibliography => Some(self.say(&format!("note.{}", code(n.kind)))),
            _ => None,
        };
        kinds
            .iter()
            .flat_map(|k| item.record.notes.iter().filter(move |n| n.kind == *k))
            .map(|n| {
                context! {
                    label => n.label.as_deref().or(own(n)),
                    text => n.text.value.as_str(),
                    lang => n.text.lang.as_deref(),
                }
            })
            .collect()
    }

    fn subjects(&mut self, item: &Published) {
        let mut rows = Rows::default();
        for s in &item.record.subjects {
            let (key, value) = match &s.kind {
                SubjectKind::Concept { concept } => {
                    let key = if s.depicted { "depicted" } else { "subject" };
                    (key, self.concept(concept))
                }
                SubjectKind::Agent { agent } => ("people", self.agent(agent, None, vec![])),
                SubjectKind::Place { place } => ("subject_place", self.place(place)),
                SubjectKind::Period { date } => ("period", self.date(date)),
                SubjectKind::Work { link } => match self.link(link) {
                    Some(value) => ("work", value),
                    None => continue,
                },
            };
            rows.add(self.say(&format!("field.{key}")), value);
        }
        self.push("section.subjects", rows, Vec::new());
    }

    fn context(&mut self, item: &Published) {
        let Some(a) = &item.record.archival else {
            return;
        };
        let mut rows = Rows::default();
        // Without a type, the level is already said above the title.
        if let Some(level) = a.level.as_ref().filter(|_| !item.record.types.is_empty()) {
            rows.add(self.say("field.level"), context!(text => level));
        }
        let mut texts = Vec::new();
        for (key, values) in [
            ("field.history", &a.history),
            ("field.arrangement", &a.arrangement),
            ("field.access", &a.access),
        ] {
            for (i, t) in values.iter().enumerate() {
                let label = (i == 0).then(|| self.say(key));
                texts.push(context!(label, text => t.value.as_str(), lang => t.lang.as_deref()));
            }
        }
        self.push("section.context", rows, texts);
    }

    fn details(&mut self, item: &Published) {
        let r = &item.record;
        let mut rows = Rows::default();
        for (key, concepts) in [
            ("field.type", &r.types),
            ("field.material", &r.materials),
            ("field.technique", &r.techniques),
        ] {
            for c in concepts {
                rows.add(self.say(key), self.concept(c));
            }
        }
        for d in &r.dimensions {
            rows.add(
                self.say("field.dimensions"),
                context!(text => self.dimension(d)),
            );
        }
        for n in &r.notes {
            let key = match n.kind {
                NoteKind::Extent => "field.extent",
                NoteKind::Inscription => "field.inscription",
                _ => continue,
            };
            rows.add(
                n.label.clone().unwrap_or_else(|| self.say(key).to_owned()),
                plain(&n.text),
            );
        }
        if let Some(e) = &r.edition {
            if let Some(s) = &e.statement {
                rows.add(self.say("field.edition"), plain(s));
            }
            for s in &e.series {
                rows.add(self.say("field.series"), plain(s));
            }
        }
        for l in &r.languages {
            let name = language_name(self.visit.language, l).unwrap_or(l);
            rows.add(self.say("field.language"), context!(text => name));
        }
        for c in &r.collections {
            rows.add(self.say("field.collection"), self.concept(c));
        }
        if let Some(h) = &r.holder {
            rows.add(self.say("field.holder"), self.agent(h, None, vec![]));
        }
        if let Some(d) = &r.on_display {
            rows.add(self.say("field.on_display"), plain(d));
        }
        for i in &r.identifiers {
            let label = match (&i.source, i.kind) {
                (Some(source), IdentifierKind::Other) => source.clone(),
                _ => self.say(&format!("identifier.{}", code(i.kind))).to_owned(),
            };
            let resolver = match i.kind {
                IdentifierKind::Doi => Some("https://doi.org/"),
                IdentifierKind::Ark => Some("https://n2t.net/"),
                _ => None,
            };
            let value = match resolver {
                Some(base) if !i.value.contains("://") => {
                    outside(&format!("{base}{}", i.value), Some(&i.value))
                }
                _ => outside(&i.value, None),
            };
            rows.add(label, value);
        }
        if self.visit.settings.sources.contains_key(&item.source) {
            let name = self.visit.settings.source_label(&item.source);
            rows.add(self.say("field.source"), context!(text => name));
        }
        self.push("section.details", rows, Vec::new());
    }

    fn dimension(&self, d: &Dimension) -> String {
        if let Some(text) = &d.display {
            return text.value.clone();
        }
        let mut out = d.kind.first_label().unwrap_or_default().to_owned();
        if let Some(value) = d.value {
            let mut value = value.to_string();
            if self.visit.language == crate::Language::French {
                value = value.replace('.', ",");
            }
            out.push_str(&format!(" {value}"));
            if let Some(unit) = &d.unit {
                out.push_str(&format!("\u{A0}{unit}"));
            }
        }
        if let Some(part) = &d.part {
            out.push_str(&format!(" ({part})"));
        }
        out.trim().to_owned()
    }

    fn links(&mut self, item: &Published, path_shown: bool, parts_shown: bool) {
        let mut rows = Rows::default();
        for r in &item.record.relations {
            let (key, own) = match r {
                Relation::PartOf { .. } if path_shown => continue,
                Relation::PartOf { .. } => ("part_of", None),
                // They are listed below with their pictures.
                Relation::HasPart { .. } if parts_shown => continue,
                Relation::HasPart { .. } => ("has_part", None),
                Relation::Reproduces { .. } => ("reproduces", None),
                Relation::ShownIn { .. } => ("shown_in", None),
                Relation::Shows { .. } => ("shows", None),
                Relation::Related { label, .. } => ("related", label.as_ref()),
            };
            if let Some(value) = self.link(relation_link(r)) {
                let label = own.map_or(self.say(&format!("field.{key}")), |l| &l.value);
                rows.add(label, value);
            }
        }
        for m in &item.record.media {
            let key = match m.kind {
                MediaKind::Page => "record.see_catalogue",
                MediaKind::IiifManifest => "record.see_images",
                MediaKind::Document => "record.see_document",
                MediaKind::Audio => "record.see_audio",
                MediaKind::Video => "record.see_video",
                MediaKind::Image
                | MediaKind::Thumbnail
                | MediaKind::IiifImage
                | MediaKind::LocalFile => continue,
            };
            let text = m.label.as_ref().map_or(self.say(key), |l| &l.value);
            rows.add(self.say("section.links"), outside(&m.url, Some(text)));
        }
        self.push("section.links", rows, Vec::new());
    }

    fn rights(&mut self, item: &Published) {
        let mut rows = Rows::default();
        for r in &item.record.rights {
            let label = self.say(&format!("right.{}", code(r.scope)));
            let text = r.statement.as_ref().map(|t| t.value.as_str());
            match (&r.uri, text) {
                (Some(uri), text) => rows.add(label, outside(uri, text)),
                (None, Some(text)) => rows.add(label, context!(text)),
                (None, None) => {}
            }
            if let Some(h) = &r.holder {
                rows.add(label, self.agent(h, None, vec![]));
            }
            if let Some(c) = &r.credit {
                rows.add(label, plain(c));
            }
        }
        self.push("section.rights", rows, Vec::new());
    }

    fn more(&mut self, item: &Published) {
        let mut rows = Rows::default();
        for (name, values) in &item.record.extra {
            for v in values {
                rows.add(name.clone(), plain(v));
            }
        }
        let texts = self.notes(item, &[NoteKind::Other]);
        self.push("section.more", rows, texts);
    }
}

fn is_making(event: EventKind, of: Kind) -> bool {
    match event {
        EventKind::Production
        | EventKind::Conception
        | EventKind::Publication
        | EventKind::Capture => true,
        EventKind::Exhibition => of == Kind::Exhibition,
        _ => false,
    }
}

fn sections(visit: &Visit, item: &Published, around: Option<&Around>) -> Vec<Value> {
    let nothing = HashMap::new();
    let mut s = Sections {
        visit,
        linked: around.map_or(&nothing, |a| &a.linked),
        linking: around.is_some() && !direct::holds(&visit.settings, item),
        out: Vec::new(),
    };
    let described = |s: &mut Sections| {
        let texts = s.notes(
            item,
            &[
                NoteKind::Description,
                NoteKind::Abstract,
                NoteKind::TableOfContents,
            ],
        );
        s.push("section.description", Rows::default(), texts);
    };
    // An archival unit and an exhibition are first what their text says.
    if matches!(item.record.kind, Kind::ArchivalUnit | Kind::Exhibition) {
        described(&mut s);
        s.making(item);
    } else {
        s.making(item);
        described(&mut s);
    }
    s.context(item);
    s.details(item);
    s.subjects(item);
    s.history(item);
    s.links(
        item,
        around.is_some_and(|a| !a.ancestors.is_empty()),
        around.is_some_and(|a| a.parts.total > 0),
    );
    s.rights(item);
    s.more(item);
    s.out
}

/// The little search engines read: schema.org, plain statements only.
fn json_ld(item: &Published, address: &str) -> Json {
    let r = &item.record;
    let kind = match r.kind {
        Kind::Publication if r.identifiers.iter().any(|i| i.kind == IdentifierKind::Isbn) => "Book",
        Kind::ArchivalUnit => "ArchiveComponent",
        Kind::Image => "Photograph",
        Kind::Exhibition => "ExhibitionEvent",
        Kind::Set => "Collection",
        Kind::NaturalObject => "Thing",
        _ => "CreativeWork",
    };
    let mut out = json!({
        "@context": "https://schema.org",
        "@type": kind,
        "@id": address,
        "url": address,
        "name": title(item),
    });
    let mut set = |name: &str, value: Json| out[name] = value;
    if let Some(image) = media_url(item) {
        set("image", image.into());
    }
    if let Some(n) = r
        .notes
        .iter()
        .find(|n| matches!(n.kind, NoteKind::Description | NoteKind::Abstract))
    {
        set("description", n.text.value.clone().into());
    }
    let marks: Vec<&str> = r.identifiers.iter().map(|i| i.value.as_str()).collect();
    if !marks.is_empty() {
        set("identifier", marks.into());
    }
    let date = first_date(item).filter(|d| d.certainty != Certainty::Uncertain);
    if r.kind == Kind::Exhibition {
        for (name, point) in [
            ("startDate", date.and_then(|d| d.begin)),
            ("endDate", date.and_then(|d| d.end)),
        ] {
            if let Some(point) = point {
                set(name, point.to_iso().into());
            }
        }
        return out;
    }
    if r.kind == Kind::NaturalObject {
        return out;
    }
    let names: Vec<Json> = makers(item)
        .into_iter()
        .map(|n| json!({"name": n}))
        .collect();
    if !names.is_empty() {
        set("creator", names.into());
    }
    if let Some(d) = date.filter(|d| d.has_bounds()) {
        let iso = |p: Option<silene_model::Point>| p.map(|p| p.to_iso()).unwrap_or_default();
        let text = if d.begin == d.end {
            iso(d.begin)
        } else {
            format!("{}/{}", iso(d.begin), iso(d.end))
        };
        set("dateCreated", text.into());
    }
    if !r.languages.is_empty() {
        set("inLanguage", r.languages.clone().into());
    }
    let licence = r
        .rights
        .iter()
        .find(|x| x.scope == RightScope::Work)
        .and_then(|x| x.uri.clone());
    if let Some(uri) = licence {
        set("license", uri.into());
    }
    out
}

fn credit(item: &Published) -> Option<String> {
    let right = item
        .record
        .rights
        .iter()
        .find(|r| r.scope == RightScope::Image)?;
    let said = right.credit.as_ref().or(right.statement.as_ref());
    said.map(|t| t.value.clone())
        .or_else(|| right.holder.as_ref()?.first_name().map(str::to_owned))
}

/// The record itself, without what stands around it in the catalogue.
fn article(visit: &Visit, item: &Published, around: Option<&Around>) -> Value {
    let r = &item.record;
    let shown = title(item);
    let others: Vec<Value> = r
        .titles
        .iter()
        .filter(|t| t.text.value != shown)
        .map(|t| plain(&t.text))
        .collect();
    let line = makers(item)
        .into_iter()
        .map(str::to_owned)
        .chain(first_date(item).map(DateSpan::show))
        .collect::<Vec<_>>()
        .join(" · ");
    let picture = media_url(item).map(|src| {
        let label = r.media.iter().find_map(|m| m.label.as_ref());
        context! {
            src,
            alt => match label {
                Some(l) => l.value.clone(),
                None => format!("{} {shown}", visit.say("record.picture_of")),
            },
            credit => credit(item),
        }
    });
    context! {
        title => shown,
        title_lang => r.title().and_then(|t| t.lang.as_deref()),
        other_titles => others,
        kind => visit.kind(item),
        line,
        picture,
        sections => sections(visit, item, around),
    }
}

/// The `<article>` of a record not published yet, for the operator who
/// decides. It links to nothing in the catalogue.
#[allow(dead_code)] // Called by the administration.
pub(crate) fn fragment(
    item: &Published,
    settings: Arc<Settings>,
    language: Language,
) -> Result<String, Problem> {
    let visit = Visit {
        settings,
        language,
        asked: false,
        path: String::new(),
        params: Params::default(),
    };
    visit.render("article.html", article(&visit, item, None))
}

/// The forms a record's own address gives, to who asks for them.
const NEGOTIATED: [&str; 4] = [LINKED_ART, "ttl", "nt", "json"];

pub(super) async fn show(
    State(state): State<AppState>,
    Extension(who): Extension<Who>,
    Path(id): Path<String>,
    uri: Uri,
    asked: HeaderMap,
) -> Response {
    let settings = state.settings();
    let forms: Vec<(&str, &str)> = [("", "text/html")]
        .into_iter()
        .chain(NEGOTIATED.iter().filter_map(|name| {
            let format = settings.formats.iter().find(|f| f.name == *name)?;
            Some((*name, format.mime))
        }))
        .collect();
    let mimes: Vec<&str> = forms.iter().map(|f| f.1).collect();
    let form = forms[preferred(&asked, &mimes)].0;
    if !form.is_empty() {
        let mut out = in_form(&state, who, &id, form, &asked)
            .await
            .into_response();
        vary(&mut out);
        return out;
    }
    paged(state, uri, asked, async move |state, visit| {
        let page = (visit.params.page()?.0, PARTS);
        if page.0.saturating_mul(PARTS) > silene_store::MAX_DEPTH {
            return Err(Problem::parameter("page", "Out of bounds."));
        }
        let settings = visit.settings.clone();
        let around = ask(state, move |s| look(s, &settings, &id, page)).await?;
        let item = &around.item;
        let settings = &visit.settings;
        let address = settings.url(&format!("/records/{}", item.id));
        // `<` would close the script element; JSON has another way to write it.
        let json_ld = json_ld(&around.outgoing, &address)
            .to_string()
            .replace('<', "\\u003c");
        let formats: Vec<Value> = settings
            .formats
            .iter()
            .filter(|f| direct::offers(settings, f, &around.outgoing))
            .map(|f| {
                context! {
                    label => f.label,
                    mime => f.mime,
                    href => f.path(&item.id),
                }
            })
            .collect();
        let ancestors: Vec<Value> = around
            .ancestors
            .iter()
            .map(|(id, text)| context!(text, href => id.as_ref().map(|id| visit.record(id))))
            .collect();
        let parts_label = visit.say(if item.record.kind == Kind::ArchivalUnit {
            "record.parts"
        } else {
            "record.parts_set"
        });
        let around = context! {
            address,
            formats,
            json_ld => Value::from_safe_string(json_ld),
            ancestors,
            parts => visit.items(&around.parts),
            parts_label,
            pager => visit.pager(page, around.parts.total),
            updated => item.updated.as_str(),
            updated_day => item.updated.split('T').next(),
            ..article(&visit, item, Some(&around))
        };
        // The names of the records around it change without it: no date.
        Ok((visit.render("record.html", around)?, None))
    })
    .await
}

/// Every key made from a name of the model, for the test of the word table.
#[cfg(test)]
pub(super) fn every_key() -> Vec<String> {
    use silene_model::Domain;
    use silene_store::EntityKind;
    fn all<T: Serialize>(prefix: &str, values: &[T]) -> Vec<String> {
        values
            .iter()
            .map(|v| format!("{prefix}.{}", code(v)))
            .collect()
    }
    [
        all(
            "domain",
            &[
                Domain::Library,
                Domain::Archive,
                Domain::Museum,
                Domain::Gallery,
                Domain::Photo,
                Domain::General,
            ],
        ),
        all(
            "kind",
            &[
                Kind::HumanMadeObject,
                Kind::NaturalObject,
                Kind::Object,
                Kind::Publication,
                Kind::ArchivalUnit,
                Kind::Image,
                Kind::Audiovisual,
                Kind::Exhibition,
                Kind::Set,
            ],
        ),
        all(
            "event",
            &[
                EventKind::Production,
                EventKind::Conception,
                EventKind::Publication,
                EventKind::Acquisition,
                EventKind::Provenance,
                EventKind::Find,
                EventKind::Modification,
                EventKind::Exhibition,
                EventKind::Capture,
                EventKind::Use,
                EventKind::Move,
                EventKind::Destruction,
                EventKind::Other,
            ],
        ),
        all(
            "role",
            &[
                Role::Creator,
                Role::Photographer,
                Role::Contributor,
                Role::Publisher,
                Role::Printer,
                Role::Commissioner,
                Role::Curator,
                Role::PreviousOwner,
                Role::Acquirer,
                Role::Finder,
                Role::Restorer,
                Role::Organizer,
                Role::Other,
            ],
        ),
        all(
            "attribution",
            &[
                Attribution::AttributedTo,
                Attribution::WorkshopOf,
                Attribution::CircleOf,
                Attribution::FollowerOf,
                Attribution::MannerOf,
                Attribution::After,
                Attribution::FormerlyAttributedTo,
            ],
        ),
        all("certainty", &[Certainty::Uncertain, Certainty::Superseded]),
        all(
            "note",
            &[
                NoteKind::Abstract,
                NoteKind::TableOfContents,
                NoteKind::Provenance,
                NoteKind::Exhibition,
                NoteKind::Bibliography,
            ],
        ),
        all(
            "identifier",
            &[
                IdentifierKind::Inventory,
                IdentifierKind::CallNumber,
                IdentifierKind::Isbn,
                IdentifierKind::Issn,
                IdentifierKind::Ark,
                IdentifierKind::Doi,
                IdentifierKind::Local,
                IdentifierKind::Other,
            ],
        ),
        all(
            "right",
            &[RightScope::Work, RightScope::Image, RightScope::Metadata],
        ),
        all(
            "entity",
            &[
                EntityKind::Agent.name(),
                EntityKind::Place.name(),
                EntityKind::Concept.name(),
                EntityKind::Event.name(),
                EntityKind::Set.name(),
            ],
        ),
    ]
    .concat()
}
