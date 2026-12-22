//! The CIDOC CRM 7.1.3 in RDF: Turtle to read, N-Triples in bulk.
//!
//! A qualified attribution is never "carried out by": an opinion is an
//! attribute assignment (E13) with its qualifier, and a follower's master is
//! an influence.

mod graph;
pub(crate) mod terms;

use crate::{
    Site,
    names::{self, EntityKind},
    vocab::{Facet, align, stated},
};
use graph::Graph;
use silene_model::*;
use silene_policy::Published;
use std::io;
use terms::*;

pub fn turtle(published: &Published, site: &Site) -> String {
    describe(published, site).turtle()
}

/// Lines that can follow those of any other record.
pub fn ntriples(published: &Published, site: &Site) -> String {
    describe(published, site).ntriples()
}

/// Any number of records, one in memory at a time.
pub fn write_ntriples(
    records: impl IntoIterator<Item = Published>,
    site: &Site,
    out: &mut impl io::Write,
) -> io::Result<()> {
    for record in records {
        out.write_all(ntriples(&record, site).as_bytes())?;
    }
    Ok(())
}

fn describe(published: &Published, site: &Site) -> Graph {
    let r: &Record = &published.record;
    let id = site.record_url(&published.id);
    let mut w = Writer {
        g: Graph::default(),
        site,
        source: &published.source,
        nature: nature(r),
        item: match is_conceptual(r) {
            true => format!("{id}#item"),
            false => id.clone(),
        },
        id,
    };
    w.record(published);
    w.g
}

/// The branch of the CRM the thing described belongs to: what may be said of
/// it follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Nature {
    /// Made by people: E24 and below.
    Made(&'static str),
    /// E19, no maker.
    Natural,
    /// E73 and below: a text, a digital image.
    Conceptual(&'static str),
    Activity,
}

fn nature(r: &Record) -> Nature {
    let made = r.events.iter().any(|e| {
        matches!(
            e.kind,
            EventKind::Production | EventKind::Conception | EventKind::Capture
        ) && !e.is_empty()
    });
    match r.kind {
        Kind::NaturalObject => Nature::Natural,
        // The source not saying more, an attested making does.
        Kind::Object if !made => Nature::Natural,
        Kind::Publication => Nature::Conceptual("E73_Information_Object"),
        Kind::Image if is_conceptual(r) => Nature::Conceptual("E36_Visual_Item"),
        Kind::Audiovisual if is_conceptual(r) => Nature::Conceptual("E73_Information_Object"),
        Kind::Exhibition => Nature::Activity,
        Kind::Set => Nature::Made("E78_Curated_Holding"),
        Kind::ArchivalUnit => match r.archival.as_ref().and_then(|a| a.level.as_deref()) {
            Some("item" | "piece" | "pièce") => Nature::Made("E22_Human-Made_Object"),
            Some(_) => Nature::Made("E78_Curated_Holding"),
            None => Nature::Made("E24_Physical_Human-Made_Thing"),
        },
        _ => Nature::Made("E22_Human-Made_Object"),
    }
}

struct Writer<'a> {
    g: Graph,
    site: &'a Site,
    source: &'a str,
    nature: Nature,
    /// The thing described.
    id: String,
    /// The physical thing: the same, or a copy that carries it.
    item: String,
}

fn class_of(facet: Facet) -> &'static str {
    match facet {
        Facet::Material => "E57_Material",
        Facet::Unit => "E58_Measurement_Unit",
        Facet::Language => "E56_Language",
        _ => "E55_Type",
    }
}

impl Writer<'_> {
    fn part(&self, name: &str) -> String {
        format!("{}#{name}", self.id)
    }

    fn kind(&mut self, node: &str, term: Term) {
        let iri = aat(term);
        self.g.is_a(&iri, "E55_Type");
        self.g
            .say(&iri, "rdfs:label", &Text::with_lang(term.1, Some("en")));
        self.g.link(node, "crm:P2_has_type", &iri);
    }

    /// The node of a concept: the AAT's own when it has it, else ours.
    fn concept(&mut self, facet: Facet, concept: &Concept) -> Option<String> {
        let aligned = match facet {
            Facet::Type | Facet::Material | Facet::Technique => stated(concept),
            _ => align(facet, concept),
        };
        let aligned = aligned.and_then(|a| address(&a.iri));
        let own = || Some(self.site.entity_url(&names::concept_id(concept)?));
        let node = aligned.or_else(own)?;
        self.g.is_a(&node, class_of(facet));
        for label in &concept.labels {
            self.g.say(&node, "rdfs:label", label);
        }
        for same in concept.known_as().filter_map(address) {
            if same != node {
                self.g.link(&node, "skos:exactMatch", &same);
            }
        }
        Some(node)
    }

    fn concept_of(&mut self, node: &str, predicate: &'static str, facet: Facet, c: &Concept) {
        if let Some(concept) = self.concept(facet, c) {
            self.g.link(node, predicate, &concept);
        }
        for part in c.parts() {
            let Some(iri) = address(&part.iri) else {
                continue;
            };
            self.g.is_a(&iri, class_of(facet));
            if let Some(label) = &part.label {
                let label = Text::with_lang(label.as_str(), Some("en"));
                self.g.say(&iri, "rdfs:label", &label);
            }
            self.g.link(node, predicate, &iri);
        }
    }

    fn agent(&mut self, agent: &Agent, local: &str) -> Option<String> {
        if agent.names.is_empty() && agent.ids.is_empty() {
            return None;
        }
        let node = match names::agent_id(agent) {
            Some(id) => self.site.entity_url(&id),
            None => self.part(local),
        };
        let class = match agent.kind {
            AgentKind::Person => "E21_Person",
            AgentKind::Group => "E74_Group",
            AgentKind::Unknown => "E39_Actor",
        };
        self.g.is_a(&node, class);
        for name in &agent.names {
            self.g.say(&node, "rdfs:label", name);
        }
        for same in agent.known_as().filter_map(address) {
            self.g.link(&node, "owl:sameAs", &same);
        }
        for nation in &agent.nationalities {
            self.concept_of(&node, "crm:P2_has_type", Facet::Type, nation);
        }
        let person = agent.kind == AgentKind::Person;
        let (birth, death) = match person {
            true => (
                ("crm:P98i_was_born", "E67_Birth"),
                ("crm:P100i_died_in", "E69_Death"),
            ),
            false => (
                (
                    "crm:P92i_was_brought_into_existence_by",
                    "E63_Beginning_of_Existence",
                ),
                (
                    "crm:P93i_was_taken_out_of_existence_by",
                    "E64_End_of_Existence",
                ),
            ),
        };
        // Dates two records give of one person stay apart, each with its own.
        let local = node.rsplit(['/', '#']).next().unwrap_or("agent").to_owned();
        for ((predicate, class), name, date) in
            [(birth, "begin", &agent.birth), (death, "end", &agent.death)]
        {
            if let Some(date) = date {
                let event = self.part(&format!("{local}-{name}"));
                self.g.is_a(&event, class);
                self.g.link(&node, predicate, &event);
                self.date(&event, date);
            }
        }
        Some(node)
    }

    fn place(&mut self, place: &Place, local: &str) -> Option<String> {
        if place.names.is_empty() && place.ids.is_empty() && place.coordinates.is_none() {
            return None;
        }
        let node = match names::place_id(place) {
            Some(id) => self.site.entity_url(&id),
            None => self.part(local),
        };
        self.g.is_a(&node, "E53_Place");
        for name in &place.names {
            self.g.say(&node, "rdfs:label", name);
        }
        for same in place.known_as().filter_map(address) {
            self.g.link(&node, "owl:sameAs", &same);
        }
        if let Some((lat, lon)) = place.coordinates {
            self.g.value(
                &node,
                "crm:P168_place_is_defined_by",
                "geo:wktLiteral",
                format!("POINT({lon} {lat})"),
            );
        }
        Some(node)
    }

    fn date(&mut self, event: &str, date: &DateSpan) {
        // An exhibition is the record itself: only "#" keeps the address one
        // that opens.
        let mark = if event.contains('#') { '-' } else { '#' };
        let span = format!("{event}{mark}time");
        self.g.is_a(&span, "E52_Time-Span");
        self.g.link(event, "crm:P4_has_time-span", &span);
        if let Some(display) = &date.display {
            self.g.say(&span, "rdfs:label", display);
        }
        let bounds = [
            (
                date.begin,
                false,
                "crm:P82a_begin_of_the_begin",
                "crm:P79_beginning_is_qualified_by",
            ),
            (
                date.end,
                true,
                "crm:P82b_end_of_the_end",
                "crm:P80_end_is_qualified_by",
            ),
        ];
        for (point, last, bound, qualified) in bounds {
            if let Some(point) = point {
                self.g
                    .value(&span, bound, "xsd:dateTime", instant(point, last));
                if let Some(reserve) = reserve(date) {
                    let reserve = Text::with_lang(reserve, Some("en"));
                    self.g.say(&span, qualified, &reserve);
                }
            }
        }
    }

    /// A text about `node`, as a thing of its own.
    fn text(&mut self, about: &str, name: &str, term: Term, text: &Text) -> String {
        let node = self.part(name);
        self.g.is_a(&node, "E33_Linguistic_Object");
        self.kind(&node, term);
        self.g.say(&node, "crm:P190_has_symbolic_content", text);
        self.g.link(about, "crm:P67i_is_referred_to_by", &node);
        node
    }

    fn record(&mut self, published: &Published) {
        let r: &Record = &published.record;
        let id = self.id.clone();
        let item = self.item.clone();
        let class = match self.nature {
            Nature::Made(class) | Nature::Conceptual(class) => class,
            Nature::Natural => "E19_Physical_Object",
            Nature::Activity => "E7_Activity",
        };
        self.g.is_a(&id, class);
        let label = r.title().cloned();
        let label = label.unwrap_or_else(|| Text::new(r.id.as_str()));
        self.g.say(&id, "rdfs:label", &label);
        if self.nature == Nature::Activity {
            self.kind(&id, EXHIBITION);
        }
        if item != id && has_item(r) {
            self.g.is_a(&item, "E22_Human-Made_Object");
            self.g.link(&item, "crm:P128_carries", &id);
        }
        for c in &r.types {
            self.concept_of(&id, "crm:P2_has_type", Facet::Type, c);
        }
        let titled = match self.nature {
            Nature::Made(_) | Nature::Conceptual(_) => "crm:P102_has_title",
            _ => "crm:P1_is_identified_by",
        };
        for (i, title) in r.titles.iter().enumerate() {
            let node = self.part(&format!("title-{}", i + 1));
            self.g.is_a(&node, "E35_Title");
            self.kind(&node, title_term(title.kind));
            self.g
                .say(&node, "crm:P190_has_symbolic_content", &title.text);
            self.g.link(&id, titled, &node);
        }
        for (i, identifier) in r.identifiers.iter().enumerate() {
            let node = self.part(&format!("identifier-{}", i + 1));
            self.g.is_a(&node, "E42_Identifier");
            self.kind(&node, identifier_term(identifier.kind));
            let text = Text::new(identifier.value.as_str());
            self.g.say(&node, "crm:P190_has_symbolic_content", &text);
            if let Some(source) = &identifier.source {
                self.note(&node, &Text::new(source.as_str()));
            }
            let own = matches!(
                identifier.kind,
                IdentifierKind::Inventory | IdentifierKind::CallNumber
            );
            let of = if own && has_item(r) { &item } else { &id };
            self.g.link(of, "crm:P1_is_identified_by", &node);
        }
        self.texts(r);
        for (i, event) in r.events.iter().enumerate() {
            self.event(event, &format!("event-{}", i + 1));
        }
        if self.nature != Nature::Activity {
            self.matter(r, &item);
        }
        self.subjects(r);
        self.relations(r);
        self.media(r);
        self.rights(r);
        self.about_record(published);
    }

    fn note(&mut self, node: &str, text: &Text) {
        self.g.say(node, "crm:P3_has_note", text);
    }

    fn texts(&mut self, r: &Record) {
        let id = self.id.clone();
        for (i, note) in r.notes.iter().enumerate() {
            let name = format!("note-{}", i + 1);
            let node = self.text(&id, &name, note_term(note.kind), &note.text);
            if let Some(label) = &note.label {
                self.note(&node, &Text::new(label.as_str()));
            }
        }
        if let Some(edition) = r.edition.as_ref().and_then(|e| e.statement.as_ref()) {
            self.text(&id, "edition", EDITION, edition);
        }
        for (i, series) in r.edition.iter().flat_map(|e| &e.series).enumerate() {
            let node = self.part(&format!("series-{}", i + 1));
            self.g.is_a(&node, "E73_Information_Object");
            self.g.say(&node, "rdfs:label", series);
            if matches!(self.nature, Nature::Conceptual(_)) {
                self.g.link(&id, "crm:P106i_forms_part_of", &node);
            }
        }
        if let Some(a) = &r.archival {
            if let Some(level) = &a.level {
                self.concept_of(
                    &id,
                    "crm:P2_has_type",
                    Facet::Type,
                    &Concept::label(level.as_str()),
                );
            }
            for text in &a.history {
                self.note(&id, text);
            }
            for (name, term, texts) in [
                ("arrangement", ARRANGEMENT, &a.arrangement),
                ("access", ACCESS, &a.access),
            ] {
                for (i, text) in texts.iter().enumerate() {
                    self.text(&id, &format!("{name}-{}", i + 1), term, text);
                }
            }
        }
        for (name, texts) in &r.extra {
            for text in texts {
                let value = format!("{name}: {}", text.value);
                self.note(&id, &Text::with_lang(value, text.lang.as_deref()));
            }
        }
        if !r.languages.is_empty() && self.nature != Nature::Activity {
            // What has a language is a text: the thing itself, or one on it.
            let text = match self.nature {
                Nature::Conceptual(_) => id.clone(),
                _ => {
                    let text = self.part("text");
                    self.g.link(&id, "crm:P128_carries", &text);
                    text
                }
            };
            self.g.is_a(&text, "E33_Linguistic_Object");
            for language in &r.languages {
                let language = Concept::label(language.as_str());
                self.concept_of(&text, "crm:P72_has_language", Facet::Language, &language);
            }
        }
    }

    fn matter(&mut self, r: &Record, item: &str) {
        for material in &r.materials {
            self.concept_of(item, "crm:P45_consists_of", Facet::Material, material);
        }
        // A technique belongs to the making.
        if !r.techniques.is_empty() {
            let making = r
                .events
                .iter()
                .position(|e| e.kind == EventKind::Production)
                .filter(|_| matches!(self.nature, Nature::Made(_)));
            let making = match making {
                Some(i) => self.part(&format!("event-{}", i + 1)),
                None => {
                    let node = self.part("making");
                    if self.nature == Nature::Natural {
                        self.g.is_a(&node, "E7_Activity");
                        self.g.link(item, "crm:P12i_was_present_at", &node);
                    } else {
                        self.g.is_a(&node, "E12_Production");
                        self.g.link(item, "crm:P108i_was_produced_by", &node);
                    }
                    node
                }
            };
            for technique in &r.techniques {
                self.concept_of(
                    &making,
                    "crm:P32_used_general_technique",
                    Facet::Technique,
                    technique,
                );
            }
        }
        for (i, dimension) in r.dimensions.iter().enumerate() {
            let node = self.part(&format!("dimension-{}", i + 1));
            self.g.is_a(&node, "E54_Dimension");
            self.g.link(item, "crm:P43_has_dimension", &node);
            if !dimension.kind.is_empty() {
                self.concept_of(&node, "crm:P2_has_type", Facet::Dimension, &dimension.kind);
            }
            if let Some(value) = dimension.value {
                self.g
                    .value(&node, "crm:P90_has_value", "xsd:decimal", decimal(value));
            }
            if let Some(unit) = &dimension.unit {
                let unit = Concept::label(unit.as_str());
                self.concept_of(&node, "crm:P91_has_unit", Facet::Unit, &unit);
            }
            if let Some(part) = &dimension.part {
                self.note(&node, &Text::new(part.as_str()));
            }
            if let Some(display) = &dimension.display {
                self.g.say(&node, "rdfs:label", display);
            }
        }
        if let Some(holder) = r.holder.as_ref().and_then(|h| self.agent(h, "holder")) {
            self.g.link(item, "crm:P50_has_current_keeper", &holder);
        }
        if let Some(room) = &r.on_display {
            let whole = matches!(
                self.nature,
                Nature::Made("E78_Curated_Holding" | "E24_Physical_Human-Made_Thing")
            );
            if whole {
                self.text(item, "location", LOCATION, room);
            } else {
                let node = self.part("location");
                self.g.is_a(&node, "E53_Place");
                self.g.say(&node, "rdfs:label", room);
                self.g.link(item, "crm:P55_has_current_location", &node);
            }
        }
        for collection in &r.collections {
            let label = collection.first_label();
            if let Some(id) = names::entity_id(EntityKind::Set, &collection.ids, label) {
                let node = self.site.entity_url(&id);
                self.g.is_a(&node, "E78_Curated_Holding");
                for label in &collection.labels {
                    self.g.say(&node, "rdfs:label", label);
                }
                for same in collection.ids.iter().filter_map(|i| address(i)) {
                    self.g.link(&node, "owl:sameAs", &same);
                }
                self.g.link(item, "crm:P46i_forms_part_of", &node);
            }
        }
    }

    fn event(&mut self, e: &Event, name: &str) {
        let id = self.id.clone();
        let mut node = self.part(name);
        let physical = matches!(self.nature, Nature::Made(_) | Nature::Natural);
        let (predicate, class) = match (e.kind, self.nature) {
            (EventKind::Exhibition, Nature::Activity) => {
                // What a record of an exhibition says of it, it says of itself.
                node = id.clone();
                ("", "E7_Activity")
            }
            (_, Nature::Activity) => ("crm:P9_consists_of", "E7_Activity"),
            (EventKind::Production, Nature::Made(_)) => {
                ("crm:P108i_was_produced_by", "E12_Production")
            }
            (
                EventKind::Production | EventKind::Conception | EventKind::Capture,
                Nature::Conceptual(_),
            ) => ("crm:P94i_was_created_by", "E65_Creation"),
            (EventKind::Conception | EventKind::Capture, Nature::Made(_)) => {
                ("crm:P94i_was_created_by", "E65_Creation")
            }
            (EventKind::Acquisition, _) if physical => {
                ("crm:P24i_changed_ownership_through", "E8_Acquisition")
            }
            (EventKind::Modification, _) if physical => {
                ("crm:P31i_was_modified_by", "E11_Modification")
            }
            (EventKind::Destruction, _) if physical => {
                ("crm:P13i_was_destroyed_by", "E6_Destruction")
            }
            (EventKind::Move, Nature::Natural | Nature::Made("E22_Human-Made_Object")) => {
                ("crm:P25i_moved_by", "E9_Move")
            }
            (EventKind::Exhibition | EventKind::Use | EventKind::Publication, _) => {
                ("crm:P16i_was_used_for", "E7_Activity")
            }
            (EventKind::Destruction | EventKind::Other, _) => {
                ("crm:P12i_was_present_at", "E5_Event")
            }
            _ => ("crm:P12i_was_present_at", "E7_Activity"),
        };
        let exhibition = exhibition_name(e).filter(|_| node != id);
        if let Some(named) = exhibition
            && let Some(entity) =
                names::entity_id(EntityKind::Event, &named.ids, named.first_label())
        {
            node = self.site.entity_url(&entity);
        }
        self.g.is_a(&node, class);
        if class == "E65_Creation" && matches!(self.nature, Nature::Made(_)) {
            // The image was conceived, or shot; the object came after.
            let image = self.image();
            self.g.link(&image, predicate, &node);
        } else if !predicate.is_empty() {
            self.g.link(&id, predicate, &node);
        }
        if let Some(term) = event_term(e.kind) {
            self.kind(&node, term);
        }
        match (&e.label, exhibition) {
            (Some(label), None) if node != id => {
                self.concept_of(&node, "crm:P2_has_type", Facet::Type, label);
            }
            (Some(label), _) => {
                for name in &label.labels {
                    self.g.say(&node, "rdfs:label", name);
                }
                for same in label.ids.iter().filter_map(|i| address(i)) {
                    self.g.link(&node, "owl:sameAs", &same);
                }
            }
            (None, _) => {}
        }
        if let Some(date) = &e.date {
            self.date(&node, date);
        }
        for (i, place) in e.places.iter().enumerate() {
            if let Some(place) = self.place(place, &format!("{name}-place-{}", i + 1)) {
                self.g.link(&node, "crm:P7_took_place_at", &place);
            }
        }
        for (i, culture) in e.cultures.iter().enumerate() {
            let period = self.part(&format!("{name}-culture-{}", i + 1));
            self.g.is_a(&period, "E4_Period");
            self.concept_of(&period, "crm:P2_has_type", Facet::Type, culture);
            self.g.link(&node, "crm:P10_falls_within", &period);
        }
        for text in &e.descriptions {
            self.note(&node, text);
        }
        let acts = !matches!(class, "E5_Event" | "E6_Destruction");
        for technique in &e.techniques {
            if acts {
                let predicate = "crm:P32_used_general_technique";
                self.concept_of(&node, predicate, Facet::Technique, technique);
            } else {
                self.named(&node, technique);
            }
        }
        for material in &e.materials {
            if matches!(class, "E11_Modification" | "E12_Production") {
                self.concept_of(&node, "crm:P126_employed", Facet::Material, material);
            } else {
                self.named(&node, material);
            }
        }
        for (i, p) in e.participations.iter().enumerate() {
            let name = format!("{name}-part-{}", i + 1);
            self.participation(p, &node, class, &name);
        }
    }

    fn named(&mut self, node: &str, concept: &Concept) {
        for label in &concept.labels {
            self.note(node, label);
        }
    }

    fn participation(&mut self, p: &Participation, event: &str, class: &str, name: &str) {
        let Some(agent) = self.agent(&p.agent, &format!("{name}-agent")) else {
            return;
        };
        let part = self.part(name);
        let acts = !matches!(class, "E5_Event" | "E6_Destruction");
        if stance(p) == Stance::Did {
            let direct = match (class, p.role) {
                ("E8_Acquisition", Role::PreviousOwner) => "crm:P23_transferred_title_from",
                ("E8_Acquisition", Role::Acquirer) => "crm:P22_transferred_title_to",
                (_, Role::PreviousOwner) => "crm:P11_had_participant",
                _ if !acts => "crm:P11_had_participant",
                // Who made only the frame did not make the whole.
                (_, Role::Creator | Role::Photographer) if p.extent.is_none() => {
                    "crm:P14_carried_out_by"
                }
                _ => "",
            };
            if !direct.is_empty() {
                self.g.link(event, direct, &agent);
            }
            if direct.is_empty() || p.role_label.is_some() {
                self.g.is_a(&part, "E7_Activity");
                self.g.link(event, "crm:P9_consists_of", &part);
                self.g.link(&part, "crm:P14_carried_out_by", &agent);
                self.role(&part, p);
            }
        } else if stance(p) == Stance::Influenced && !doubted(p) {
            self.g.is_a(&part, "E7_Activity");
            self.g.link(event, "crm:P9_consists_of", &part);
            self.g.link(&part, "crm:P15_was_influenced_by", &agent);
            self.kind(&part, qualifier(p));
            self.role(&part, p);
        } else {
            let property = match stance(p) {
                Stance::Influenced => "P15_was_influenced_by",
                _ => "P14_carried_out_by",
            };
            self.g.is_a(&part, "E13_Attribute_Assignment");
            self.g.link(&part, "crm:P140_assigned_attribute_to", event);
            self.g.link(&part, "crm:P141_assigned", &agent);
            let property = format!("http://www.cidoc-crm.org/cidoc-crm/{property}");
            self.g.is_a(&property, "E55_Type");
            self.g
                .link(&part, "crm:P177_assigned_property_of_type", &property);
            self.kind(&part, qualifier(p));
            if p.certainty == Certainty::Uncertain {
                self.note(&part, &Text::with_lang("uncertain", Some("en")));
            }
            self.role(&part, p);
        }
    }

    /// The words of the source for a part someone had.
    fn role(&mut self, part: &str, p: &Participation) {
        match &p.role_label {
            Some(label) => self.concept_of(part, "crm:P2_has_type", Facet::Type, label),
            None => {
                let word = crate::lido::role_word(p.role);
                self.note(part, &Text::with_lang(word, Some("en")));
            }
        }
        if let Some(label) = &p.attribution_label {
            self.note(part, label);
        }
        if let Some(extent) = &p.extent {
            self.note(part, &Text::new(extent.as_str()));
        }
    }

    /// The image the thing shows, or is.
    fn image(&mut self) -> String {
        let id = self.id.clone();
        match self.nature {
            Nature::Made(_) => {
                let image = self.part("image");
                self.g.is_a(&image, "E36_Visual_Item");
                self.g.link(&id, "crm:P65_shows_visual_item", &image);
                image
            }
            _ => id,
        }
    }

    fn subjects(&mut self, r: &Record) {
        for (i, subject) in r.subjects.iter().enumerate() {
            let name = format!("subject-{}", i + 1);
            let shown = subject.depicted
                && matches!(
                    self.nature,
                    Nature::Made(_) | Nature::Conceptual("E36_Visual_Item")
                );
            let node = match &subject.kind {
                SubjectKind::Concept { concept } => {
                    let Some(kind) = self.concept(Facet::Type, concept) else {
                        continue;
                    };
                    // A picture of a boat shows some boat, not the idea of one.
                    if shown {
                        let node = self.part(&name);
                        self.g.is_a(&node, "E1_CRM_Entity");
                        self.g.link(&node, "crm:P2_has_type", &kind);
                        Some(node)
                    } else {
                        Some(kind)
                    }
                }
                SubjectKind::Agent { agent } => self.agent(agent, &name),
                SubjectKind::Place { place } => self.place(place, &name),
                SubjectKind::Period { date } => {
                    let node = self.part(&name);
                    self.g.is_a(&node, "E4_Period");
                    self.date(&node, date);
                    Some(node)
                }
                SubjectKind::Work { link } => self.target(link, &name, "E70_Thing"),
            };
            let Some(node) = node else { continue };
            if matches!(self.nature, Nature::Activity | Nature::Natural) {
                // No image, no text: a record of them is about it all the same.
                let record = self.part("record");
                self.g.link(&record, "crm:P129_is_about", &node);
                continue;
            }
            let predicate = match shown {
                true => "crm:P138_represents",
                false => "crm:P129_is_about",
            };
            let image = self.image();
            self.g.link(&image, predicate, &node);
        }
    }

    /// The thing a link leads to, known here by its class only.
    fn target(&mut self, link: &Link, local: &str, class: &str) -> Option<String> {
        let node = match (&link.record_id, link.uri.as_deref().and_then(address)) {
            (Some(id), _) => self.site.record_url(&names::public_id(self.source, id)),
            (None, Some(uri)) => uri,
            (None, None) => {
                link.label.as_ref()?;
                self.part(local)
            }
        };
        self.g.is_a(&node, class);
        if let Some(label) = &link.label {
            self.g.say(&node, "rdfs:label", label);
        }
        if let Some(uri) = link.uri.as_deref().and_then(address)
            && uri != node
        {
            self.g.link(&node, "rdfs:seeAlso", &uri);
        }
        Some(node)
    }

    fn relations(&mut self, r: &Record) {
        let id = self.id.clone();
        let (part_of, has_part, class) = match self.nature {
            Nature::Made(_) | Nature::Natural => (
                "crm:P46i_forms_part_of",
                "crm:P46_is_composed_of",
                "E18_Physical_Thing",
            ),
            Nature::Conceptual(_) => (
                "crm:P106i_forms_part_of",
                "crm:P106_is_composed_of",
                "E90_Symbolic_Object",
            ),
            Nature::Activity => ("crm:P9i_forms_part_of", "crm:P9_consists_of", "E7_Activity"),
        };
        let thing = self.nature != Nature::Activity;
        for (i, relation) in r.relations.iter().enumerate() {
            let (link, class, predicate) = match relation {
                Relation::PartOf { link } => (link, class, part_of),
                Relation::HasPart { link } => (link, class, has_part),
                Relation::Reproduces { link } if thing => {
                    (link, "E70_Thing", "crm:P130_shows_features_of")
                }
                Relation::ShownIn { link } if thing => {
                    (link, "E7_Activity", "crm:P16i_was_used_for")
                }
                Relation::Shows { link } if !thing => {
                    (link, "E70_Thing", "crm:P16_used_specific_object")
                }
                Relation::Reproduces { link }
                | Relation::ShownIn { link }
                | Relation::Shows { link }
                | Relation::Related { link, .. } => (link, "E1_CRM_Entity", "dcterms:relation"),
            };
            let Some(node) = self.target(link, &format!("related-{}", i + 1), class) else {
                continue;
            };
            self.g.link(&id, predicate, &node);
            if let Relation::Related { label: Some(l), .. } = relation {
                let what = link.label.as_ref().map_or(node.as_str(), |l| &l.value);
                let note = format!("{}: {what}", l.value);
                self.note(&id, &Text::with_lang(note, l.lang.as_deref()));
            }
        }
        // From the top: each level is part of the one before.
        let mut child = id;
        let above = r.archival.iter().flat_map(|a| &a.ancestors).enumerate();
        for (i, level) in above.collect::<Vec<_>>().into_iter().rev() {
            if let Some(node) = self.target(level, &format!("above-{}", i + 1), class) {
                self.g.link(&child, part_of, &node);
                child = node;
            }
        }
    }

    fn media(&mut self, r: &Record) {
        let id = self.id.clone();
        for (i, media) in r.media.iter().enumerate() {
            let Some(url) = address(&media.url) else {
                continue;
            };
            let image = matches!(
                media.kind,
                MediaKind::Image | MediaKind::Thumbnail | MediaKind::IiifImage
            );
            if image {
                self.g.is_a(&url, "E36_Visual_Item");
                self.kind(&url, DIGITAL_IMAGE);
                self.g.link(&id, "crm:P138i_has_representation", &url);
            } else {
                self.g.is_a(&url, "E73_Information_Object");
                self.g.link(&id, "crm:P129i_is_subject_of", &url);
            }
            if let Some(mime) = &media.mime {
                self.g
                    .say(&url, "dcterms:format", &Text::new(mime.as_str()));
            }
            if let Some(label) = &media.label {
                self.g.say(&url, "rdfs:label", label);
            }
            for (side, value) in [("width", media.width), ("height", media.height)] {
                if let Some(value) = value {
                    let node = self.part(&format!("media-{}-{side}", i + 1));
                    self.g.is_a(&node, "E54_Dimension");
                    let kind = Concept::label(side);
                    self.concept_of(&node, "crm:P2_has_type", Facet::Dimension, &kind);
                    self.g
                        .value(&node, "crm:P90_has_value", "xsd:decimal", value.to_string());
                    let pixel = Concept::label("px");
                    self.concept_of(&node, "crm:P91_has_unit", Facet::Unit, &pixel);
                    self.g.link(&url, "crm:P43_has_dimension", &node);
                }
            }
        }
    }

    fn rights(&mut self, r: &Record) {
        let images: Vec<_> = r
            .media
            .iter()
            .filter(|m| m.kind != MediaKind::Page)
            .filter_map(|m| address(&m.url))
            .collect();
        for (i, right) in r.rights.iter().enumerate() {
            let on = match right.scope {
                RightScope::Work => vec![self.id.clone()],
                RightScope::Metadata => vec![self.part("record")],
                RightScope::Image => images.clone(),
            };
            let name = format!("right-{}", i + 1);
            if let Some(credit) = &right.credit {
                let on = on.first().cloned().unwrap_or_else(|| self.id.clone());
                self.text(&on, &format!("{name}-credit"), CREDIT, credit);
            }
            let bare = Right {
                scope: right.scope,
                credit: right.credit.clone(),
                ..Right::default()
            };
            if *right == bare {
                continue;
            }
            let node = self.part(&name);
            self.g.is_a(&node, "E30_Right");
            for thing in on {
                // An activity has no owner of rights.
                if thing != self.id || self.nature != Nature::Activity {
                    self.g.link(&thing, "crm:P104_is_subject_to", &node);
                }
            }
            if let Some(statement) = &right.statement {
                self.g.say(&node, "rdfs:label", statement);
            }
            if let Some(uri) = right.uri.as_deref().and_then(address) {
                self.g.is_a(&uri, "E55_Type");
                self.g.link(&node, "crm:P2_has_type", &uri);
            }
            if let Some(expires) = right.expires {
                self.g.value(
                    &node,
                    "dcterms:valid",
                    "xsd:date",
                    expires.last_day().to_iso(),
                );
            }
            if let Some(holder) = &right.holder
                && let Some(holder) = self.agent(holder, &format!("{name}-holder"))
            {
                self.g.link(&node, "crm:P75i_is_possessed_by", &holder);
            }
        }
    }

    fn about_record(&mut self, published: &Published) {
        let record = self.part("record");
        let id = self.id.clone();
        self.g.is_a(&record, "E31_Document");
        self.g.link(&record, "crm:P70_documents", &id);
        let key = Text::new(published.record.id.as_str());
        self.g.say(&record, "dcterms:identifier", &key);
        self.g.value(
            &record,
            "dcterms:issued",
            "xsd:dateTime",
            published.updated.clone(),
        );
        if let Some(modified) = &published.record.modified {
            let modified = Text::new(modified.as_str());
            self.g.say(&record, "dcterms:modified", &modified);
        }
    }
}

/// Whether the record speaks of a copy, and not only of what it carries.
fn has_item(r: &Record) -> bool {
    r.holder.is_some()
        || r.on_display.is_some()
        || !r.collections.is_empty()
        || !r.dimensions.is_empty()
        || !r.materials.is_empty()
        || !r.techniques.is_empty()
        || r.identifiers.iter().any(|i| {
            matches!(
                i.kind,
                IdentifierKind::Inventory | IdentifierKind::CallNumber
            )
        })
}

/// `xsd:decimal` knows no exponent.
fn decimal(value: f64) -> String {
    if value.is_finite() {
        format!("{value}")
    } else {
        "0".to_owned()
    }
}
