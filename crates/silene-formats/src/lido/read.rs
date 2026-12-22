use super::{
    sensitive,
    values::{ONE_ONLY, SAID_ELSEWHERE, push_new, repeats},
    walk::{Walk, lang_of},
    write::NO_TITLE,
};
use crate::{
    ReadError, ReadSummary, Sink,
    vocab::{self, fold},
    xml::{self, Element},
};
use silene_model::*;
use std::{io::BufRead, ops::ControlFlow};

const HOLDER_PLACE: &str = "where the holder is, not the object's history";
const NOT_AN_ADDRESS: &str = "not a web address";
const SAME_AS_RECORD: &str = "who sent the record: the same as its holder or its page";
const KIND_OF_RIGHT: &str = "a kind of right, not a licence";
const RELATION_CODE: &str = "the code of a relation kept by its name";
const WHICH_IMAGE: &str = "rights that differ from one image to another are listed together";

fn malformed(reason: &str) -> ReadError {
    ReadError::Malformed {
        format: "LIDO",
        reason: reason.to_owned(),
    }
}

/// Reads every `lido:lido` of a document, whatever wraps them (`lidoWrap`, an
/// OAI-PMH answer…), one at a time.
///
/// LIDO has no word for "may be published": the records come out as
/// [`Visibility::Unknown`] and an operator has to answer for the source.
pub fn read(input: impl BufRead, sink: Sink) -> Result<ReadSummary, ReadError> {
    let mut summary = ReadSummary::default();
    let mut position = 0;
    xml::read_elements(
        input,
        |ns, name| name == "lido" && (ns.contains("lido-schema.org") || ns.is_empty()),
        |e| {
            position += 1;
            match from_xml(&e) {
                Ok(record) => {
                    summary.read += 1;
                    sink(record)
                }
                Err(e) => {
                    summary.failed.push((position, e.to_string()));
                    ControlFlow::Continue(())
                }
            }
        },
    )?;
    Ok(summary)
}

/// Reads one `lido:lido` element already parsed. Same rules as [`read`].
pub fn from_xml(lido: &Element) -> Result<SourceRecord, ReadError> {
    if lido.name != "lido" {
        return Err(malformed("not a lido element"));
    }
    let mut lido = lido.clone();
    let mut out = SourceRecord::new(Record::default(), Visibility::Unknown);
    sensitive::withhold(&mut lido, &mut out);
    let walk = Walk::default();
    let mut reader = Reader {
        walk: &walk,
        lang: None,
        record: Record {
            domain: Domain::Museum,
            ..Record::default()
        },
    };
    reader.record(&lido)?;
    out.record = reader.record;
    walk.report(&lido, &mut out);
    Ok(out)
}

pub(super) struct Reader<'w> {
    pub walk: &'w Walk,
    /// The language of the metadata wrapper being read.
    pub lang: Option<String>,
    pub record: Record,
}

impl Reader<'_> {
    fn record(&mut self, lido: &Element) -> Result<(), ReadError> {
        for e in lido.all("lidoRecID") {
            self.walk.attrs(e, &["type", "source", "pref", "label"]);
            let Some(value) = self.walk.value(e) else {
                continue;
            };
            if self.record.id.is_empty() {
                self.record.id = value;
            } else {
                self.local_id(value, None);
            }
        }
        if self.record.id.is_empty() {
            return Err(malformed("a record without lidoRecID"));
        }
        for e in lido.all("objectPublishedID") {
            self.walk.attr(e, "type");
            let source = self.walk.attr(e, "source").map(str::to_owned);
            if let Some(value) = self.walk.value(e) {
                let kind = if value.contains("ark:/") {
                    IdentifierKind::Ark
                } else if value.starts_with("10.") || value.contains("doi.org/") {
                    IdentifierKind::Doi
                } else {
                    IdentifierKind::Other
                };
                push_new(
                    &mut self.record.identifiers,
                    Identifier {
                        value,
                        kind,
                        source,
                    },
                );
            }
        }
        // A record in several languages repeats the wrapper; the first gives
        // the single values, all give their terms.
        for e in lido.all("descriptiveMetadata") {
            self.lang = lang_of(e, None);
            self.descriptive(e);
        }
        for e in lido.all("administrativeMetadata") {
            self.lang = lang_of(e, None);
            self.administrative(e);
        }
        for e in lido.all("category") {
            self.category(e);
        }
        self.lang = None;
        self.settle_kind();
        Ok(())
    }

    fn local_id(&mut self, value: String, source: Option<String>) {
        let ids = &mut self.record.identifiers;
        if value != self.record.id && ids.iter().all(|i| i.value != value) {
            ids.push(Identifier {
                value,
                kind: IdentifierKind::Local,
                source,
            });
        }
    }

    fn concept(&self, e: &Element) -> Option<Concept> {
        self.walk.concept(e, self.lang.as_deref())
    }

    fn category(&mut self, e: &Element) {
        let Some(category) = self.walk.concept(e, None) else {
            return;
        };
        let word = category
            .ids
            .iter()
            .map(String::as_str)
            .chain(category.labels.iter().map(|l| l.value.as_str()))
            .find_map(|v| vocab::meaning("category", v));
        match word {
            Some("natural") => self.record.kind = Kind::NaturalObject,
            Some(_) => self.record.kind = Kind::HumanMadeObject,
            None => self.walk.refuse(e, "a category of things we do not know"),
        }
    }

    /// Made by people: only when the source tells of the making.
    fn settle_kind(&mut self) {
        let made = self.record.events.iter().any(|e| {
            matches!(
                e.kind,
                EventKind::Production | EventKind::Conception | EventKind::Publication
            )
        });
        if self.record.kind == Kind::Object && made {
            self.record.kind = Kind::HumanMadeObject;
        }
    }

    fn descriptive(&mut self, e: &Element) {
        for wrap in e.all("objectIdentificationWrap") {
            self.identification(wrap);
        }
        for wrap in e.all("eventWrap") {
            for set in wrap.all("eventSet") {
                self.event(set);
            }
        }
        for wrap in e.all("objectClassificationWrap") {
            self.classification(wrap);
        }
        for wrap in e.all("objectRelationWrap") {
            for set in wrap.descendants("subjectSet") {
                self.subjects(set);
            }
            for set in wrap.descendants("relatedWorkSet") {
                self.related(set);
            }
        }
    }

    fn classification(&mut self, wrap: &Element) {
        for e in wrap.descendants("objectWorkType") {
            self.walk.attr(e, "type");
            for id in e.all("conceptID") {
                self.walk.attr(id, "type");
            }
            if let Some(concept) = self.concept(e) {
                push_new(&mut self.record.types, concept);
            }
        }
        for e in wrap.descendants("classification") {
            let said = std::iter::once(e)
                .chain(e.all("conceptID"))
                .filter_map(|e| Some((e, vocab::meaning("classification", e.attr("type")?)?)))
                .next();
            if let Some((typed, _)) = said {
                self.walk.attr(typed, "type");
            }
            let Some(concept) = self.concept(e) else {
                continue;
            };
            let production = |e: &&mut Event| e.kind == EventKind::Production;
            match said.map(|(_, meaning)| meaning) {
                Some("collection") => push_new(&mut self.record.collections, concept),
                Some("language") => {
                    let codes = concept.labels.into_iter().map(|l| l.value);
                    self.record.languages.extend(codes);
                }
                Some("style") => match self.record.events.iter_mut().find(production) {
                    Some(event) => push_new(&mut event.cultures, concept),
                    None => push_new(&mut self.record.types, concept),
                },
                _ if concept
                    .ids
                    .iter()
                    .any(|i| self.record.types.iter().any(|t| t.ids.contains(i)))
                    && repeats(concept.first_label().unwrap_or(""), &self.record.types) => {}
                _ => push_new(&mut self.record.types, concept),
            }
        }
    }

    fn identification(&mut self, wrap: &Element) {
        let lang = self.lang.clone();
        let lang = lang.as_deref();
        for set in wrap.descendants("titleSet") {
            let kind = set.attr("type").and_then(|t| vocab::meaning("title", t));
            if kind.is_some() {
                self.walk.attr(set, "type");
            }
            for e in set.all("appellationValue") {
                if e.attr("label") == Some(NO_TITLE) {
                    self.walk.refuse(e, NO_TITLE);
                    continue;
                }
                let alternative = self
                    .walk
                    .attr(e, "pref")
                    .is_some_and(|p| vocab::meaning("title", p) == Some("alternative"));
                let Some(text) = self.walk.text(e, lang) else {
                    continue;
                };
                let kind = match kind {
                    Some("former") => TitleKind::Former,
                    Some("translated") => TitleKind::Translated,
                    Some("subtitle") => TitleKind::Subtitle,
                    Some("alternative") => TitleKind::Alternative,
                    _ if alternative => TitleKind::Alternative,
                    _ => TitleKind::Preferred,
                };
                if self
                    .record
                    .titles
                    .iter()
                    .all(|t| t.text.value != text.value)
                {
                    self.record.titles.push(Title { text, kind });
                }
            }
        }
        for e in wrap.descendants("inscriptions") {
            if e.value().is_none() {
                continue;
            }
            let label = self.walk.attr(e, "type").map(str::to_owned);
            let transcribed = e.all("inscriptionTranscription");
            let described = e
                .all("inscriptionDescription")
                .flat_map(|d| d.all("descriptiveNoteValue"));
            for text in self.walk.texts(transcribed.chain(described), lang) {
                self.note(NoteKind::Inscription, text, label.clone());
            }
        }
        for set in wrap.descendants("repositorySet") {
            self.repository(set);
        }
        for state in wrap.descendants("displayStateEditionWrap") {
            for (name, label) in [("displayState", "state"), ("displayEdition", "edition")] {
                for text in self.walk.texts(state.all(name), lang) {
                    self.note(NoteKind::Other, text, Some(label.to_owned()));
                }
            }
        }
        for set in wrap.descendants("objectDescriptionSet") {
            let typed = set.attr("type");
            let said = typed.and_then(|t| vocab::meaning("note", t));
            let kind = match said {
                Some("condition") => NoteKind::Condition,
                Some("provenance") => NoteKind::Provenance,
                Some("exhibition") => NoteKind::Exhibition,
                Some("bibliography") => NoteKind::Bibliography,
                Some("materials") => NoteKind::Materials,
                Some("extent") => NoteKind::Extent,
                Some("abstract") => NoteKind::Abstract,
                Some("table_of_contents") => NoteKind::TableOfContents,
                Some(_) => NoteKind::Description,
                None if typed.is_none() => NoteKind::Description,
                None => NoteKind::Other,
            };
            let label = typed.filter(|t| !t.contains("://"));
            if label.is_some() || kind != NoteKind::Other {
                self.walk.attr(set, "type");
            }
            // "extent" on an extent is no heading.
            let label = label.filter(|l| said.is_none_or(|s| fold(l) != s.replace('_', " ")));
            for e in set.all("descriptiveNoteValue") {
                let label = self.walk.attr(e, "label").or(label);
                if let Some(text) = self.walk.text(e, lang) {
                    self.note(kind, text, label.map(str::to_owned));
                }
            }
            for source in set.all("sourceDescriptiveNote") {
                if repeats(&source.text(), &self.record.holder) {
                    self.walk.done(source);
                }
            }
        }
        for set in wrap.descendants("objectMeasurementsSet") {
            self.dimensions(set);
        }
        let sets = wrap.descendants("objectMaterialsTechSet");
        let matter = self.matter(sets);
        matter.into_record(&mut self.record);
    }

    fn note(&mut self, kind: NoteKind, text: Text, label: Option<String>) {
        push_new(&mut self.record.notes, Note { kind, text, label });
    }

    fn repository(&mut self, set: &Element) {
        let meaning = self
            .walk
            .attr(set, "type")
            .and_then(|t| vocab::meaning("location", t));
        let agent = set
            .first("repositoryName")
            .and_then(|n| self.walk.agent(n))
            .map(|a| Agent {
                kind: AgentKind::Group,
                ..a
            });
        for e in set.all("workID") {
            let source = e.attr("type");
            let kind = match source.and_then(|t| vocab::meaning("workid", t)) {
                Some("inventory") => IdentifierKind::Inventory,
                Some("call_number") => IdentifierKind::CallNumber,
                Some("isbn") => IdentifierKind::Isbn,
                Some("issn") => IdentifierKind::Issn,
                // The number a museum gives is that of its inventory.
                _ if source.is_none_or(|s| s == lido!("lido00100")) => IdentifierKind::Inventory,
                _ => IdentifierKind::Other,
            };
            self.walk.attr(e, "type");
            if let Some(value) = self.walk.value(e) {
                let source = match kind {
                    IdentifierKind::Other => source
                        .filter(|s| !s.contains("lido-schema.org") && *s != "other")
                        .map(str::to_owned),
                    _ => self.walk.attr(e, "label").map(str::to_owned),
                };
                push_new(
                    &mut self.record.identifiers,
                    Identifier {
                        value,
                        kind,
                        source,
                    },
                );
            }
        }
        if meaning == Some("former") {
            if let Some(agent) = agent {
                self.record.events.push(Event {
                    participations: vec![Participation {
                        agent,
                        role: Role::PreviousOwner,
                        ..Participation::default()
                    }],
                    ..Event::new(EventKind::Provenance)
                });
            }
            return;
        }
        if let Some(agent) = agent {
            if self.record.holder.is_none() {
                self.record.holder = Some(agent);
            } else if let Some(name) = set.first("repositoryName") {
                self.walk.refuse(name, ONE_ONLY);
            }
        }
        for place in set.all("repositoryLocation") {
            self.location(place);
        }
    }

    /// Only a place the source says is open to the public is kept.
    fn location(&mut self, place: &Element) {
        let open = |value: &str| match vocab::find("display", value) {
            Some(said) => said == "on",
            None => vocab::prefix("room", value).is_some(),
        };
        let mut shown: Vec<_> = place
            .descendants("appellationValue")
            .into_iter()
            .chain(place.descendants("term"))
            .filter(|e| open(&e.text()))
            .collect();
        for class in place.all("placeClassification") {
            if class.attr("type").and_then(|t| vocab::exact("display", t)) == Some("on") {
                self.walk.attr(class, "type");
                shown = class.all("term").collect();
            }
        }
        for e in &shown {
            self.walk.attr(e, "label");
        }
        if self.record.on_display.is_none() {
            self.record.on_display = self.walk.pick(shown, self.lang.as_deref());
        }
        for e in place.elements() {
            if !self.walk.has_read(e) {
                self.walk.refuse(e, HOLDER_PLACE);
            }
        }
    }

    pub fn dimensions(&mut self, set: &Element) {
        let lang = self.lang.clone();
        let lang = lang.as_deref();
        let mut display = self.walk.pick(set.all("displayObjectMeasurements"), lang);
        for m in set.all("objectMeasurements") {
            let part = m
                .all("extentMeasurements")
                .find_map(|e| self.walk.concept(e, lang))
                .and_then(|c| c.labels.into_iter().next())
                .map(|t| t.value);
            for e in m.all("measurementsSet") {
                let mut kind = Concept::default();
                for e in e.all("measurementType") {
                    if let Some(c) = self.walk.concept(e, lang) {
                        kind.ids.extend(c.ids);
                        kind.labels.extend(c.labels);
                    }
                }
                let unit = e
                    .all("measurementUnit")
                    .find_map(|u| self.walk.concept(u, None))
                    .and_then(|c| Some(c.labels.into_iter().next()?.value));
                let Some(raw) = e.all("measurementValue").find_map(|v| self.walk.value(v)) else {
                    continue;
                };
                let value = raw.replace(',', ".").parse::<f64>().ok();
                let value = value.filter(|v| v.is_finite());
                let sentence = value.is_none().then(|| Text::new(raw));
                self.record.dimensions.push(Dimension {
                    kind,
                    value,
                    unit,
                    part: part.clone(),
                    display: sentence.or_else(|| display.take()),
                });
            }
        }
        if display.is_some() {
            self.record.dimensions.push(Dimension {
                display,
                ..Dimension::default()
            });
        }
    }

    fn subjects(&mut self, set: &Element) {
        let lang = self.lang.clone();
        let lang = lang.as_deref();
        let before = self.record.subjects.len();
        for subject in set.all("subject") {
            let said = subject
                .attr("type")
                .and_then(|t| vocab::meaning("subject", t));
            if said.is_some() {
                self.walk.attr(subject, "type");
            }
            for e in subject.elements() {
                let about = e
                    .descendants("actorID")
                    .iter()
                    .chain(&e.descendants("conceptID"))
                    .filter_map(|i| i.attr("type"))
                    .any(|t| vocab::meaning("subject", t) == Some("about"));
                // Iconclass classifies what a picture shows, by definition.
                let iconclass = e
                    .descendants("conceptID")
                    .iter()
                    .any(|i| i.text().contains("iconclass.org"));
                let kind = match e.name.as_str() {
                    "subjectConcept" => self
                        .walk
                        .concept(e, lang)
                        .map(|concept| SubjectKind::Concept { concept }),
                    "subjectActor" => self
                        .subject_actor(e)
                        .map(|agent| SubjectKind::Agent { agent }),
                    "subjectPlace" => self
                        .walk
                        .place(e, lang)
                        .map(|place| SubjectKind::Place { place }),
                    "subjectDate" => self
                        .walk
                        .date(e, lang)
                        .map(|date| SubjectKind::Period { date }),
                    "subjectEvent" => self
                        .subject_event(e)
                        .map(|concept| SubjectKind::Concept { concept }),
                    "subjectObject" => self
                        .links(e)
                        .into_iter()
                        .next()
                        .map(|link| SubjectKind::Work { link }),
                    _ => None,
                };
                if let Some(kind) = kind {
                    let subject = Subject {
                        kind,
                        depicted: (said == Some("shown") || iconclass) && !about,
                    };
                    push_new(&mut self.record.subjects, subject);
                }
            }
        }
        for e in set.all("displaySubject") {
            let known = repeats(&e.text(), &self.record.subjects[before..].to_vec());
            if let Some(text) = self.walk.text(e, lang).filter(|_| !known) {
                let concept = Concept {
                    labels: vec![text],
                    ids: Vec::new(),
                    ..Concept::default()
                };
                self.record.subjects.push(Subject::concept(concept));
            }
        }
    }

    fn subject_actor(&mut self, e: &Element) -> Option<Agent> {
        let display = self.walk.pick(e.all("displayActor"), self.lang.as_deref());
        let agent = e.first("actor").and_then(|a| self.walk.agent(a));
        match (agent, display) {
            (Some(agent), Some(display)) => {
                if !repeats(&display.value, &agent) {
                    for d in e.all("displayActor") {
                        self.walk.refuse(d, SAID_ELSEWHERE);
                    }
                }
                Some(agent)
            }
            (None, Some(display)) => Some(Agent {
                names: vec![display],
                ..Agent::default()
            }),
            (agent, None) => agent,
        }
    }

    /// The battle, the feast: its name, else its type.
    fn subject_event(&mut self, e: &Element) -> Option<Concept> {
        let lang = self.lang.as_deref();
        let names = e
            .descendants("eventName")
            .into_iter()
            .flat_map(|n| n.all("appellationValue"));
        let mut labels = self.walk.texts(names, lang);
        if labels.is_empty() {
            labels = self.walk.texts(e.all("displayEvent"), lang);
        }
        for d in e.all("displayEvent") {
            if repeats(&d.text(), &labels) {
                self.walk.done(d);
            }
        }
        if labels.is_empty() {
            return e
                .at(&["event", "eventType"])
                .and_then(|t| self.walk.concept(t, lang));
        }
        let ids = e.descendants("eventID");
        Some(Concept {
            ids: self.walk.iris(ids),
            labels,
            ..Concept::default()
        })
    }

    /// The objects a `relatedWork` or `subjectObject` names: one per identifier.
    fn links(&mut self, e: &Element) -> Vec<Link> {
        let lang = self.lang.clone();
        let lang = lang.as_deref();
        let display = self.walk.pick(e.all("displayObject"), lang);
        let mut out = Vec::new();
        for object in e.all("object") {
            let mut label = self.walk.pick(object.all("objectNote"), lang);
            if let Some(display) = &display {
                label = match label {
                    Some(l) if !repeats(&display.value, &l) => Some(Text {
                        value: format!("{}, {}", display.value, l.value),
                        lang: display.lang.clone(),
                    }),
                    Some(l) => Some(l),
                    None => Some(display.clone()),
                };
            }
            let mut uri = None;
            for web in object.all("objectWebResource") {
                match vocab::iri(None, &web.text()) {
                    Some(iri) if uri.is_none() => {
                        self.walk.done(web);
                        self.walk.attrs(web, &["type", "formatResource"]);
                        uri = Some(iri);
                    }
                    Some(_) => self.walk.refuse(web, ONE_ONLY),
                    None if web.value().is_some() => self.walk.refuse(web, NOT_AN_ADDRESS),
                    None => {}
                }
            }
            let ids: Vec<_> = object
                .all("objectID")
                .filter(|i| i.value().is_some())
                .collect();
            for id in &ids {
                self.walk.attrs(id, &["type", "source"]);
                let value = self.walk.value(id);
                let address = value.as_deref().and_then(|v| vocab::iri(None, v));
                // "Bartsch VII.91.77" cites a catalogue: it is no record's key.
                let citation = value.as_ref().filter(|v| v.contains(' ')).cloned();
                if let Some(citation) = citation.filter(|_| address.is_none()) {
                    out.push(Link {
                        label: Some(match &label {
                            Some(l) => Text::with_lang(
                                format!("{}, {citation}", l.value),
                                l.lang.as_deref(),
                            ),
                            None => Text::new(citation),
                        }),
                        uri: uri.clone().filter(|_| ids.len() == 1),
                        record_id: None,
                    });
                    continue;
                }
                out.push(Link {
                    label: label.clone(),
                    uri: match (ids.len(), &address) {
                        (1, None) => uri.clone(),
                        (1, Some(_)) => uri.clone().or(address.clone()),
                        _ => address.clone(),
                    },
                    record_id: value
                        .filter(|_| address.is_none())
                        .map(|v| self.record_key(v)),
                });
            }
            if ids.is_empty() && (uri.is_some() || label.is_some()) {
                out.push(Link {
                    label,
                    uri,
                    record_id: None,
                });
            }
        }
        if out.is_empty() && display.is_some() {
            out.push(Link {
                label: display,
                ..Link::default()
            });
        }
        out
    }

    /// Some records name each other by their objects ("m/object/12") where
    /// their own keys differ ("m/lido/12"): this record, which has both,
    /// shows how one becomes the other.
    fn record_key(&self, id: String) -> String {
        let cut = |v: &'_ str| v.rfind('/').map(|at| at + 1);
        let own = &self.record.id;
        let Some((stem, key)) = cut(own).map(|at| own.split_at(at)) else {
            return id;
        };
        let translated = self.record.identifiers.iter().find_map(|i| {
            let object_stem = i.value.strip_suffix(key)?;
            let other = id.strip_prefix(object_stem)?;
            (object_stem.ends_with('/') && !other.contains('/')).then(|| format!("{stem}{other}"))
        });
        translated.unwrap_or(id)
    }

    fn related(&mut self, set: &Element) {
        let kind = set.first("relatedWorkRelType");
        let word = kind.and_then(|k| {
            let concept = self.concept(k)?;
            let labels = concept.labels.iter().map(|l| l.value.as_str());
            let ids = concept.ids.iter().map(String::as_str);
            ids.chain(labels)
                .find_map(|v| vocab::meaning("relation", v))
        });
        // Without a relation of ours, the source's word is kept, in one
        // language; its code is reported.
        let label = kind.filter(|_| word.is_none()).and_then(|k| {
            for id in k.all("conceptID") {
                self.walk.refuse(id, RELATION_CODE);
            }
            self.walk.pick(k.all("term"), self.lang.as_deref())
        });
        for work in set.all("relatedWork") {
            let links = self.links(work);
            for d in set.all("displayRelatedWork") {
                if repeats(&d.text(), &links) {
                    self.walk.done(d);
                }
            }
            if word == Some("cited_in") {
                let mut parts: Vec<String> = Vec::new();
                let written = links.iter().find_map(|l| l.label.as_ref()?.lang.clone());
                for link in links {
                    let values = [link.label.map(|l| l.value), link.record_id, link.uri];
                    for part in values.into_iter().flatten() {
                        if !parts.contains(&part) {
                            parts.push(part);
                        }
                    }
                }
                self.cited(Text::with_lang(parts.join(", "), written.as_deref()));
                continue;
            }
            for link in links {
                let relation = match word {
                    Some("part_of") => Relation::PartOf { link },
                    Some("has_part") => Relation::HasPart { link },
                    Some("reproduces") => Relation::Reproduces { link },
                    Some("shown_in") => Relation::ShownIn { link },
                    Some("shows") => Relation::Shows { link },
                    _ => Relation::Related {
                        link,
                        label: label.clone(),
                    },
                };
                push_new(&mut self.record.relations, relation);
            }
        }
    }

    fn administrative(&mut self, e: &Element) {
        for set in e.descendants("rightsWorkSet") {
            self.right(set, RightScope::Work);
        }
        for wrap in e.all("recordWrap") {
            self.about_record(wrap);
        }
        let sets = e.descendants("resourceSet");
        for set in &sets {
            self.resource(set);
        }
        let differ = self
            .record
            .rights
            .iter()
            .filter(|r| r.scope == RightScope::Image)
            .count()
            > 1;
        if differ {
            for r in sets.iter().flat_map(|s| s.all("rightsResource")) {
                self.walk.refuse(r, WHICH_IMAGE);
            }
        }
    }

    fn right(&mut self, e: &Element, scope: RightScope) {
        let mut out = Right {
            scope,
            ..Right::default()
        };
        for kind in e.all("rightsType") {
            let Some(concept) = self.concept(kind) else {
                continue;
            };
            // "Copyright" in the AAT says what kind of right, not which.
            for id in kind.all("conceptID") {
                if vocab::iri(id.attr("source"), &id.text())
                    .is_some_and(|i| i.contains("vocab.getty.edu"))
                {
                    self.walk.refuse(id, KIND_OF_RIGHT);
                }
            }
            let licence = concept
                .ids
                .iter()
                .find(|i| !i.contains("vocab.getty.edu"))
                .cloned();
            match (&out.uri, licence) {
                (None, Some(uri)) => out.uri = Some(uri),
                (Some(held), Some(uri)) if *held != uri => self.walk.refuse(kind, ONE_ONLY),
                _ => {}
            }
            let statement = concept.labels.into_iter().next();
            if out.statement.is_none() {
                out.statement = statement;
            } else if statement.is_some_and(|s| !repeats(&s.value, &out.statement)) {
                self.walk.refuse(kind, ONE_ONLY);
            }
        }
        for holder in e.all("rightsHolder") {
            if out.holder.is_none() {
                out.holder = self.walk.agent(holder);
            } else {
                self.walk.refuse(holder, ONE_ONLY);
            }
        }
        out.credit = self.walk.pick(e.all("creditLine"), self.lang.as_deref());
        for date in e.all("rightsDate") {
            for latest in date.all("latestDate") {
                out.expires = Point::parse_iso(&latest.text()).filter(|p| p.year < 9999);
                if out.expires.is_some() {
                    self.walk.done(latest);
                }
            }
        }
        let empty = Right {
            scope,
            ..Right::default()
        };
        if out != empty {
            push_new(&mut self.record.rights, out);
        }
    }

    fn about_record(&mut self, wrap: &Element) {
        for set in wrap.all("recordInfoSet") {
            for link in set.all("recordInfoLink") {
                self.walk.attr(link, "formatResource");
                match vocab::iri(None, &link.text()) {
                    Some(url) => {
                        self.walk.done(link);
                        let page = Media {
                            url,
                            kind: MediaKind::Page,
                            ..Media::default()
                        };
                        push_new(&mut self.record.media, page);
                    }
                    None if link.value().is_some() => self.walk.refuse(link, NOT_AN_ADDRESS),
                    None => {}
                }
            }
            for date in set.all("recordMetadataDate") {
                let changed = date
                    .attr("type")
                    .is_none_or(|t| vocab::meaning("date", t) == Some("modified"));
                let iso = date.text().replacen(' ', "T", 1);
                if changed && Point::parse_iso(&iso).is_some() {
                    self.walk.attr(date, "type");
                    self.walk.done(date);
                    self.record.modified = Some(iso);
                }
            }
        }
        for id in wrap.all("recordID") {
            self.walk.attr(id, "type");
            let source = self.walk.attr(id, "source").map(str::to_owned);
            let Some(value) = self.walk.value(id) else {
                continue;
            };
            if self.record.media.iter().all(|m| m.url != value) {
                self.local_id(value, source);
            }
        }
        for kind in wrap.all("recordType") {
            let word = fold(&kind.text());
            if word.contains("collection") || word.contains("lido00180") {
                self.record.kind = Kind::Set;
                self.walk.done_with(kind);
            } else if ["item", "einzelobjekt", "lido00141", "objet"]
                .iter()
                .any(|w| word.contains(w))
            {
                self.walk.done_with(kind);
            }
        }
        for source in wrap.all("recordSource") {
            let known = source
                .descendants("appellationValue")
                .iter()
                .all(|n| repeats(&n.text(), &self.record.holder));
            if known {
                self.walk.refuse(source, SAME_AS_RECORD);
            }
        }
        for rights in wrap.all("recordRights") {
            self.right(rights, RightScope::Metadata);
        }
    }

    fn resource(&mut self, set: &Element) {
        let lang = self.lang.clone();
        let lang = lang.as_deref();
        let label = self.walk.pick(set.all("resourceDescription"), lang);
        let of_type = set
            .first("resourceType")
            .and_then(|t| self.walk.concept(t, None))
            .and_then(|c| vocab::meaning("media", c.first_label()?));
        for shown in set.all("resourceRepresentation") {
            let typed = shown.attr("type");
            let said = typed.and_then(|t| vocab::meaning("media", t));
            if typed.is_some_and(|t| said.is_some() || t.contains("lido00") || t == "image_full") {
                self.walk.attr(shown, "type");
            }
            for link in shown.all("linkResource") {
                let Some(url) = vocab::iri(None, &link.text()) else {
                    if link.value().is_some() {
                        self.walk.refuse(link, NOT_AN_ADDRESS);
                    }
                    continue;
                };
                self.walk.done(link);
                let format = self.walk.attr(link, "formatResource");
                let family = |f: &str| f.split('/').next().and_then(|f| vocab::exact("media", f));
                let kind = match said.or(of_type).or(format.and_then(family)) {
                    Some("thumbnail") => MediaKind::Thumbnail,
                    Some("iiif_image") => MediaKind::IiifImage,
                    Some("manifest") => MediaKind::IiifManifest,
                    Some("audio") => MediaKind::Audio,
                    Some("video") => MediaKind::Video,
                    Some("document") => MediaKind::Document,
                    _ if format.is_some_and(|f| f.ends_with("pdf") || f.starts_with("text/")) => {
                        MediaKind::Document
                    }
                    _ => MediaKind::Image,
                };
                let side = |wanted: &[&str]| {
                    shown
                        .all("resourceMeasurementsSet")
                        .filter(|m| {
                            m.first("measurementType")
                                .is_some_and(|t| wanted.contains(&fold(&t.text()).as_str()))
                        })
                        .find_map(|m| {
                            let value = m.first("measurementValue")?.text().parse().ok()?;
                            self.walk.done(m);
                            Some(value)
                        })
                };
                let media = Media {
                    url,
                    kind,
                    mime: format.filter(|f| f.contains('/')).map(str::to_owned),
                    label: label.clone(),
                    width: side(&["width", "largeur", "breite"]),
                    height: side(&["height", "hauteur", "hohe"]),
                };
                push_new(&mut self.record.media, media);
            }
        }
        for right in set.all("rightsResource") {
            self.right(right, RightScope::Image);
        }
        // Whoever took the picture has a right to be named with it.
        for source in set.all("resourceSource") {
            let maker = source.attr("type").is_some_and(|t| fold(t) == "creator");
            let Some(name) = source
                .descendants("appellationValue")
                .iter()
                .find_map(|n| n.value())
            else {
                continue;
            };
            let images = |r: &&Right| r.scope == RightScope::Image;
            if repeats(
                &name,
                &self.record.rights.iter().filter(images).collect::<Vec<_>>(),
            ) {
                self.walk.done_with(source);
            } else if maker
                && let Some(right) = self
                    .record
                    .rights
                    .iter_mut()
                    .find(|r| r.scope == RightScope::Image && r.credit.is_none())
            {
                self.walk.done_with(source);
                right.credit = Some(Text::new(name));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = r#"<OAI-PMH xmlns="http://www.openarchives.org/OAI/2.0/"><record><metadata>
      <l:lido xmlns:l="http://www.lido-schema.org"><l:lidoRecID l:type="local" l:source="S">a/1</l:lidoRecID>
      <l:descriptiveMetadata xml:lang="fre"><l:objectIdentificationWrap><l:titleWrap><l:titleSet>
      <l:appellationValue>La Tour</l:appellationValue></l:titleSet></l:titleWrap>
      <l:x l:type="t">kept in sight</l:x></l:objectIdentificationWrap></l:descriptiveMetadata></l:lido>
      </metadata></record><record><l:lido xmlns:l="http://www.lido-schema.org"/></record></OAI-PMH>"#;

    #[test]
    fn reads_inside_a_wrapper_and_reports_the_rest() {
        let mut got = Vec::new();
        let summary = read(DOC.as_bytes(), &mut |r| {
            got.push(r);
            ControlFlow::Continue(())
        })
        .unwrap();
        assert_eq!((summary.read, summary.failed.len()), (1, 1));
        assert_eq!(got[0].record.id, "a/1");
        assert_eq!(got[0].visibility, Visibility::Unknown);
        assert_eq!(
            got[0].record.title(),
            Some(&Text::with_lang("La Tour", Some("fr")))
        );
        let paths: Vec<_> = got[0].unread.iter().map(|u| u.path.as_str()).collect();
        // The element stands for its own attributes.
        assert_eq!(paths, ["descriptiveMetadata/objectIdentificationWrap/x"]);
    }
}
