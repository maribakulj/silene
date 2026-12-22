use crate::{Context, Field, Policy, PublicRecord, Selector};
use silene_model::*;
use std::collections::BTreeSet;
use unicode_normalization::UnicodeNormalization;

/// Why a record is not published at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The source hides it.
    Hidden,
    /// A person hid this very record in Silene.
    HiddenHere,
    /// The source does not say, and nobody answered for it.
    VisibilityUnknown,
    /// Outside the collections chosen, or excluded by a rule.
    OutOfScope,
    /// It has no identifier, or it holds patron data.
    Unsafe,
}

/// The names of what was held back: never the values.
pub type Withheld = BTreeSet<String>;

#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    Publish {
        record: Box<PublicRecord>,
        withheld: Withheld,
    },
    Refuse(Refusal),
}

impl Decision {
    pub fn published(self) -> Option<PublicRecord> {
        match self {
            Self::Publish { record, .. } => Some(*record),
            Self::Refuse(_) => None,
        }
    }
}

struct Gate<'a> {
    policy: &'a Policy,
    withheld: Withheld,
}

impl Gate<'_> {
    /// `value` if `field` is approved, else nothing and a note of it.
    fn keep<T: Default + PartialEq>(&mut self, field: Field, value: T) -> T {
        if value == T::default() || self.policy.allows(&field) {
            return value;
        }
        self.withheld.insert(field.name());
        T::default()
    }

    /// Keeps the items whose field is approved.
    fn sift<T>(&mut self, items: Vec<T>, field_of: impl Fn(&T) -> Option<Field>) -> Vec<T> {
        items
            .into_iter()
            .filter(|item| match field_of(item) {
                Some(field) if self.policy.allows(&field) => true,
                Some(field) => {
                    self.withheld.insert(field.name());
                    false
                }
                None => {
                    self.withheld.insert("never_published".to_owned());
                    false
                }
            })
            .collect()
    }

    /// `None`: it was nothing but a point on the map.
    fn place(&mut self, mut place: Place) -> Option<Place> {
        place.coordinates = self.keep(Field::Coordinates, place.coordinates);
        (place != Place::default()).then_some(place)
    }
}

impl Policy {
    /// Decides what of `source` the public may see. Whatever is not approved
    /// is left out here, before anything is stored.
    pub fn apply(&self, source: SourceRecord, context: &Context) -> Decision {
        if self.hidden.contains(&source.record.id) {
            return Decision::Refuse(Refusal::HiddenHere);
        }
        let SourceRecord {
            record,
            visibility,
            sensitive,
            ties,
            unread: _,
        } = source;
        match visibility {
            Visibility::Public => {}
            Visibility::Hidden(_) => return Decision::Refuse(Refusal::Hidden),
            Visibility::Unknown if self.unknown_visibility_is_public => {}
            Visibility::Unknown => return Decision::Refuse(Refusal::VisibilityUnknown),
        }
        if record.id.trim().is_empty() || sensitive.iter().any(|s| s.kind == SensitiveKind::Patron)
        {
            return Decision::Refuse(Refusal::Unsafe);
        }
        if !self.in_scope(&record) {
            return Decision::Refuse(Refusal::OutOfScope);
        }
        let mut gate = Gate {
            policy: self,
            withheld: Withheld::new(),
        };
        if !sensitive.is_empty() {
            gate.withheld.insert("never_published".to_owned());
        }
        if !ties.is_empty() {
            gate.withheld.insert("unknown_parts".to_owned());
        }
        let keeper = record.holder.clone();
        // Every part is named: a new one does not compile until it is decided.
        let Record {
            id,
            domain,
            kind,
            types,
            titles,
            identifiers,
            notes,
            events,
            materials,
            techniques,
            dimensions,
            subjects,
            languages,
            holder,
            collections,
            on_display,
            relations,
            media,
            rights,
            edition,
            archival,
            extra,
            modified,
        } = record;

        // A picture whose licence has ended is not shown; its record is.
        let expired = rights.iter().any(|r| {
            r.scope != RightScope::Metadata
                && r.expires
                    .is_some_and(|e| e.last_key() < context.today.first_key())
        });
        let media = gate.sift(media, |m| match m.kind {
            MediaKind::LocalFile => None,
            MediaKind::Page => Some(Field::Links),
            _ if expired => None,
            _ => Some(Field::Images),
        });
        let archival = archival.map(|a| {
            let Archival {
                level,
                history,
                arrangement,
                access,
                ancestors,
            } = a;
            Archival {
                level: gate.keep(Field::Hierarchy, level),
                history: gate.keep(Field::ArchivalContext, history),
                arrangement: gate.keep(Field::ArchivalContext, arrangement),
                access: gate.keep(Field::Access, access),
                ancestors: gate.keep(Field::Hierarchy, ancestors),
            }
        });
        let record = Record {
            id,
            domain,
            kind,
            types: gate.keep(Field::Types, types),
            titles: gate.keep(Field::Titles, titles),
            identifiers: gate.keep(Field::Identifiers, identifiers),
            notes: gate.sift(notes, |n| note_field(n.kind)),
            events: events
                .into_iter()
                .filter_map(|e| event(&mut gate, e, keeper.as_ref()))
                .collect(),
            materials: gate.keep(Field::Materials, materials),
            techniques: gate.keep(Field::Techniques, techniques),
            dimensions: gate.keep(Field::Dimensions, dimensions),
            subjects: subjects_of(&mut gate, subjects),
            languages: gate.keep(Field::Languages, languages),
            holder: gate.keep(Field::Holder, holder),
            collections: gate.keep(Field::Collections, collections),
            on_display: gate.keep(Field::OnDisplay, on_display),
            relations: gate.sift(relations, |r| {
                Some(match r {
                    Relation::ShownIn { .. } | Relation::Shows { .. } => Field::Exhibitions,
                    _ => Field::Relations,
                })
            }),
            media,
            rights: gate.keep(Field::Rights, rights),
            edition: gate.keep(Field::Edition, edition),
            archival: archival.filter(|a| *a != Archival::default()),
            extra: extra
                .into_iter()
                .filter(|(name, _)| {
                    let field = Field::Extra(name.clone());
                    let ok = gate.policy.allows(&field);
                    if !ok {
                        gate.withheld.insert(field.name());
                    }
                    ok
                })
                .collect(),
            modified: gate.keep(Field::Modified, modified),
        };
        Decision::Publish {
            record: Box::new(PublicRecord(record)),
            withheld: gate.withheld,
        }
    }

    fn in_scope(&self, record: &Record) -> bool {
        // One source writes "é" in one character, the other in two.
        let folded = |s: &str| {
            let words: Vec<&str> = s.split_whitespace().collect();
            words.join(" ").to_lowercase().nfc().collect::<String>()
        };
        let labels = |concepts: &[Concept]| -> Vec<String> {
            concepts
                .iter()
                .flat_map(|c| &c.labels)
                .map(|t| folded(&t.value))
                .collect()
        };
        if let Some(chosen) = &self.collections {
            let names = labels(&record.collections);
            if !chosen.iter().any(|c| names.contains(&folded(c))) {
                return false;
            }
        }
        !self.exclusions.iter().any(|rule| {
            let held = match &rule.selector {
                Selector::Type => labels(&record.types),
                Selector::Collection => labels(&record.collections),
                Selector::Extra { name } => record
                    .extra
                    .get(name)
                    .into_iter()
                    .flatten()
                    .map(|t| folded(&t.value))
                    .collect(),
            };
            rule.values.iter().any(|v| held.contains(&folded(v)))
        })
    }
}

/// `None`: never published, whatever the operator approves.
fn note_field(kind: NoteKind) -> Option<Field> {
    match kind {
        NoteKind::Description | NoteKind::Abstract | NoteKind::TableOfContents => {
            Some(Field::Descriptions)
        }
        NoteKind::Extent => Some(Field::Extent),
        NoteKind::Materials => Some(Field::Materials),
        NoteKind::Inscription => Some(Field::Inscriptions),
        NoteKind::Bibliography => Some(Field::Bibliography),
        NoteKind::Provenance => Some(Field::Provenance),
        NoteKind::Exhibition => Some(Field::Exhibitions),
        NoteKind::Other => Some(Field::OtherNotes),
        NoteKind::Condition | NoteKind::Internal => None,
    }
}

fn subjects_of(gate: &mut Gate<'_>, subjects: Vec<Subject>) -> Vec<Subject> {
    gate.sift(subjects, |s| {
        Some(match s.kind {
            SubjectKind::Agent { .. } => Field::People,
            SubjectKind::Place { .. } => Field::SubjectPlaces,
            SubjectKind::Concept { .. } | SubjectKind::Period { .. } | SubjectKind::Work { .. } => {
                Field::Subjects
            }
        })
    })
    .into_iter()
    .filter_map(|s| {
        Some(match s.kind {
            SubjectKind::Place { place } => Subject {
                kind: SubjectKind::Place {
                    place: gate.place(place)?,
                },
                depicted: s.depicted,
            },
            _ => s,
        })
    })
    .collect()
}

/// Whether both are plainly the same: an identifier or a name in common.
fn same(a: &Agent, b: &Agent) -> bool {
    a.ids.iter().any(|id| b.ids.contains(id))
        || a.names
            .iter()
            .any(|n| b.names.iter().any(|m| m.value == n.value))
}

fn event(gate: &mut Gate<'_>, event: Event, keeper: Option<&Agent>) -> Option<Event> {
    let event = if event.kind == EventKind::Provenance && !gate.policy.allows(&Field::Provenance) {
        // The names of the owners have a field of their own.
        let owners = Event {
            participations: event.participations.clone(),
            ..Event::new(event.kind)
        };
        if owners != event {
            gate.withheld.insert(Field::Provenance.name());
        }
        owners
    } else {
        event
    };
    let Event {
        kind,
        label,
        participations,
        date,
        places,
        materials,
        techniques,
        cultures,
        descriptions,
    } = event;
    // The field that opens the event as a whole, then those of its parts.
    let making = matches!(
        kind,
        EventKind::Production | EventKind::Conception | EventKind::Publication | EventKind::Capture
    );
    let whole = match kind {
        EventKind::Production
        | EventKind::Conception
        | EventKind::Publication
        | EventKind::Capture => None,
        EventKind::Exhibition => Some(Field::Exhibitions),
        EventKind::Modification => Some(Field::Restorations),
        EventKind::Provenance => None,
        EventKind::Find => None,
        EventKind::Acquisition => None,
        EventKind::Use | EventKind::Move | EventKind::Destruction | EventKind::Other => {
            Some(Field::OtherEvents)
        }
    };
    if let Some(field) = whole
        && !gate.policy.allows(&field)
    {
        gate.withheld.insert(field.name());
        return None;
    }
    let (date_field, place_field, text_field) = match kind {
        _ if making => (
            Some(Field::Dates),
            Some(Field::Places),
            Some(Field::Descriptions),
        ),
        EventKind::Acquisition => (
            Some(Field::AcquisitionDate),
            Some(Field::AcquisitionMethod),
            Some(Field::AcquisitionMethod),
        ),
        EventKind::Find => (
            Some(Field::FindPlaces),
            Some(Field::FindPlaces),
            Some(Field::FindPlaces),
        ),
        _ => (None, None, None),
    };
    let mut part = |field: &Option<Field>| -> bool {
        match field {
            Some(f) if !gate.policy.allows(f) => {
                gate.withheld.insert(f.name());
                false
            }
            _ => true,
        }
    };
    let date = date.filter(|_| part(&date_field));
    let keep_places = places.is_empty() || part(&place_field);
    let keep_text = descriptions.is_empty() || part(&text_field);
    // "Gift", "purchase": the label of an acquisition is its method.
    let label_field = if making { &date_field } else { &text_field };
    let label = label.filter(|_| part(label_field));
    let participations = gate
        .sift(participations, |p| {
            Some(match p.role {
                Role::PreviousOwner => Field::PreviousOwners,
                Role::Publisher | Role::Printer => Field::Publishers,
                _ if making => Field::Makers,
                // Any other buyer is one more past owner, often a private one.
                Role::Acquirer
                    if kind == EventKind::Acquisition
                        && keeper.is_some_and(|k| same(k, &p.agent)) =>
                {
                    Field::AcquisitionMethod
                }
                _ => match kind {
                    // Whoever stands in an acquisition or a provenance event
                    // without a clear role may be the donor.
                    EventKind::Acquisition | EventKind::Provenance => Field::PreviousOwners,
                    EventKind::Exhibition => Field::Exhibitions,
                    EventKind::Modification => Field::Restorations,
                    EventKind::Find => Field::FindPlaces,
                    _ => Field::OtherEvents,
                },
            })
        })
        .into_iter()
        .collect();
    let places = if keep_places {
        places.into_iter().filter_map(|p| gate.place(p)).collect()
    } else {
        Vec::new()
    };
    let out = Event {
        kind,
        label,
        participations,
        date,
        places,
        materials: gate.keep(Field::Materials, materials),
        techniques: gate.keep(Field::Techniques, techniques),
        cultures: gate.keep(Field::Types, cultures),
        descriptions: if keep_text { descriptions } else { Vec::new() },
    };
    (!out.is_empty()).then_some(out)
}
