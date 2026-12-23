use super::{Root, Writer, kind, push};
use crate::{crm::terms::*, vocab::Facet};
use serde_json::{Map, Value, json};
use silene_model::*;

impl Writer<'_> {
    pub(super) fn events(&mut self) {
        for event in &self.r.events {
            self.event(event);
        }
    }

    /// The making of the thing, to add to.
    pub(super) fn made_with(&mut self, property: &str, technique: Value) {
        let class = match property {
            "produced_by" => "Production",
            _ => "Creation",
        };
        let made = self
            .doc
            .entry(property)
            .or_insert_with(|| json!({"type": class}));
        if let Some(made) = made.as_object_mut() {
            push(made, "technique", technique);
        }
    }

    fn event(&mut self, e: &Event) {
        use EventKind::*;
        let object = self.root == Root::Object;
        let (property, class) = match (self.root, e.kind) {
            (Root::Activity, Exhibition) => {
                // What the record of an exhibition says of it.
                let mut said = self.described(e, "Activity");
                said.remove("type");
                for (property, value) in said {
                    match value {
                        Value::Array(values) => {
                            for value in values {
                                push(&mut self.doc, &property, value);
                            }
                        }
                        value => drop(self.doc.entry(property).or_insert(value)),
                    }
                }
                for label in e.label.iter().flat_map(|l| &l.labels) {
                    if exhibition_name(e).is_some() {
                        let name = self.entities.name(label, None);
                        push(&mut self.doc, "identified_by", name);
                    }
                }
                return;
            }
            (Root::Activity, _) => return self.event_text(e),
            (Root::Object, Production) => ("produced_by", "Production"),
            (_, Production | Conception | Capture) => ("created_by", "Creation"),
            (Root::Object, Acquisition) => ("changed_ownership_through", "Acquisition"),
            (Root::Object, Modification) => ("modified_by", "Modification"),
            (Root::Object, Find) => ("encountered_by", "Encounter"),
            (Root::Object, Destruction) if !self.doc.contains_key("destroyed_by") => {
                ("destroyed_by", "Destruction")
            }
            _ => ("used_for", "Activity"),
        };
        let mut said = self.described(e, class);
        if let Some(name) = exhibition_name(e)
            && let Some(entity) = self.entities.exhibition(name, &said)
        {
            said.insert("part_of".into(), entity);
        }
        if let Some(label) = &e.label
            && exhibition_name(e).is_none()
            && let Some(label) = self.entities.kind(label)
        {
            push(&mut said, "classified_as", label);
        }
        match property {
            "produced_by" | "created_by" => {
                let of_image = object && property == "created_by";
                let to = match of_image {
                    true => &mut self.image,
                    false => &mut self.doc,
                };
                // Several makings are the parts of one.
                match to.get_mut(property).and_then(Value::as_object_mut) {
                    None => drop(to.insert(property.into(), Value::Object(said))),
                    Some(made) if made.contains_key("part") && made.len() == 2 => {
                        push(made, "part", Value::Object(said));
                    }
                    Some(made) => {
                        let first = Value::Object(std::mem::take(made));
                        made.insert("type".into(), json!(class));
                        made.insert("part".into(), json!([first, said]));
                    }
                }
            }
            "destroyed_by" => {
                self.doc.insert(property.into(), Value::Object(said));
            }
            _ => push(&mut self.doc, property, Value::Object(said)),
        }
    }

    fn described(&mut self, e: &Event, class: &str) -> Map<String, Value> {
        let mut out = Map::new();
        out.insert("type".into(), json!(class));
        if let Some(term) = event_term(e.kind) {
            push(&mut out, "classified_as", kind(term));
        }
        if let Some(date) = &e.date {
            self.entities.date(&mut out, date);
        }
        for place in &e.places {
            if let Some(place) = self.entities.place(place) {
                push(&mut out, "took_place_at", place);
            }
        }
        for culture in &e.cultures {
            if let Some(mut culture) = self.entities.kind(culture) {
                culture["classified_as"] = json!([kind(CULTURE)]);
                push(&mut out, "classified_as", culture);
            }
        }
        for text in &e.descriptions {
            let text = self
                .entities
                .statement(note_term(NoteKind::Description), text);
            push(&mut out, "referred_to_by", text);
        }
        for technique in &e.techniques {
            if class == "Destruction" {
                for label in &technique.labels {
                    self.told(&mut out, REMARKS, label);
                }
            } else if let Some(t) = self.entities.concept(Facet::Technique, technique) {
                push(&mut out, "technique", t);
                for part in super::entity::parts(Facet::Technique, technique) {
                    push(&mut out, "technique", part);
                }
            }
        }
        for label in e.materials.iter().flat_map(|m| &m.labels) {
            self.told(&mut out, note_term(NoteKind::Materials), label);
        }
        for p in &e.participations {
            self.participation(&mut out, class, p);
        }
        out
    }

    fn told(&mut self, event: &mut Map<String, Value>, term: Term, text: &Text) {
        let text = self.entities.statement(term, text);
        push(event, "referred_to_by", text);
    }

    /// A participation told, not modelled: its role is still a concept.
    fn in_words(&mut self, event: &mut Map<String, Value>, p: &Participation, mut text: Value) {
        let role = p.role_label.as_ref();
        if let Some(role) = role.and_then(|r| self.entities.kind(r)) {
            text["classified_as"] = json!([text["classified_as"][0], role]);
        }
        push(event, "referred_to_by", text);
    }

    fn participation(&mut self, event: &mut Map<String, Value>, class: &str, p: &Participation) {
        // Only a making has parts, each with its own actor and role.
        let making = matches!(class, "Production" | "Creation");
        let Some(agent) = self.entities.agent(&p.agent) else {
            let text = self.entities.agent_text(CREATOR, &sentence(p), &p.agent);
            return self.in_words(event, p, text);
        };
        if stance(p) == Stance::Did {
            let direct = match (class, p.role) {
                ("Acquisition", Role::PreviousOwner) => "transferred_title_from",
                ("Acquisition", Role::Acquirer) => "transferred_title_to",
                ("Acquisition" | "Destruction", _) | (_, Role::PreviousOwner) => "",
                ("Production" | "Creation", Role::Creator | Role::Photographer)
                    // Who made only the frame did not make the whole.
                    if p.extent.is_none() =>
                {
                    "carried_out_by"
                }
                ("Production" | "Creation", _) => "",
                _ => "carried_out_by",
            };
            if !direct.is_empty() {
                push(event, direct, agent.clone());
                if p.role_label.is_none() && p.extent.is_none() {
                    return;
                }
            }
        }
        if !making || p.role == Role::PreviousOwner {
            let text = self.entities.statement(REMARKS, &sentence(p));
            return self.in_words(event, p, text);
        }

        let mut part = Map::new();
        if stance(p) != Stance::Did {
            push(&mut part, "classified_as", kind(qualifier(p)));
        }
        let role = p.role_label.as_ref();
        match role.and_then(|r| self.entities.kind(r)) {
            Some(role) => push(&mut part, "classified_as", role),
            None => {
                let word = crate::lido::role_word(p.role);
                self.told(&mut part, REMARKS, &Text::with_lang(word, Some("en")));
            }
        }
        if let Some(label) = &p.attribution_label {
            self.told(&mut part, REMARKS, label);
        }
        if let Some(extent) = &p.extent {
            self.told(&mut part, REMARKS, &Text::new(extent.as_str()));
        }
        let property = match stance(p) {
            Stance::Influenced => "influenced_by",
            _ => "carried_out_by",
        };
        if stance(p) == Stance::Attributed || doubted(p) {
            part.insert("type".into(), json!("AttributeAssignment"));
            part.insert("assigned_property".into(), json!(property));
            part.insert("assigned".into(), json!([agent]));
            push(event, "attributed_by", Value::Object(part));
        } else {
            part.insert("type".into(), json!(class));
            push(&mut part, property, agent);
            push(event, "part", Value::Object(part));
        }
    }

    /// What happens to an exhibition, which Linked Art has no room for.
    fn event_text(&mut self, e: &Event) {
        // Named in passing, they are known all the same.
        for p in &e.participations {
            self.entities.agent(&p.agent);
        }
        let mut words: Vec<String> = Vec::new();
        words.extend(
            e.label
                .iter()
                .flat_map(|l| &l.labels)
                .map(|l| l.value.clone()),
        );
        if let Some(date) = &e.date {
            words.extend(super::entity::date_words(date));
        }
        words.extend(e.participations.iter().map(|p| sentence(p).value));
        words.extend(
            e.places
                .iter()
                .filter_map(|p| p.first_name().map(str::to_owned)),
        );
        let things = e.cultures.iter().chain(&e.techniques).chain(&e.materials);
        words.extend(things.filter_map(|c| c.first_label().map(str::to_owned)));
        if !words.is_empty() {
            self.say(REMARKS, &Text::new(words.join(", ")));
        }
        for text in &e.descriptions {
            self.say(REMARKS, text);
        }
    }
}

/// A participation in words, for where there is no property to say it.
fn sentence(p: &Participation) -> Text {
    let role = p.role_label.as_ref().and_then(|l| l.labels.first());
    let word = role.map_or(crate::lido::role_word(p.role), |l| &l.value);
    let mut who: Vec<&str> = Vec::new();
    match p.agent.first_name() {
        Some(name) => who.push(name),
        None => who.extend(p.agent.ids.first().map(String::as_str)),
    }
    if stance(p) != Stance::Did {
        who.push(match &p.attribution_label {
            Some(label) => &label.value,
            None => qualifier(p).1,
        });
    }
    who.extend(p.extent.as_deref());
    let lang = role.map_or(Some("en"), |l| l.lang.as_deref());
    Text::with_lang(format!("{word}: {}", who.join(", ")), lang)
}
