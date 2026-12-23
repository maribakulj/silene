use super::{Entity, document, kind, push};
use crate::{
    Site,
    crm::terms::*,
    names::{self, EntityKind},
    vocab::{Facet, align, stated},
};
use serde_json::{Map, Value, json};
use silene_model::*;
use std::collections::BTreeMap;

/// The things a record names: each method gives the reference to put in its
/// document, and keeps the document of the thing itself.
pub(super) struct Entities<'a> {
    pub site: &'a Site,
    /// The public identifier of the record.
    record: &'a str,
    found: BTreeMap<String, Entity>,
}

impl<'a> Entities<'a> {
    pub fn new(site: &'a Site, record: &'a str) -> Self {
        let found = BTreeMap::new();
        Self {
            site,
            record,
            found,
        }
    }

    pub fn finish(self) -> Vec<Entity> {
        self.found.into_values().collect()
    }

    fn keep(&mut self, id: String, kind: EntityKind, document: Value) {
        match self.found.get_mut(&id).map(|e| &mut e.document) {
            // Named twice: what the first mention did not say is added.
            Some(Value::Object(known)) => {
                for (property, value) in document.as_object().into_iter().flatten() {
                    if !known.contains_key(property) {
                        known.insert(property.clone(), value.clone());
                    }
                }
            }
            _ => {
                let entity = Entity {
                    id: id.clone(),
                    kind,
                    document,
                };
                self.found.insert(id, entity);
            }
        }
    }

    /// What belongs to this record alone.
    pub fn own(
        &mut self,
        (id, of, class): (String, EntityKind, &str),
        label: &str,
        properties: Map<String, Value>,
    ) -> Value {
        let url = self.site.entity_url(&id);
        self.keep(id, of, document(&url, class, label, properties));
        json!({"id": url, "type": class, "_label": label})
    }

    /// The document and the reference of something with names and addresses.
    fn named(
        &mut self,
        (id, of, class): (String, EntityKind, &str),
        labels: &[Text],
        iris: &[String],
        mut properties: Map<String, Value>,
    ) -> Value {
        let url = self.site.entity_url(&id);
        let same = equivalent(iris, class);
        let label = match (labels.first(), iris.first()) {
            (Some(label), _) => label.value.clone(),
            (None, iri) => iri.cloned().unwrap_or_default(),
        };
        for name in labels {
            let name = self.name(name, None);
            push(&mut properties, "identified_by", name);
        }
        let mut reference = json!({"id": url, "type": class, "_label": label});
        if !same.is_empty() {
            reference["equivalent"] = json!(same);
            properties.insert("equivalent".into(), json!(same));
        }
        self.keep(id, of, document(&url, class, &label, properties));
        reference
    }

    pub fn name(&mut self, text: &Text, term: Option<Term>) -> Value {
        let mut out = json!({"type": "Name", "content": text.value});
        if let Some(term) = term {
            out["classified_as"] = json!([kind(term)]);
        }
        self.in_language(&mut out, text);
        out
    }

    pub fn statement(&mut self, term: Term, text: &Text) -> Value {
        let mut term = kind(term);
        term["classified_as"] = json!([kind(BRIEF_TEXT)]);
        let mut out = json!({
            "type": "LinguisticObject",
            "classified_as": [term],
            "content": text.value,
        });
        self.in_language(&mut out, text);
        out
    }

    fn in_language(&mut self, out: &mut Value, text: &Text) {
        if let Some(language) = text.lang.as_deref().and_then(|l| self.language(l)) {
            out["language"] = json!([language]);
        }
    }

    pub fn language(&mut self, code: &str) -> Option<Value> {
        self.concept(Facet::Language, &Concept::label(code))
    }

    pub fn kind(&mut self, concept: &Concept) -> Option<Value> {
        self.concept(Facet::Type, concept)
    }

    /// The concept of the AAT if it has it, ours being its equal.
    pub fn concept(&mut self, facet: Facet, concept: &Concept) -> Option<Value> {
        let class = class_of(facet);
        let id = names::concept_id(concept)?;
        let mut iris: Vec<String> = concept.known_as().map(str::to_owned).collect();
        let aligned = match facet {
            Facet::Type | Facet::Material | Facet::Technique => stated(concept),
            _ => align(facet, concept),
        };
        let aligned = aligned.and_then(|a| address(&a.iri));
        iris.extend(aligned.clone().filter(|a| !iris.contains(a)));
        let own = (id, EntityKind::Concept, class);
        let reference = self.named(own, &concept.labels, &iris, Map::new());
        let Some(aligned) = aligned else {
            return Some(reference);
        };
        // A reader of Linked Art looks for the address it knows.
        iris.retain(|i| *i != aligned);
        let mut same = equivalent(&iris, class);
        same.push(json!({"id": reference["id"], "type": class}));
        Some(json!({
            "id": aligned,
            "type": class,
            "_label": reference["_label"],
            "equivalent": same,
        }))
    }

    /// A person or a group. Linked Art has nothing between them: an agent the
    /// source does not say is either, or that it names to say nobody knows,
    /// gives nothing here. Birth and death make a person.
    pub fn agent(&mut self, agent: &Agent) -> Option<Value> {
        let lived = agent.birth.is_some() || agent.death.is_some();
        let (class, begin, end) = match agent.kind {
            AgentKind::Unknown if !lived => return None,
            AgentKind::Person | AgentKind::Unknown => {
                ("Person", ("born", "Birth"), ("died", "Death"))
            }
            AgentKind::Group => (
                "Group",
                ("formed_by", "Formation"),
                ("dissolved_by", "Dissolution"),
            ),
        };
        let id = names::agent_id(agent)?;
        let mut properties = Map::new();
        for ((property, class), date) in [(begin, &agent.birth), (end, &agent.death)] {
            if let Some(date) = date {
                let mut event = Map::new();
                event.insert("type".into(), json!(class));
                self.date(&mut event, date);
                properties.insert(property.into(), Value::Object(event));
            }
        }
        for nation in &agent.nationalities {
            if let Some(mut nation) = self.kind(nation) {
                nation["classified_as"] = json!([kind(NATIONALITY)]);
                push(&mut properties, "classified_as", nation);
            }
        }
        let own = (id, EntityKind::Agent, class);
        let iris: Vec<_> = agent.known_as().map(str::to_owned).collect();
        Some(self.named(own, &agent.names, &iris, properties))
    }

    /// A sentence that names an agent, with all that is known of who it is.
    pub fn agent_text(&mut self, term: Term, sentence: &Text, agent: &Agent) -> Value {
        let mut out = self.statement(term, sentence);
        let mut known: Vec<_> = agent.names.iter().map(|n| self.name(n, None)).collect();
        known.extend(agent.known_as().map(|iri| {
            json!({
                "type": "Identifier",
                "content": iri,
                "classified_as": [kind(identifier_term(IdentifierKind::Other))],
            })
        }));
        out["identified_by"] = json!(known);
        out
    }

    pub fn place(&mut self, place: &Place) -> Option<Value> {
        let id = names::place_id(place)?;
        let mut properties = Map::new();
        if let Some((lat, lon)) = place.coordinates {
            properties.insert("defined_by".into(), json!(format!("POINT({lon} {lat})")));
        }
        let own = (id, EntityKind::Place, "Place");
        let iris: Vec<_> = place.known_as().map(str::to_owned).collect();
        Some(self.named(own, &place.names, &iris, properties))
    }

    pub fn set(&mut self, set: &Concept) -> Option<Value> {
        let id = names::entity_id(EntityKind::Set, &set.ids, set.first_label())?;
        let mut properties = Map::new();
        push(&mut properties, "classified_as", kind(COLLECTION));
        let own = (id, EntityKind::Set, "Set");
        Some(self.named(own, &set.labels, &set.ids, properties))
    }

    /// An exhibition with a name of its own, and what the record says of it.
    pub fn exhibition(&mut self, name: &Concept, said: &Map<String, Value>) -> Option<Value> {
        let id = names::entity_id(EntityKind::Event, &name.ids, name.first_label())?;
        let mut properties = said.clone();
        properties.remove("type");
        properties.remove("identified_by");
        let own = (id, EntityKind::Event, "Activity");
        let mut reference = self.named(own, &name.labels, &name.ids, properties);
        // Unlike the others, this reference has no room for its equals.
        if let Some(reference) = reference.as_object_mut() {
            reference.remove("equivalent");
        }
        Some(reference)
    }

    pub fn dimension(&mut self, d: &Dimension) -> Option<Value> {
        let value = d.value.filter(|v| v.is_finite())?;
        let unit = Concept::label(d.unit.as_deref()?);
        let unit = self.concept(Facet::Unit, &unit)?;
        let mut out = Map::new();
        out.insert("type".into(), json!("Dimension"));
        out.insert("value".into(), json!(value));
        out.insert("unit".into(), unit);
        if let Some(kind) = self.concept(Facet::Dimension, &d.kind) {
            push(&mut out, "classified_as", kind);
        }
        for text in d.part.iter().map(|p| Text::new(p.as_str())) {
            let name = self.name(&text, None);
            push(&mut out, "identified_by", name);
        }
        if let Some(display) = &d.display {
            let name = self.name(display, None);
            push(&mut out, "identified_by", name);
        }
        Some(Value::Object(out))
    }

    pub fn date(&mut self, event: &mut Map<String, Value>, date: &DateSpan) {
        let mut span = Map::new();
        span.insert("type".into(), json!("TimeSpan"));
        if let Some(display) = &date.display {
            let name = self.name(display, None);
            push(&mut span, "identified_by", name);
        }
        if let Some(begin) = date.begin {
            span.insert("begin_of_the_begin".into(), json!(instant(begin, false)));
        }
        if let Some(end) = date.end {
            span.insert("end_of_the_end".into(), json!(instant(end, true)));
        }
        if span.len() > 1 {
            event.insert("timespan".into(), Value::Object(span));
        }
        if let Some(reserve) = reserve(date) {
            let text = Text::with_lang(format!("date: {reserve}"), Some("en"));
            let text = self.statement(REMARKS, &text);
            push(event, "referred_to_by", text);
        }
    }

    /// A file on the web: what to say of it where it is shown.
    pub fn file(&mut self, media: &Media, url: &str) -> Option<Map<String, Value>> {
        let mut out = Map::new();
        let at = json!([{"id": url, "type": "DigitalObject"}]);
        match media.kind {
            MediaKind::LocalFile => return None,
            MediaKind::IiifImage => {
                let service = json!({
                    "type": "DigitalService",
                    "access_point": at,
                    "conforms_to": [{"id": "http://iiif.io/api/image", "type": "InformationObject"}],
                });
                push(&mut out, "digitally_available_via", service);
            }
            _ => {
                out.insert("access_point".into(), at);
            }
        }
        match media.kind {
            MediaKind::Image | MediaKind::Thumbnail | MediaKind::IiifImage => {
                push(&mut out, "classified_as", kind(DIGITAL_IMAGE));
            }
            MediaKind::Page => push(&mut out, "classified_as", kind(WEB_PAGE)),
            MediaKind::IiifManifest => {
                let model = json!({
                    "id": "http://iiif.io/api/presentation",
                    "type": "InformationObject",
                });
                push(&mut out, "conforms_to", model);
            }
            _ => {}
        }
        if let Some(mime) = &media.mime {
            out.insert("format".into(), json!(mime));
        }
        if let Some(label) = &media.label {
            let name = self.name(label, None);
            push(&mut out, "identified_by", name);
        }
        let mut whole = out.clone();
        for (side, value) in [("width", media.width), ("height", media.height)] {
            let side = Dimension {
                kind: Concept::label(side),
                value: value.map(f64::from),
                unit: Some("px".into()),
                ..Dimension::default()
            };
            if let Some(side) = self.dimension(&side) {
                push(&mut whole, "dimension", side);
            }
        }
        let label = media.label.as_ref().map_or(url, |l| &l.value).to_owned();
        let id = names::digital_id(self.record, url, self.site);
        let own = self.own((id, EntityKind::Digital, "DigitalObject"), &label, whole);
        out.insert("id".into(), own["id"].clone());
        out.insert("type".into(), json!("DigitalObject"));
        out.insert("_label".into(), json!(label));
        Some(out)
    }
}

pub(super) fn class_of(facet: Facet) -> &'static str {
    match facet {
        Facet::Material => "Material",
        Facet::Unit => "MeasurementUnit",
        Facet::Language => "Language",
        _ => "Type",
    }
}

/// What a term that says several things is made of, as the institution told
/// them apart: each has its place beside the term.
pub(super) fn parts(facet: Facet, concept: &Concept) -> impl Iterator<Item = Value> {
    concept.parts().filter_map(move |m| {
        let id = address(&m.iri)?;
        let label = m.label.as_deref().unwrap_or(&id);
        Some(json!({"id": id, "type": class_of(facet), "_label": label}))
    })
}

fn equivalent(iris: &[String], class: &str) -> Vec<Value> {
    iris.iter()
        .filter_map(|i| address(i))
        .map(|i| json!({"id": i, "type": class}))
        .collect()
}

/// A date as written, then its bounds.
pub(super) fn date_words(date: &DateSpan) -> Option<String> {
    let day = |p: Option<Point>| p.map(|p| p.to_iso()).unwrap_or_default();
    let bounds = (date.begin.is_some() || date.end.is_some())
        .then(|| format!("{}/{}", day(date.begin), day(date.end)));
    match (&date.display, bounds) {
        (Some(display), Some(bounds)) => Some(format!("{} ({bounds})", display.value)),
        (Some(display), None) => Some(display.value.clone()),
        (None, bounds) => bounds,
    }
}
