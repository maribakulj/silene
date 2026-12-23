//! Linked Art 1.0 in JSON-LD: a record, and the people, places, concepts,
//! events, sets, images and files it names.
//!
//! As in our CIDOC CRM, only a plain statement of the source makes an agent
//! the one who "carried out" the work.

mod entity;
mod event;

use crate::{
    Site,
    crm::terms::*,
    names::{self, EntityKind},
    vocab::Facet,
};
use entity::Entities;
use serde_json::{Map, Value, json};
use silene_model::*;
use silene_policy::Published;

pub const CONTEXT: &str = "https://linked.art/ns/v1/linked-art.json";
/// The media type of the documents.
pub const MEDIA_TYPE: &str =
    r#"application/ld+json;profile="https://linked.art/ns/v1/linked-art.json""#;

/// Something a record names, with a document of its own.
#[derive(Debug, Clone, PartialEq)]
pub struct Entity {
    /// As [`names::entity_id`] gives it: the same in every record.
    pub id: String,
    pub kind: EntityKind,
    /// Its address is [`Site::entity_url`] of its identifier.
    pub document: Value,
}

/// The document of the thing described; its address is [`Site::record_url`].
pub fn object(published: &Published, site: &Site) -> Value {
    describe(published, site).0
}

/// The documents of all that the record names under an address of this site.
pub fn entities(published: &Published, site: &Site) -> Vec<Entity> {
    describe(published, site).1
}

fn describe(published: &Published, site: &Site) -> (Value, Vec<Entity>) {
    let r: &Record = &published.record;
    let mut w = Writer {
        root: root(r),
        id: site.record_url(&published.id),
        published,
        r,
        doc: Map::new(),
        image: Map::new(),
        entities: Entities::new(site, &published.id),
    };
    w.record();
    let id = w.id.clone();
    let label = r.title().map_or(r.id.as_str(), |t| &t.value);
    let doc = document(&id, w.root.class(), label, w.doc);
    (doc, w.entities.finish())
}

/// The kinds of document Linked Art has for a record of ours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Root {
    Object,
    Text,
    Digital,
    Set,
    Activity,
}

impl Root {
    fn class(self) -> &'static str {
        match self {
            Self::Object => "HumanMadeObject",
            Self::Text => "LinguisticObject",
            Self::Digital => "DigitalObject",
            Self::Set => "Set",
            Self::Activity => "Activity",
        }
    }
}

fn root(r: &Record) -> Root {
    let item = |a: &Archival| matches!(a.level.as_deref(), Some("item" | "piece" | "pièce"));
    match r.kind {
        Kind::Publication => Root::Text,
        Kind::Image | Kind::Audiovisual if is_conceptual(r) => Root::Digital,
        Kind::ArchivalUnit if !r.archival.as_ref().is_some_and(item) => Root::Set,
        Kind::Set => Root::Set,
        Kind::Exhibition => Root::Activity,
        _ => Root::Object,
    }
}

/// A document with what every one needs.
fn document(id: &str, class: &str, label: &str, properties: Map<String, Value>) -> Value {
    let mut doc = json!({
        "@context": CONTEXT,
        "id": id,
        "type": class,
        "_label": label,
    });
    if let Some(doc) = doc.as_object_mut() {
        doc.extend(properties);
        doc.insert("_links".into(), json!({"self": {"href": id}}));
    }
    doc
}

fn push(to: &mut Map<String, Value>, property: &str, value: Value) {
    let list = to
        .entry(property)
        .or_insert_with(|| Value::Array(Vec::new()));
    if let Value::Array(list) = list
        && !list.contains(&value)
    {
        list.push(value);
    }
}

fn kind(term: Term) -> Value {
    json!({"id": aat(term), "type": "Type", "_label": term.1})
}

struct Writer<'a> {
    root: Root,
    id: String,
    published: &'a Published,
    r: &'a Record,
    doc: Map<String, Value>,
    /// The image the thing shows, a document of its own if anything is said
    /// of it.
    image: Map<String, Value>,
    entities: Entities<'a>,
}

impl Writer<'_> {
    fn record(&mut self) {
        let r = self.r;
        self.identified();
        for c in &r.types {
            if let Some(kind) = self.entities.kind(c) {
                push(&mut self.doc, "classified_as", kind);
            }
            for part in entity::parts(Facet::Type, c) {
                push(&mut self.doc, "classified_as", part);
            }
        }
        match self.root {
            Root::Activity => push(&mut self.doc, "classified_as", kind(EXHIBITION)),
            Root::Set => push(&mut self.doc, "classified_as", kind(COLLECTION)),
            _ => {}
        }
        self.texts();
        self.events();
        self.matter();
        self.subjects();
        self.relations();
        self.media();
        self.rights();
        self.finish_image();
    }

    /// A text about the thing.
    fn say(&mut self, term: Term, text: &Text) {
        let statement = self.entities.statement(term, text);
        push(&mut self.doc, "referred_to_by", statement);
    }

    fn say_en(&mut self, term: Term, text: String) {
        self.say(term, &Text::with_lang(text, Some("en")));
    }

    fn identified(&mut self) {
        let r = self.r;
        for title in &r.titles {
            let name = self
                .entities
                .name(&title.text, Some(title_term(title.kind)));
            push(&mut self.doc, "identified_by", name);
        }
        let key = Identifier {
            value: r.id.clone(),
            kind: IdentifierKind::Local,
            source: None,
        };
        for identifier in r.identifiers.iter().chain([&key]) {
            let mut out = json!({
                "type": "Identifier",
                "content": identifier.value,
                "classified_as": [kind(identifier_term(identifier.kind))],
            });
            if let Some(source) = &identifier.source {
                let source = Text::new(source.as_str());
                out["referred_to_by"] = json!([self.entities.statement(REMARKS, &source)]);
            }
            push(&mut self.doc, "identified_by", out);
        }
    }

    fn texts(&mut self) {
        let r = self.r;
        for note in &r.notes {
            let mut statement = self.entities.statement(note_term(note.kind), &note.text);
            if let Some(label) = &note.label {
                statement["identified_by"] = json!([{"type": "Name", "content": label}]);
            }
            push(&mut self.doc, "referred_to_by", statement);
        }
        if let Some(edition) = &r.edition {
            for text in edition.statement.iter().chain(&edition.series) {
                self.say(EDITION, text);
            }
        }
        if let Some(a) = &r.archival {
            let level = a.level.as_deref().map(Concept::label);
            if let Some(level) = level.and_then(|l| self.entities.kind(&l)) {
                push(&mut self.doc, "classified_as", level);
            }
            for (term, texts) in [
                (REMARKS, &a.history),
                (ARRANGEMENT, &a.arrangement),
                (ACCESS, &a.access),
            ] {
                for text in texts {
                    self.say(term, text);
                }
            }
        }
        for (name, texts) in &r.extra {
            for text in texts {
                let value = format!("{name}: {}", text.value);
                self.say(REMARKS, &Text::with_lang(value, text.lang.as_deref()));
            }
        }
        for code in &r.languages {
            match (self.root, self.entities.language(code)) {
                (Root::Text, Some(language)) => push(&mut self.doc, "language", language),
                _ => self.say_en(REMARKS, format!("language: {code}")),
            }
        }
    }

    fn matter(&mut self) {
        let r = self.r;
        for material in &r.materials {
            match self.root {
                Root::Object => {
                    if let Some(m) = self.entities.concept(Facet::Material, material) {
                        push(&mut self.doc, "made_of", m);
                    }
                    for part in entity::parts(Facet::Material, material) {
                        push(&mut self.doc, "made_of", part);
                    }
                }
                _ => self.name_all(note_term(NoteKind::Materials), material),
            }
        }
        for technique in &r.techniques {
            let making = match self.root {
                Root::Object => "produced_by",
                Root::Activity => {
                    self.name_all(note_term(NoteKind::Materials), technique);
                    continue;
                }
                _ => "created_by",
            };
            if let Some(t) = self.entities.concept(Facet::Technique, technique) {
                self.made_with(making, t);
            }
            for part in entity::parts(Facet::Technique, technique) {
                self.made_with(making, part);
            }
        }
        for dimension in &r.dimensions {
            match self.entities.dimension(dimension) {
                Some(d) if self.root != Root::Activity => push(&mut self.doc, "dimension", d),
                _ => self.dimension_text(dimension),
            }
        }
        if let Some(holder) = &r.holder {
            match (self.root, self.entities.agent(holder)) {
                (Root::Object, Some(holder)) => push(&mut self.doc, "current_custodian", holder),
                (Root::Set, Some(holder)) => {
                    let keeping = json!({
                        "type": "Activity",
                        "classified_as": [kind(CURATING)],
                        "carried_out_by": [holder],
                    });
                    push(&mut self.doc, "used_for", keeping);
                }
                _ => {
                    for name in &holder.names {
                        self.say(LOCATION, name);
                    }
                }
            }
        }
        if let Some(room) = &r.on_display {
            self.say(LOCATION, room);
        }
        for collection in &r.collections {
            match (self.root, self.entities.set(collection)) {
                (Root::Activity, _) | (_, None) => self.name_all(REMARKS, collection),
                (_, Some(set)) => push(&mut self.doc, "member_of", set),
            }
        }
    }

    fn name_all(&mut self, term: Term, concept: &Concept) {
        for label in &concept.labels {
            self.say(term, label);
        }
    }

    /// Without a value and a unit, a dimension is a text.
    fn dimension_text(&mut self, d: &Dimension) {
        if let Some(display) = &d.display {
            return self.say(DIMENSIONS, display);
        }
        let Some(value) = d.value else { return };
        let words = [
            d.part.clone(),
            d.kind.first_label().map(str::to_owned),
            Some(value.to_string()),
            d.unit.clone(),
        ];
        let words: Vec<_> = words.into_iter().flatten().collect();
        self.say(DIMENSIONS, &Text::new(words.join(" ")));
    }

    fn subjects(&mut self) {
        for subject in &self.r.subjects {
            let mut property = match subject.depicted {
                true => "represents",
                false => "about",
            };
            let (words, target) = match &subject.kind {
                SubjectKind::Concept { concept } => {
                    if subject.depicted {
                        property = "represents_instance_of_type";
                    }
                    (concept.first_label(), self.entities.kind(concept))
                }
                SubjectKind::Agent { agent } => {
                    let name = agent.first_name();
                    let target = self.entities.agent(agent);
                    if target.is_none() {
                        let text = format!("subject: {}", name.unwrap_or_default());
                        let text = Text::with_lang(text, Some("en"));
                        let text = self.entities.agent_text(REMARKS, &text, agent);
                        push(&mut self.doc, "referred_to_by", text);
                        continue;
                    }
                    (name, target)
                }
                SubjectKind::Place { place } => (place.first_name(), self.entities.place(place)),
                SubjectKind::Period { date } => {
                    if let Some(words) = entity::date_words(date) {
                        self.say_en(REMARKS, format!("subject: {words}"));
                    }
                    continue;
                }
                SubjectKind::Work { link } => {
                    let class = match link.record_id {
                        Some(_) => "HumanMadeObject",
                        None => "PropositionalObject",
                    };
                    let words = link.label.as_ref().map(|l| l.value.as_str());
                    (words, self.target(link, class))
                }
            };
            match (self.root, target) {
                (Root::Object | Root::Digital, Some(t)) => push(&mut self.image, property, t),
                (Root::Text | Root::Set, Some(t)) => push(&mut self.doc, "about", t),
                (_, target) => {
                    let words = words.or(target.as_ref().and_then(|t| t["id"].as_str()));
                    if let Some(words) = words {
                        self.say_en(REMARKS, format!("subject: {words}"));
                    }
                }
            }
        }
    }

    /// What a link leads to, if it leads anywhere.
    fn target(&self, link: &Link, class: &str) -> Option<Value> {
        let uri = link.uri.as_deref().and_then(address);
        let id = match &link.record_id {
            Some(id) => {
                let id = names::public_id(&self.published.source, id);
                self.entities.site.record_url(&id)
            }
            None => uri.clone()?,
        };
        let mut out = json!({"id": id, "type": class});
        if let Some(label) = &link.label {
            out["_label"] = json!(label.value);
        }
        if let Some(uri) = uri.filter(|_| link.record_id.is_some()) {
            out["equivalent"] = json!([{"id": uri, "type": class}]);
        }
        Some(out)
    }

    fn relations(&mut self) {
        let class = self.root.class();
        for relation in &self.r.relations {
            let (link, name, lang) = match relation {
                Relation::PartOf { link } => {
                    let (property, class) = match self.root {
                        Root::Text => ("part_of", class),
                        Root::Object if self.r.kind != Kind::ArchivalUnit => ("part_of", class),
                        Root::Activity => ("part_of", class),
                        // An album, a series: the files in it are its members.
                        _ => ("member_of", "Set"),
                    };
                    let single = property == "part_of" && self.root != Root::Text;
                    match self.target(link, class) {
                        None => self.relation_text("part of", Some("en"), link),
                        Some(whole) if !single => push(&mut self.doc, property, whole),
                        Some(whole) if self.doc.contains_key(property) => {
                            self.related(whole, "part of", Some("en"));
                        }
                        Some(whole) => drop(self.doc.insert(property.into(), whole)),
                    }
                    continue;
                }
                Relation::HasPart { link } => (link, "has part", Some("en")),
                Relation::Reproduces { link } => (link, "reproduces", Some("en")),
                Relation::Shows { link } => (link, "shown there", Some("en")),
                Relation::ShownIn { link } => (link, "shown in", Some("en")),
                Relation::Related { link, label } => match label {
                    Some(l) => (link, l.value.as_str(), l.lang.as_deref()),
                    None => (link, "related to", Some("en")),
                },
            };
            let class = match relation {
                Relation::ShownIn { .. } => "Activity",
                Relation::Shows { .. } => "HumanMadeObject",
                _ => class,
            };
            match self.target(link, class) {
                Some(other) => self.related(other, name, lang),
                None => self.relation_text(name, lang, link),
            }
        }
        let Some(a) = &self.r.archival else { return };
        let path: Vec<_> = a
            .ancestors
            .iter()
            .filter_map(|l| Some(l.label.as_ref()?.value.as_str()))
            .collect();
        if !path.is_empty() {
            self.say(ARRANGEMENT, &Text::new(path.join(" > ")));
        }
        let parent = a.ancestors.last().and_then(|l| self.target(l, "Set"));
        if let Some(parent) = parent.filter(|_| self.root != Root::Activity) {
            push(&mut self.doc, "member_of", parent);
        }
    }

    /// The pattern of Linked Art for a relation it has no property for.
    fn related(&mut self, other: Value, name: &str, lang: Option<&str>) {
        let name = self.entities.name(&Text::with_lang(name, lang), None);
        let relation = json!({
            "type": "AttributeAssignment",
            "identified_by": [name],
            "assigned": [other],
        });
        push(&mut self.doc, "attributed_by", relation);
    }

    fn relation_text(&mut self, name: &str, lang: Option<&str>, link: &Link) {
        if let Some(label) = &link.label {
            let text = format!("{name}: {}", label.value);
            self.say(
                REMARKS,
                &Text::with_lang(text, label.lang.as_deref().or(lang)),
            );
        }
    }

    fn media(&mut self) {
        for media in &self.r.media {
            let Some(url) = address(&media.url) else {
                continue;
            };
            let Some(file) = self.entities.file(media, &url) else {
                continue;
            };
            let own = !matches!(
                media.kind,
                MediaKind::Thumbnail | MediaKind::Page | MediaKind::IiifManifest
            );
            if self.root == Root::Digital && own {
                for (property, value) in file {
                    match value {
                        Value::Array(values) => {
                            for value in values {
                                push(&mut self.doc, &property, value);
                            }
                        }
                        value => {
                            if matches!(property.as_str(), "format") {
                                self.doc.entry(property).or_insert(value);
                            }
                        }
                    }
                }
                continue;
            }
            let file = Value::Object(file);
            match media.kind {
                MediaKind::Image
                | MediaKind::Thumbnail
                | MediaKind::IiifImage
                | MediaKind::Video => {
                    let shown = json!({"type": "VisualItem", "digitally_shown_by": [file]});
                    push(&mut self.doc, "representation", shown);
                }
                _ => {
                    let told = json!({"type": "LinguisticObject", "digitally_carried_by": [file]});
                    push(&mut self.doc, "subject_of", told);
                }
            }
        }
    }

    fn rights(&mut self) {
        for right in &self.r.rights {
            if let Some(credit) = &right.credit {
                self.say(CREDIT, credit);
            }
            let uri = right.uri.as_deref().and_then(address);
            let about = match right.scope {
                RightScope::Work => "",
                RightScope::Image => "image: ",
                RightScope::Metadata => "record: ",
            };
            if let Some(text) = &right.statement {
                let value = format!("{about}{}", text.value);
                self.say(RIGHTS, &Text::with_lang(value, text.lang.as_deref()));
            }
            if let Some(uri) = &uri {
                self.say(RIGHTS, &Text::new(format!("{about}{uri}")));
            }
            for name in right.holder.iter().flat_map(|h| &h.names) {
                self.say_en(RIGHTS, format!("{about}rights holder: {}", name.value));
            }
            if let Some(expires) = right.expires {
                let day = expires.last_day().to_iso();
                self.say_en(RIGHTS, format!("{about}until {day}"));
            }
            // What was made is an image or a text; that is what has rights.
            let mut held = Map::new();
            if let Some(uri) = uri {
                push(
                    &mut held,
                    "classified_as",
                    json!({"id": uri, "type": "Type"}),
                );
            }
            let holder = right.holder.as_ref();
            if let Some(holder) = holder.and_then(|h| self.entities.agent(h)) {
                push(&mut held, "possessed_by", holder);
            }
            if held.is_empty() || right.scope != RightScope::Work {
                continue;
            }
            held.insert("type".into(), json!("Right"));
            match self.root {
                Root::Object | Root::Digital => {
                    push(&mut self.image, "subject_to", Value::Object(held));
                }
                Root::Text => push(&mut self.doc, "subject_to", Value::Object(held)),
                Root::Set | Root::Activity => {}
            }
        }
    }

    fn finish_image(&mut self) {
        if self.image.is_empty() {
            return;
        }
        let property = match self.root {
            Root::Object => "shows",
            Root::Digital => "digitally_shows",
            _ => return,
        };
        let label = self.r.title().map_or(self.r.id.as_str(), |t| &t.value);
        let image = std::mem::take(&mut self.image);
        let id = names::visual_id(&self.published.id);
        let own = (id, EntityKind::Visual, "VisualItem");
        let shown = self.entities.own(own, label, image);
        push(&mut self.doc, property, shown);
    }
}
