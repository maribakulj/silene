//! `eventSet`: what happened to the object, and what it was made of.

use super::{
    read::Reader,
    values::{push_new, repeats},
};
use crate::{
    vocab::{self, Facet, fold},
    xml::Element,
};
use silene_model::*;

const CITED_ROLE: &str = "the part someone had in a text about the object";
const AUTOMATIC_NAME: &str = "a name the exporter made up from the event's type";

/// The materials and techniques an element states.
#[derive(Default)]
pub(super) struct Matter {
    materials: Vec<Concept>,
    techniques: Vec<Concept>,
    sentences: Vec<Text>,
}

impl Matter {
    pub fn into_record(self, record: &mut Record) {
        for m in self.materials {
            push_new(&mut record.materials, m);
        }
        for t in self.techniques {
            push_new(&mut record.techniques, t);
        }
        for text in self.sentences {
            push_new(
                &mut record.notes,
                Note {
                    kind: NoteKind::Materials,
                    text,
                    label: None,
                },
            );
        }
    }
}

/// What a table says of an event's type, by its codes then its words.
fn event_word(kind: &Concept) -> Option<&'static str> {
    let labels = kind.labels.iter().map(|l| l.value.as_str());
    kind.ids
        .iter()
        .map(String::as_str)
        .chain(labels)
        .find_map(|v| vocab::meaning("event", v))
}

/// Whether a label alone is enough to know the kind.
pub(super) fn says_kind(label: &Concept, kind: EventKind) -> bool {
    event_word(label).map_or(EventKind::Other, kind_of_word) == kind
}

fn kind_of_word(word: &str) -> EventKind {
    match word {
        "production" => EventKind::Production,
        "conception" | "model" => EventKind::Conception,
        "publication" => EventKind::Publication,
        "acquisition" => EventKind::Acquisition,
        "provenance" => EventKind::Provenance,
        "find" => EventKind::Find,
        "modification" => EventKind::Modification,
        "exhibition" => EventKind::Exhibition,
        "capture" => EventKind::Capture,
        "use" => EventKind::Use,
        "move" => EventKind::Move,
        "destruction" => EventKind::Destruction,
        _ => EventKind::Other,
    }
}

/// The LIDO Terminology's own concept for each kind: address and English term.
pub(super) fn canonical_event(kind: EventKind) -> (&'static str, &'static str) {
    match kind {
        EventKind::Production => (lido!("lido00007"), "Production"),
        EventKind::Conception => (lido!("lido00224"), "Designing"),
        EventKind::Publication => (lido!("lido00228"), "Publishing"),
        EventKind::Acquisition => (lido!("lido00001"), "Change of legal title"),
        EventKind::Provenance => (lido!("lido01130"), "Unknown provenance event"),
        EventKind::Find => (lido!("lido00002"), "Finding (Activity)"),
        EventKind::Modification => (lido!("lido00006"), "Modification (Activity)"),
        EventKind::Exhibition => (lido!("lido00225"), "Exhibition (Activity)"),
        EventKind::Capture => (lido!("lido01127"), "Photography (activity)"),
        EventKind::Use => (lido!("lido00011"), "Use"),
        EventKind::Move => (lido!("lido00223"), "Move of object (Activity)"),
        EventKind::Destruction => (lido!("lido00026"), "Destruction (Activity or process)"),
        EventKind::Other => (lido!("lido00003"), "Unknown event"),
    }
}

impl Reader<'_> {
    /// `eventMaterialsTech` elements, or those of `objectMaterialsTechSet`.
    pub fn matter<'e>(&mut self, sets: impl IntoIterator<Item = &'e Element>) -> Matter {
        let lang = self.lang.clone();
        let lang = lang.as_deref();
        let mut out = Matter::default();
        for set in sets {
            let mut held = Vec::new();
            let mut marks = false;
            for tech in set.all("materialsTech") {
                for term in tech.all("termMaterialsTech") {
                    let types = std::iter::once(term)
                        .chain(term.all("conceptID"))
                        .filter_map(|e| Some((e, e.attr("type")?)));
                    let said = types
                        .filter_map(|(e, t)| Some((e, vocab::meaning("material", t)?)))
                        .next();
                    if let Some((e, _)) = said {
                        self.walk.attr(e, "type");
                    }
                    let Some(concept) = self.walk.concept(term, lang) else {
                        continue;
                    };
                    held.push(concept.clone());
                    match said.map(|(_, meaning)| meaning) {
                        Some("watermark") => {
                            marks = true;
                            for text in concept.labels {
                                push_new(
                                    &mut self.record.notes,
                                    Note {
                                        kind: NoteKind::Other,
                                        text,
                                        label: Some("watermark".into()),
                                    },
                                );
                            }
                        }
                        Some("technique") => push_new(&mut out.techniques, concept),
                        None if facet_of(&concept) == Some(Facet::Technique) => {
                            push_new(&mut out.techniques, concept);
                        }
                        _ => push_new(&mut out.materials, concept),
                    }
                }
            }
            let displays: Vec<_> = set
                .all("displayMaterialsTech")
                .filter(|d| d.value().is_some())
                .collect();
            if held.is_empty() && !marks && self.listed(&displays, &mut out) {
                continue;
            }
            for text in self.walk.texts(displays, lang) {
                if !repeats(&text.value, &held) && !repeats(&text.value, &out.sentences) {
                    out.sentences.push(text);
                }
            }
        }
        out
    }

    /// A display that is a plain list of terms the table knows ("Holz, Leim"):
    /// each becomes a concept. A sentence stays one.
    fn listed(&mut self, displays: &[&Element], out: &mut Matter) -> bool {
        let lang = self.lang.clone();
        let Some(first) = displays.first() else {
            return false;
        };
        let text = first.text();
        let pieces: Vec<_> = text.split([',', ';']).map(str::trim).collect();
        let facets: Option<Vec<_>> = pieces
            .iter()
            .map(|p| facet_of(&Concept::label(*p)))
            .collect();
        let (Some(facets), 1) = (facets, displays.len()) else {
            return false;
        };
        let Some(whole) = self.walk.text(first, lang.as_deref()) else {
            return false;
        };
        for (piece, facet) in pieces.iter().zip(facets) {
            let concept = Concept {
                labels: vec![Text::with_lang(*piece, whole.lang.as_deref())],
                ids: Vec::new(),
                ..Concept::default()
            };
            match facet {
                Facet::Technique => push_new(&mut out.techniques, concept),
                _ => push_new(&mut out.materials, concept),
            }
        }
        true
    }

    pub fn event(&mut self, set: &Element) {
        let lang = self.lang.clone();
        let lang = lang.as_deref();
        let displays: Vec<_> = set.all("displayEvent").collect();
        let Some(e) = set.first("event") else {
            let mut event = Event::new(EventKind::Other);
            event.descriptions = self.walk.texts(displays, lang);
            if !event.is_empty() {
                self.record.events.push(event);
            }
            return;
        };
        let kind = e
            .first("eventType")
            .and_then(|t| self.walk.concept(t, lang));
        let word = kind.as_ref().and_then(event_word);
        let mut event = Event::new(word.map_or(EventKind::Other, kind_of_word));
        // "Production" alone says nothing more than the kind itself.
        let (uri, term) = canonical_event(event.kind);
        let mut kind =
            kind.filter(|k| k.ids != [uri] || k.labels != [Text::with_lang(term, Some("en"))]);
        // Nor does the code that places a word unknown to us.
        if let Some(k) = &mut kind
            && !k.labels.is_empty()
        {
            let mut own = k.clone();
            own.ids.retain(|id| id != uri);
            if !says_kind(&own, event.kind) {
                *k = own;
            }
        }
        let named: Vec<_> = e
            .all("eventName")
            .flat_map(|n| n.all("appellationValue"))
            .filter(|n| n.value().is_some())
            .collect();
        let automatic = |n: &Element| {
            let name = fold(&n.text());
            kind.iter().flat_map(|k| &k.labels).any(|l| {
                name.strip_prefix(fold(&l.value).as_str())
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with(" obj "))
            })
        };
        let (made_up, named): (Vec<_>, Vec<_>) = named.into_iter().partition(|n| automatic(n));
        for n in made_up {
            self.walk.refuse(n, AUTOMATIC_NAME);
        }
        for e in e.all("eventActor") {
            for mut p in self.walk.participations(e, event.kind, lang) {
                // Whoever made the model is not the author of what follows it.
                if word == Some("model") && p.attribution.is_direct() {
                    p.attribution = Attribution::After;
                }
                event.participations.push(p);
            }
        }
        // A publication with a name is a book about the object, not one of it;
        // so is an entry in a catalogue.
        if word == Some("entry") || event.kind == EventKind::Publication && !named.is_empty() {
            for actor in e.descendants("actorInRole") {
                for part in actor.elements().filter(|c| c.name != "actor") {
                    self.walk.refuse(part, CITED_ROLE);
                }
            }
            let what = kind.filter(|_| word == Some("entry"));
            self.citation(e, what.as_ref(), &event.participations);
            return;
        }
        for date in e.all("eventDate") {
            match event.date {
                None => event.date = self.walk.date(date, lang),
                Some(_) => self.walk.refuse(date, super::values::ONE_ONLY),
            }
        }
        for place in e.all("eventPlace") {
            if let Some(place) = self.walk.place(place, lang) {
                push_new(&mut event.places, place);
            }
        }
        for c in e.all("culture").chain(e.all("periodName")) {
            if let Some(culture) = self.walk.concept(c, lang) {
                push_new(&mut event.cultures, culture);
            }
        }
        let method = e
            .all("eventMethod")
            .find_map(|m| self.walk.concept(m, lang));
        let names = self.walk.texts(named, lang);
        event.label = kind;
        match event.kind {
            EventKind::Acquisition | EventKind::Provenance if method.is_some() => {
                event.label = method;
            }
            EventKind::Exhibition if !names.is_empty() => {
                event.label = Some(Concept {
                    labels: names,
                    ids: self
                        .walk
                        .iris(e.all("eventID").filter(|i| i.text().starts_with("http"))),
                    ..Concept::default()
                });
            }
            _ => event.descriptions = names,
        }
        for notes in e.all("eventDescriptionSet") {
            let values = notes.all("descriptiveNoteValue");
            for text in self.walk.texts(values, lang) {
                push_new(&mut event.descriptions, text);
            }
        }
        for text in self.walk.texts(displays, lang) {
            if !repeats(&text.value, &event) {
                event.descriptions.push(text);
            }
        }
        let matter = self.matter(e.all("eventMaterialsTech"));
        let of_object = word == Some("unspecified")
            || matches!(
                event.kind,
                EventKind::Production | EventKind::Conception | EventKind::Capture
            );
        if of_object {
            matter.into_record(&mut self.record);
        } else {
            // A restoration's materials are not the object's.
            event.materials = matter.materials;
            event.techniques = matter.techniques;
            for text in matter.sentences {
                push_new(&mut event.descriptions, text);
            }
        }
        if event.kind == EventKind::Production {
            for set in e.all("eventObjectMeasurements") {
                self.dimensions(set);
            }
        }
        if let Some(Agent { names, ids, .. }) = &self.record.holder {
            let holder = |a: &Agent| {
                a.ids.iter().any(|i| ids.contains(i))
                    || a.first_name()
                        .is_some_and(|n| names.iter().any(|h| h.value == n))
            };
            // The owner named in its acquisition by the holder is the holder.
            if event.kind == EventKind::Acquisition {
                for p in event.participations.iter_mut().filter(|p| holder(&p.agent)) {
                    p.role = Role::Acquirer;
                }
            }
        }
        let says_something = Event {
            label: None,
            ..event.clone()
        } != Event::new(event.kind);
        if says_something || word != Some("unspecified") {
            self.record.events.push(event);
        }
    }

    /// One line for a publication that speaks of the object.
    fn citation(&mut self, e: &Element, what: Option<&Concept>, authors: &[Participation]) {
        let lang = self.lang.clone();
        let names = e.all("eventName").flat_map(|n| n.all("appellationValue"));
        let what = what.and_then(Concept::first_label);
        let mut parts: Vec<String> = what.map(str::to_owned).into_iter().collect();
        for p in authors {
            parts.extend(p.agent.first_name().map(str::to_owned));
        }
        parts.extend(self.walk.texts(names, None).into_iter().map(|t| t.value));
        for place in e.all("eventPlace") {
            let place = self.walk.place(place, None);
            parts.extend(place.and_then(|p| p.first_name().map(str::to_owned)));
        }
        for date in e.all("eventDate") {
            parts.extend(self.walk.date(date, None).map(|d| d.show()));
        }
        for d in e.all("eventDescriptionSet") {
            let notes = self.walk.texts(d.all("descriptiveNoteValue"), None);
            parts.extend(notes.into_iter().map(|t| t.value));
        }
        self.cited(Text::with_lang(parts.join(", "), lang.as_deref()));
    }

    /// Adds a bibliographic note unless one says as much already.
    pub fn cited(&mut self, text: Text) {
        let known = self
            .record
            .notes
            .iter()
            .any(|n| n.kind == NoteKind::Bibliography && repeats(&text.value, &n.text));
        if !known && !text.value.is_empty() {
            self.record.notes.push(Note {
                kind: NoteKind::Bibliography,
                text,
                label: None,
            });
        }
    }
}

/// What the alignment table says a term is, when it is unambiguous there.
fn facet_of(concept: &Concept) -> Option<Facet> {
    [Facet::Material, Facet::Technique]
        .into_iter()
        .find(|f| vocab::align(*f, concept).is_some())
}
