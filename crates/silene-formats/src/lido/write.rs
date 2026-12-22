//! LIDO 1.1, with the LIDO Terminology for every type.
//!
//! [`super::read`] is the inverse: a record read, published and written reads
//! back the same.

use super::{
    actor::{default_role, role_of_label, tie_of},
    event::{canonical_event, says_kind},
    values::COMPUTED,
};
use crate::{Site, vocab, xml::XmlWriter};
use silene_model::*;
use silene_policy::Published;
use std::borrow::Cow;

const NAMESPACES: &[(&str, &str)] = &[
    ("xmlns:lido", "http://www.lido-schema.org"),
    ("xmlns:gml", "http://www.opengis.net/gml"),
    ("xmlns:skos", "http://www.w3.org/2004/02/skos/core#"),
    ("xmlns:rdf", "http://www.w3.org/1999/02/22-rdf-syntax-ns#"),
    ("xmlns:xsi", "http://www.w3.org/2001/XMLSchema-instance"),
    (
        "xsi:schemaLocation",
        "http://www.lido-schema.org http://www.lido-schema.org/schema/v1.1/lido-v1.1.xsd",
    ),
];

/// A title no source gave: the format asks for one.
pub(super) const NO_TITLE: &str = "no title in the source";

const URI: &str = lido!("lido00099");
const LOCAL: &str = lido!("lido00100");
const PREFERRED: &str = lido!("lido00169");
const ALTERNATIVE: &str = lido!("lido00170");

/// One `lido:lido` element, ready for an OAI-PMH answer or [`wrap`].
pub fn write(published: &Published, site: &Site) -> String {
    let mut w = Writer(XmlWriter::default());
    w.0.open("lido:lido");
    for (name, value) in NAMESPACES {
        w.0.attr(name, value);
    }
    w.record(published, site);
    w.0.finish()
}

/// A whole document holding records already written by [`write`].
pub fn wrap(records: impl IntoIterator<Item = String>) -> String {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<lido:lidoWrap");
    for (name, value) in NAMESPACES {
        out.push_str(&format!(" {name}=\"{value}\""));
    }
    out.push('>');
    for record in records {
        out.push_str(&record);
    }
    out.push_str("</lido:lidoWrap>");
    out
}

struct Writer(XmlWriter);

impl Writer {
    fn open(&mut self, name: &'static str) -> &mut XmlWriter {
        self.0.open(name)
    }

    fn close(&mut self) {
        self.0.close();
    }

    fn text(&mut self, name: &'static str, text: &Text) {
        self.0
            .open(name)
            .attr_opt("xml:lang", text.lang.as_deref())
            .text(&text.value)
            .close();
    }

    fn typed(&mut self, name: &'static str, kind: &str, value: &str) {
        self.0
            .open(name)
            .attr("lido:type", kind)
            .text(value)
            .close();
    }

    fn uris<'a>(&mut self, name: &'static str, ids: impl Iterator<Item = &'a str>) {
        for id in ids {
            self.typed(name, URI, id);
        }
    }

    /// The identifiers and terms of a concept, inside the element just opened.
    fn concept(&mut self, concept: &Concept) {
        self.uris("lido:conceptID", concept.known_as());
        for label in &concept.labels {
            self.text("lido:term", label);
        }
    }

    /// A term that says several things is followed by each of them, as the
    /// institution told them apart.
    fn with_parts(concepts: &[Concept]) -> impl Iterator<Item = Cow<'_, Concept>> {
        concepts.iter().flat_map(|c| {
            let parts = c.parts().map(|m| {
                let label = m.label.as_deref();
                Cow::Owned(Concept {
                    labels: label.map(Text::new).into_iter().collect(),
                    ids: vec![m.iri.clone()],
                    ..Concept::default()
                })
            });
            std::iter::once(Cow::Borrowed(c)).chain(parts)
        })
    }

    fn concept_in(&mut self, name: &'static str, concept: &Concept) {
        self.open(name);
        self.concept(concept);
        self.close();
    }

    /// A value of the LIDO Terminology and its English word.
    fn code(&mut self, name: &'static str, uri: &str, word: &str) {
        self.open(name);
        self.typed("lido:conceptID", URI, uri);
        self.0
            .open("lido:term")
            .attr("xml:lang", "en")
            .text(word)
            .close();
        self.close();
    }

    fn record(&mut self, published: &Published, site: &Site) {
        let r: &Record = &published.record;
        self.typed("lido:lidoRecID", LOCAL, &published.id);
        for id in r.identifiers.iter().filter(|i| published_id(i)) {
            let kind = if id.value.starts_with("http") {
                URI
            } else {
                LOCAL
            };
            self.open("lido:objectPublishedID")
                .attr("lido:type", kind)
                .attr_opt("lido:source", id.source.as_deref())
                .text(&id.value);
            self.close();
        }
        match r.kind {
            Kind::HumanMadeObject => {
                self.code("lido:category", lido!("lido00096"), "Human-made object");
            }
            Kind::NaturalObject => {
                self.code("lido:category", lido!("lido00817"), "Natural object");
            }
            _ => {}
        }
        // Every text says its own language: the wrapper must not lend one to
        // those that have none.
        self.open("lido:descriptiveMetadata")
            .attr("xml:lang", "und");
        self.classification(r);
        self.identification(published);
        self.open("lido:eventWrap");
        for event in &r.events {
            self.event(event);
        }
        self.close();
        self.relations(r);
        self.close();
        self.open("lido:administrativeMetadata")
            .attr("xml:lang", "und");
        self.administrative(published, site);
        self.close();
    }

    fn classification(&mut self, r: &Record) {
        self.open("lido:objectClassificationWrap");
        self.open("lido:objectWorkTypeWrap");
        for kind in Self::with_parts(&r.types) {
            self.concept_in("lido:objectWorkType", &kind);
        }
        if r.types.is_empty() {
            self.open("lido:objectWorkType");
            self.close();
        }
        self.close();
        self.open("lido:classificationWrap");
        for c in &r.collections {
            self.open("lido:classification")
                .attr("lido:type", lido!("lido01053"));
            self.concept(c);
            self.close();
        }
        for language in &r.languages {
            self.open("lido:classification")
                .attr("lido:type", "language");
            self.0.leaf("lido:term", language);
            self.close();
        }
        if let Some(level) = r.archival.as_ref().and_then(|a| a.level.as_deref()) {
            self.open("lido:classification")
                .attr("lido:type", "level of description");
            self.0.leaf("lido:term", level);
            self.close();
        }
        self.close();
        self.close();
    }

    fn identification(&mut self, published: &Published) {
        let r: &Record = &published.record;
        self.open("lido:objectIdentificationWrap");
        self.open("lido:titleWrap");
        for title in &r.titles {
            let (kind, pref) = match title.kind {
                TitleKind::Preferred => (None, Some(PREFERRED)),
                TitleKind::Alternative => (None, Some(ALTERNATIVE)),
                TitleKind::Former => (Some("former title"), None),
                TitleKind::Translated => (Some("translated title"), None),
                TitleKind::Subtitle => (Some("subtitle"), None),
            };
            self.open("lido:titleSet").attr_opt("lido:type", kind);
            self.open("lido:appellationValue")
                .attr_opt("lido:pref", pref)
                .attr_opt("xml:lang", title.text.lang.as_deref())
                .text(&title.text.value);
            self.close();
            self.close();
        }
        if r.titles.is_empty() {
            let named = r.types.iter().find_map(Concept::first_label);
            self.open("lido:titleSet");
            self.open("lido:appellationValue")
                .attr("lido:label", NO_TITLE)
                .text(named.unwrap_or(&r.id));
            self.close();
            self.close();
        }
        self.close();

        self.open("lido:inscriptionsWrap");
        for note in r.notes.iter().filter(|n| n.kind == NoteKind::Inscription) {
            self.open("lido:inscriptions")
                .attr_opt("lido:type", note.label.as_deref());
            self.open("lido:inscriptionDescription");
            self.text("lido:descriptiveNoteValue", &note.text);
            self.close();
            self.close();
        }
        self.close();
        self.repository(r);

        self.open("lido:displayStateEditionWrap");
        for (name, label) in [
            ("lido:displayState", "state"),
            ("lido:displayEdition", "edition"),
        ] {
            for note in r
                .notes
                .iter()
                .filter(|n| state_or_edition(n) == Some(label))
            {
                self.text(name, &note.text);
            }
        }
        if let Some(statement) = r.edition.as_ref().and_then(|e| e.statement.as_ref()) {
            self.text("lido:displayEdition", statement);
        }
        self.close();

        self.open("lido:objectDescriptionWrap");
        for note in &r.notes {
            self.described(note);
        }
        for (name, texts) in &r.extra {
            for text in texts {
                self.description(Some(name), None, text);
            }
        }
        if let Some(a) = &r.archival {
            for (name, texts) in [
                ("custodial history", &a.history),
                ("arrangement", &a.arrangement),
                ("conditions of access", &a.access),
            ] {
                for text in texts {
                    self.description(Some(name), None, text);
                }
            }
        }
        self.close();

        self.open("lido:objectMeasurementsWrap");
        for d in &r.dimensions {
            self.dimension(d);
        }
        self.close();
        self.matter(r);
        self.close();
    }

    fn repository(&mut self, r: &Record) {
        self.open("lido:repositoryWrap");
        let ids: Vec<_> = r
            .identifiers
            .iter()
            .filter(|i| i.kind != IdentifierKind::Local && !published_id(i))
            .collect();
        if r.holder.is_some() || !ids.is_empty() || r.on_display.is_some() {
            self.open("lido:repositorySet")
                .attr("lido:type", lido!("lido00475"));
            if let Some(holder) = &r.holder {
                self.open("lido:repositoryName");
                self.legal_body(holder);
                self.close();
            }
            for id in ids {
                let (kind, label) = match id.kind {
                    IdentifierKind::Inventory => (lido!("lido00113"), id.source.as_deref()),
                    IdentifierKind::CallNumber => (lido!("lido00190"), id.source.as_deref()),
                    IdentifierKind::Isbn => ("ISBN", None),
                    IdentifierKind::Issn => ("ISSN", None),
                    _ => (id.source.as_deref().unwrap_or("other"), None),
                };
                self.open("lido:workID")
                    .attr("lido:type", kind)
                    .attr_opt("lido:label", label)
                    .text(&id.value);
                self.close();
            }
            if let Some(place) = &r.on_display {
                self.open("lido:repositoryLocation");
                self.open("lido:placeClassification")
                    .attr("lido:type", "on display");
                self.text("lido:term", place);
                self.close();
                self.close();
            }
            self.close();
        }
        self.close();
    }

    fn description(&mut self, kind: Option<&str>, label: Option<&str>, text: &Text) {
        self.open("lido:objectDescriptionSet")
            .attr_opt("lido:type", kind);
        self.open("lido:descriptiveNoteValue")
            .attr_opt("xml:lang", text.lang.as_deref())
            .attr_opt("lido:label", label)
            .text(&text.value);
        self.close();
        self.close();
    }

    fn described(&mut self, note: &Note) {
        if state_or_edition(note).is_some() || note.label.as_deref() == Some("watermark") {
            return;
        }
        let kind = match note.kind {
            // They have elements of their own; the last two are never public.
            NoteKind::Inscription
            | NoteKind::Materials
            | NoteKind::Bibliography
            | NoteKind::Condition
            | NoteKind::Internal => return,
            NoteKind::Description => lido!("lido00117"),
            NoteKind::Provenance => lido!("lido01110"),
            NoteKind::Exhibition => lido!("lido01111"),
            NoteKind::Extent => "extent",
            NoteKind::Abstract => "abstract",
            NoteKind::TableOfContents => "table of contents",
            NoteKind::Other => {
                return self.description(note.label.as_deref(), None, &note.text);
            }
        };
        self.description(Some(kind), note.label.as_deref(), &note.text);
    }

    fn dimension(&mut self, d: &Dimension) {
        self.open("lido:objectMeasurementsSet");
        let raw = d.display.as_ref().filter(|_| d.value.is_none());
        let measured = d.value.is_some() || !d.kind.is_empty();
        if let Some(display) = d.display.as_ref().filter(|_| raw.is_none() || !measured) {
            self.text("lido:displayObjectMeasurements", display);
        }
        if measured {
            self.open("lido:objectMeasurements");
            self.open("lido:measurementsSet");
            self.concept_in("lido:measurementType", &d.kind);
            self.0
                .leaf("lido:measurementUnit", d.unit.as_deref().unwrap_or(""));
            let value = match (d.value, raw) {
                (Some(v), _) => v.to_string(),
                (None, Some(text)) => text.value.clone(),
                (None, None) => String::new(),
            };
            self.0.leaf("lido:measurementValue", &value);
            self.close();
            if let Some(part) = &d.part {
                self.0.leaf("lido:extentMeasurements", part);
            }
            self.close();
        }
        self.close();
    }

    fn terms(&mut self, materials: &[Concept], techniques: &[Concept]) {
        if materials.is_empty() && techniques.is_empty() {
            return;
        }
        self.open("lido:materialsTech");
        for (kind, concepts) in [
            (lido!("lido00132"), materials),
            (lido!("lido00131"), techniques),
        ] {
            for concept in Self::with_parts(concepts) {
                self.open("lido:termMaterialsTech").attr("lido:type", kind);
                self.concept(&concept);
                self.close();
            }
        }
        self.close();
    }

    fn matter(&mut self, r: &Record) {
        self.open("lido:objectMaterialsTechWrap");
        let sentences: Vec<_> = r
            .notes
            .iter()
            .filter(|n| n.kind == NoteKind::Materials)
            .collect();
        if !(sentences.is_empty() && r.materials.is_empty() && r.techniques.is_empty()) {
            self.open("lido:objectMaterialsTechSet");
            for note in sentences {
                self.text("lido:displayMaterialsTech", &note.text);
            }
            self.terms(&r.materials, &r.techniques);
            self.close();
        }
        for note in &r.notes {
            if note.label.as_deref() == Some("watermark") {
                self.open("lido:objectMaterialsTechSet");
                self.open("lido:materialsTech");
                self.open("lido:termMaterialsTech")
                    .attr("lido:type", lido!("lido00427"));
                self.text("lido:term", &note.text);
                for _ in 0..3 {
                    self.close();
                }
            }
        }
        self.close();
    }

    fn event(&mut self, event: &Event) {
        self.open("lido:eventSet");
        self.open("lido:event");
        let (code, word) = canonical_event(event.kind);
        let label = event.label.as_ref();
        let says_kind = label.is_some_and(|l| says_kind(l, event.kind));
        let method = label.filter(|l| {
            matches!(event.kind, EventKind::Acquisition | EventKind::Provenance)
                && (!says_kind || is_method(l))
        });
        let name = label.filter(|_| event.kind == EventKind::Exhibition && !says_kind);
        if let Some(name) = name {
            self.uris("lido:eventID", name.known_as());
        }
        match label {
            Some(label) if method.is_none() && name.is_none() => {
                self.open("lido:eventType");
                if !says_kind {
                    self.typed("lido:conceptID", URI, code);
                }
                self.concept(label);
                self.close();
            }
            _ => self.code("lido:eventType", code, word),
        }
        if let Some(name) = name {
            self.open("lido:eventName");
            for label in &name.labels {
                self.text("lido:appellationValue", label);
            }
            self.close();
        }
        for p in &event.participations {
            self.participation(p, event.kind);
        }
        for culture in &event.cultures {
            self.concept_in("lido:culture", culture);
        }
        if let Some(date) = &event.date {
            self.date("lido:eventDate", date);
        }
        for place in &event.places {
            self.place("lido:eventPlace", place);
        }
        if let Some(method) = method {
            self.concept_in("lido:eventMethod", method);
        }
        if !(event.materials.is_empty() && event.techniques.is_empty()) {
            self.open("lido:eventMaterialsTech");
            self.terms(&event.materials, &event.techniques);
            self.close();
        }
        for text in &event.descriptions {
            self.open("lido:eventDescriptionSet");
            self.text("lido:descriptiveNoteValue", text);
            self.close();
        }
        self.close();
        self.close();
    }

    fn participation(&mut self, p: &Participation, kind: EventKind) {
        self.open("lido:eventActor");
        self.open("lido:actorInRole");
        self.actor(&p.agent);
        // The source's words when they say the role by themselves; else our
        // own word first.
        let said = p.role_label.as_ref().map(|l| role_of_label(l, kind));
        let by_default = p.role_label.is_none() && default_role(kind) == p.role;
        if !by_default || p.role == Role::Creator {
            self.open("lido:roleActor");
            if let Some(label) = &p.role_label {
                self.uris("lido:conceptID", label.known_as());
            }
            let word = role_word(p.role);
            if said != Some(p.role) {
                self.0.leaf("lido:term", word);
            }
            for label in p.role_label.iter().flat_map(|l| &l.labels) {
                self.text("lido:term", label);
            }
            self.close();
        }
        let held = (p.attribution, p.certainty);
        let label = p.attribution_label.as_ref();
        let says_it = label.is_some_and(|l| tie_of(&l.value) == held);
        if !says_it && let Some(word) = qualifier_word(p.attribution, p.certainty) {
            self.0.leaf("lido:attributionQualifierActor", word);
        }
        if let Some(label) = label {
            self.text("lido:attributionQualifierActor", label);
        }
        if let Some(extent) = &p.extent {
            self.0.leaf("lido:extentActor", extent);
        }
        self.close();
        self.close();
    }

    fn names(&mut self, set: &'static str, names: &[Text]) {
        if names.is_empty() {
            return;
        }
        self.open(set);
        for (i, name) in names.iter().enumerate() {
            let pref = if i == 0 { PREFERRED } else { ALTERNATIVE };
            self.open("lido:appellationValue")
                .attr("lido:pref", pref)
                .attr_opt("xml:lang", name.lang.as_deref())
                .text(&name.value);
            self.close();
        }
        self.close();
    }

    fn legal_body(&mut self, agent: &Agent) {
        self.uris("lido:legalBodyID", agent.known_as());
        self.names("lido:legalBodyName", &agent.names);
    }

    fn actor(&mut self, agent: &Agent) {
        let kind = match agent.kind {
            AgentKind::Person => Some(lido!("lido00163")),
            AgentKind::Group => Some(lido!("lido00413")),
            AgentKind::Unknown => None,
        };
        self.open("lido:actor").attr_opt("lido:type", kind);
        self.uris("lido:actorID", agent.known_as());
        if agent.names.is_empty() {
            self.open("lido:nameActorSet");
            self.0.leaf("lido:appellationValue", "");
            self.close();
        }
        self.names("lido:nameActorSet", &agent.names);
        for nation in &agent.nationalities {
            self.concept_in("lido:nationalityActor", nation);
        }
        if agent.birth.is_some() || agent.death.is_some() {
            self.open("lido:vitalDatesActor");
            for (name, kind, date) in [
                ("lido:earliestDate", lido!("lido00786"), &agent.birth),
                ("lido:latestDate", lido!("lido00787"), &agent.death),
            ] {
                let Some(date) = date else { continue };
                let year = date
                    .begin
                    .filter(|b| date.display.is_none() && date.end == Some(*b));
                let approximate = year.is_some() && date.approximate;
                self.open(name)
                    .attr("lido:type", kind)
                    .attr_opt("lido:label", approximate.then_some("approximate date"))
                    .text(&year.map_or_else(|| date.show(), iso));
                self.close();
            }
            self.close();
        }
        self.close();
    }

    fn date(&mut self, name: &'static str, date: &DateSpan) {
        self.open(name);
        if let Some(display) = &date.display {
            self.text("lido:displayDate", display);
        }
        if date.has_bounds() {
            let kind = date.approximate.then_some(lido!("lido00529"));
            let source = (date.certainty == Certainty::Derived).then_some(COMPUTED);
            self.open("lido:date");
            for (name, point) in [
                ("lido:earliestDate", date.begin),
                ("lido:latestDate", date.end),
            ] {
                if let Some(point) = point {
                    self.open(name)
                        .attr_opt("lido:type", kind)
                        .attr_opt("lido:source", source)
                        .text(&iso(point));
                    self.close();
                }
            }
            self.close();
        }
        self.close();
    }

    fn place(&mut self, name: &'static str, place: &Place) {
        self.open(name);
        if let Some(first) = place.names.first() {
            self.text("lido:displayPlace", first);
        }
        self.open("lido:place");
        self.uris("lido:placeID", place.known_as());
        if !place.names.is_empty() {
            self.open("lido:namePlaceSet");
            for name in &place.names {
                self.text("lido:appellationValue", name);
            }
            self.close();
        }
        if let Some((lat, lon)) = place.coordinates {
            self.open("lido:gml");
            self.open("gml:Point").attr("srsName", "EPSG:4326");
            self.0.leaf("gml:pos", &format!("{lat} {lon}"));
            self.close();
            self.close();
        }
        self.close();
        self.close();
    }

    fn relations(&mut self, r: &Record) {
        self.open("lido:objectRelationWrap");
        self.open("lido:subjectWrap");
        for subject in &r.subjects {
            self.open("lido:subjectSet");
            self.open("lido:subject")
                .attr_opt("lido:type", subject.depicted.then_some(lido!("lido00525")));
            match &subject.kind {
                SubjectKind::Concept { concept } => {
                    self.concept_in("lido:subjectConcept", concept);
                }
                SubjectKind::Agent { agent } => {
                    self.open("lido:subjectActor");
                    self.actor(agent);
                    self.close();
                }
                SubjectKind::Place { place } => self.place("lido:subjectPlace", place),
                SubjectKind::Period { date } => self.date("lido:subjectDate", date),
                SubjectKind::Work { link } => {
                    self.open("lido:subjectObject");
                    self.link(link);
                    self.close();
                }
            }
            self.close();
            self.close();
        }
        self.close();
        self.open("lido:relatedWorksWrap");
        let series = r.edition.iter().flat_map(|e| &e.series).map(|s| Link {
            label: Some(s.clone()),
            ..Link::default()
        });
        let above = r.archival.iter().flat_map(|a| a.ancestors.iter().cloned());
        let above: Vec<_> = series
            .chain(above)
            .map(|link| Relation::PartOf { link })
            .collect();
        for relation in r.relations.iter().chain(&above) {
            let (link, code) = match relation {
                Relation::PartOf { link } => (link, Some((lido!("lido00574"), "is part of"))),
                Relation::HasPart { link } => (link, Some((lido!("lido00573"), "has part"))),
                Relation::Reproduces { link } => {
                    (link, Some((lido!("lido00607"), "is reproduction of")))
                }
                Relation::ShownIn { link } | Relation::Shows { link } => (link, None),
                Relation::Related { link, .. } => (link, None),
            };
            self.open("lido:relatedWorkSet");
            self.open("lido:relatedWork");
            self.link(link);
            self.close();
            match (relation, code) {
                (_, Some((uri, word))) => self.code("lido:relatedWorkRelType", uri, word),
                (Relation::ShownIn { .. }, _) => self.rel_type(&Text::new("shown in")),
                (Relation::Shows { .. }, _) => self.rel_type(&Text::new("shows")),
                (Relation::Related { label: Some(l), .. }, _) => self.rel_type(l),
                _ => {}
            }
            self.close();
        }
        for note in r.notes.iter().filter(|n| n.kind == NoteKind::Bibliography) {
            self.open("lido:relatedWorkSet");
            self.open("lido:relatedWork");
            self.text("lido:displayObject", &note.text);
            self.close();
            self.code(
                "lido:relatedWorkRelType",
                lido!("lido00617"),
                "is documented in",
            );
            self.close();
        }
        self.close();
        self.close();
    }

    fn rel_type(&mut self, term: &Text) {
        self.open("lido:relatedWorkRelType");
        self.text("lido:term", term);
        self.close();
    }

    fn link(&mut self, link: &Link) {
        if let Some(label) = &link.label {
            self.text("lido:displayObject", label);
        }
        if link.uri.is_some() || link.record_id.is_some() {
            self.open("lido:object");
            if let Some(uri) = &link.uri {
                self.0.leaf("lido:objectWebResource", uri);
            }
            if let Some(id) = &link.record_id {
                self.typed("lido:objectID", LOCAL, id);
            }
            self.close();
        }
    }

    fn right(&mut self, name: &'static str, right: &Right) {
        self.open(name);
        if right.uri.is_some() || right.statement.is_some() {
            self.open("lido:rightsType");
            if let Some(uri) = &right.uri {
                self.typed("lido:conceptID", URI, uri);
            }
            if let Some(statement) = &right.statement {
                self.text("lido:term", statement);
            }
            self.close();
        }
        if let Some(expires) = right.expires {
            self.open("lido:rightsDate");
            self.0.leaf("lido:latestDate", &iso(expires));
            self.close();
        }
        if let Some(holder) = &right.holder {
            self.open("lido:rightsHolder");
            self.legal_body(holder);
            self.close();
        }
        if let Some(credit) = &right.credit {
            self.text("lido:creditLine", credit);
        }
        self.close();
    }

    fn administrative(&mut self, published: &Published, site: &Site) {
        let r: &Record = &published.record;
        let of = |scope| r.rights.iter().filter(move |x: &&Right| x.scope == scope);
        self.open("lido:rightsWorkWrap");
        for right in of(RightScope::Work) {
            self.right("lido:rightsWorkSet", right);
        }
        self.close();

        self.open("lido:recordWrap");
        self.typed("lido:recordID", LOCAL, &r.id);
        for id in &r.identifiers {
            if id.kind == IdentifierKind::Local {
                self.open("lido:recordID")
                    .attr("lido:type", LOCAL)
                    .attr_opt("lido:source", id.source.as_deref())
                    .text(&id.value);
                self.close();
            }
        }
        match r.kind {
            Kind::Set => self.code("lido:recordType", lido!("lido00180"), "Collection"),
            _ => self.code("lido:recordType", lido!("lido00141"), "Item-level record"),
        }
        self.open("lido:recordSource");
        self.open("lido:legalBodyName");
        self.0.leaf("lido:appellationValue", &site.name);
        self.close();
        self.0.leaf("lido:legalBodyWeblink", &site.base_url);
        self.close();
        for right in of(RightScope::Metadata) {
            self.right("lido:recordRights", right);
        }
        let pages: Vec<_> = r
            .media
            .iter()
            .filter(|m| m.kind == MediaKind::Page)
            .collect();
        if !pages.is_empty() || r.modified.is_some() {
            self.open("lido:recordInfoSet");
            for page in pages {
                self.0.leaf("lido:recordInfoLink", &page.url);
            }
            if let Some(modified) = &r.modified {
                self.typed("lido:recordMetadataDate", lido!("lido00473"), modified);
            }
            self.close();
        }
        self.close();

        self.open("lido:resourceWrap");
        let rights: Vec<_> = of(RightScope::Image).collect();
        let sets = resource_sets(&r.media);
        for set in &sets {
            self.resource(set, &rights);
        }
        if sets.is_empty() && !rights.is_empty() {
            self.resource(&[], &rights);
        }
        self.close();
    }

    fn resource(&mut self, set: &[&Media], rights: &[&Right]) {
        self.open("lido:resourceSet");
        for media in set {
            let code = match media.kind {
                MediaKind::Thumbnail => lido!("lido00451"),
                MediaKind::IiifImage => lido!("lido00912"),
                MediaKind::IiifManifest => lido!("lido00917"),
                MediaKind::Audio => lido!("lido00465"),
                MediaKind::Video => lido!("lido00466"),
                MediaKind::Document => lido!("lido00482"),
                _ => lido!("lido00464"),
            };
            self.open("lido:resourceRepresentation")
                .attr("lido:type", code);
            self.open("lido:linkResource")
                .attr_opt("lido:formatResource", media.mime.as_deref())
                .text(&media.url);
            self.close();
            for (side, value) in [("width", media.width), ("height", media.height)] {
                if let Some(value) = value {
                    self.open("lido:resourceMeasurementsSet");
                    self.0.leaf("lido:measurementType", side);
                    self.0.leaf("lido:measurementUnit", "pixel");
                    self.0.leaf("lido:measurementValue", &value.to_string());
                    self.close();
                }
            }
            self.close();
        }
        if let Some(label) = set.first().and_then(|m| m.label.as_ref()) {
            self.text("lido:resourceDescription", label);
        }
        for right in rights {
            self.right("lido:rightsResource", right);
        }
        self.close();
    }
}

/// Previews go with the image that follows them, as LIDO wants the forms of
/// one picture together.
fn resource_sets(media: &[Media]) -> Vec<Vec<&Media>> {
    let mut sets: Vec<Vec<&Media>> = Vec::new();
    for m in media {
        if matches!(m.kind, MediaKind::Page | MediaKind::LocalFile) {
            continue;
        }
        match sets.last_mut() {
            Some(set)
                if set
                    .iter()
                    .all(|held| held.kind == MediaKind::Thumbnail && held.label == m.label) =>
            {
                set.push(m);
            }
            _ => sets.push(vec![m]),
        }
    }
    sets
}

/// The identifiers under which the object itself is published.
fn published_id(id: &Identifier) -> bool {
    match id.kind {
        IdentifierKind::Ark | IdentifierKind::Doi => true,
        IdentifierKind::Other => id.source.as_deref().is_some_and(|s| s.contains("://")),
        _ => false,
    }
}

fn state_or_edition(note: &Note) -> Option<&str> {
    note.label
        .as_deref()
        .filter(|l| note.kind == NoteKind::Other && ["state", "edition"].contains(l))
}

/// "Gift" is how it was acquired, not the kind of event.
fn is_method(label: &Concept) -> bool {
    let values = label
        .ids
        .iter()
        .chain(label.labels.iter().map(|l| &l.value));
    values
        .into_iter()
        .any(|v| vocab::meaning("method", v).is_some())
}

/// LIDO has no year zero: 270 BC, our -269, is written -0270.
fn iso(point: Point) -> String {
    let year = if point.year <= 0 {
        point.year - 1
    } else {
        point.year
    };
    Point { year, ..point }.to_iso()
}

pub(crate) fn role_word(role: Role) -> &'static str {
    match role {
        Role::Creator => "creator",
        Role::Photographer => "photographer",
        Role::Contributor => "contributor",
        Role::Publisher => "publisher",
        Role::Printer => "printer",
        Role::Commissioner => "commissioner",
        Role::Curator => "curator",
        Role::PreviousOwner => "previous owner",
        Role::Acquirer => "acquirer",
        Role::Finder => "finder",
        Role::Restorer => "restorer",
        Role::Organizer => "organizer",
        Role::Other => "other",
    }
}

/// The words for an attribution whose source has none; the reader knows them.
pub(super) fn qualifier_word(
    attribution: Attribution,
    certainty: Certainty,
) -> Option<&'static str> {
    let doubt = certainty == Certainty::Uncertain;
    Some(match (attribution, doubt) {
        (Attribution::Direct, false) => return None,
        (Attribution::Direct, true) => "possibly by",
        (Attribution::AttributedTo, false) => "attributed to",
        (Attribution::AttributedTo, true) => "possibly attributed to",
        (Attribution::WorkshopOf, false) => "workshop of",
        (Attribution::WorkshopOf, true) => "possibly workshop of",
        (Attribution::CircleOf, false) => "circle of",
        (Attribution::CircleOf, true) => "possibly circle of",
        (Attribution::FollowerOf, false) => "follower of",
        (Attribution::FollowerOf, true) => "possibly follower of",
        (Attribution::MannerOf, false) => "manner of",
        (Attribution::MannerOf, true) => "possibly manner of",
        (Attribution::After, false) => "after",
        (Attribution::After, true) => "possibly after",
        (Attribution::FormerlyAttributedTo, _) => "formerly attributed to",
    })
}
