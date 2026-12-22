//! Who took part, and how plainly the source says so.

use super::{
    values::{SAID_ELSEWHERE, is_preferred, push_new, repeats},
    walk::Walk,
    write::{qualifier_word, role_word},
};
use crate::{
    vocab::{self, fold},
    xml::Element,
};
use silene_model::*;

const LABELLED_NAME: &str = "a name rearranged for display or sorting";
const LIFE_ROLE: &str = "the person's trades, not their part in this event";
const SAME_ROLE: &str = "a second word for the same part in the event";
const PLACE_OF_LIFE: &str = "a place of life: agents have no field for it";
const YEARS_OF_ACTIVITY: &str = "years of activity, not of life";

type Lang<'a> = Option<&'a str>;

/// How a source ties an agent to the work.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Tie {
    attribution: Attribution,
    certainty: Certainty,
}

/// What a qualifier says, `None` when it is not one we know.
fn tie(text: &str) -> Option<Tie> {
    let doubt = text.contains('?') || vocab::find("doubt", text).is_some();
    let certainty = if doubt {
        Certainty::Uncertain
    } else {
        Certainty::Stated
    };
    let attribution = match vocab::find("qualifier", text) {
        Some("former") => {
            return Some(Tie {
                attribution: Attribution::FormerlyAttributedTo,
                certainty: Certainty::Superseded,
            });
        }
        Some("workshop") => Attribution::WorkshopOf,
        Some("circle") => Attribution::CircleOf,
        Some("follower") => Attribution::FollowerOf,
        Some("manner") => Attribution::MannerOf,
        Some("after") => Attribution::After,
        Some("attributed") => Attribution::AttributedTo,
        // "By written note", "certain": the source vouches for it.
        Some(_) => Attribution::Direct,
        None if doubt => Attribution::Direct,
        None => return None,
    };
    Some(Tie {
        attribution,
        certainty,
    })
}

/// The attribution and certainty a qualifier of [`super::write`] reads as.
pub(super) fn tie_of(qualifier: &str) -> (Attribution, Certainty) {
    let t = match tie(qualifier) {
        Some(t) => t,
        None if vocab::exact("role", qualifier).is_some() => Tie::default(),
        None => UNKNOWN,
    };
    (t.attribution, t.certainty)
}

/// An unknown qualifier still says that something is to be said.
const UNKNOWN: Tie = Tie {
    attribution: Attribution::Direct,
    certainty: Certainty::Uncertain,
};

/// A qualifier at the head of a name or of a role. "Atelier Nadar" is a firm:
/// a workshop or a circle must be somebody's.
fn leading_tie(text: &str) -> Option<Tie> {
    let first = vocab::prefix("qualifier", text).or(vocab::prefix("doubt", text))?;
    let folded = fold(text);
    let belongs = folded
        .split(' ')
        .skip(1)
        .take(2)
        .any(|w| ["of", "de", "du", "des", "d", "der", "von", "vom"].contains(&w));
    match first {
        "workshop" | "circle" | "manner" if !belongs => None,
        "certain" | "evidence" => None,
        _ => tie(text),
    }
}

/// The qualifiers a display text puts before the name, or in brackets or
/// between commas after it.
fn display_tie(display: &str, agent: &Agent) -> Option<(Tie, String)> {
    // "nach Albrecht Dürer" for "Dürer, Albrecht": by words, not as a whole.
    let words = agent
        .names
        .iter()
        .flat_map(|n| n.value.split(|c: char| !c.is_alphanumeric()))
        .filter(|w| w.chars().count() > 2 && w.starts_with(char::is_uppercase));
    let found: Vec<_> = words
        .filter_map(|w| Some((display.find(w)?, display.rfind(w)? + w.len())))
        .collect();
    let before = &display[..found.iter().map(|f| f.0).min()?];
    let after = &display[found.iter().map(|f| f.1).max()?..];
    let before = before.trim_matches(|c: char| c.is_whitespace() || ":;,(".contains(c));
    if let Some(t) = tie(before) {
        return Some((t, before.to_owned()));
    }
    if after.trim_start().starts_with('?') {
        return tie("?").map(|t| (t, "?".to_owned()));
    }
    after
        .split(['(', ')', ',', ';', '['])
        .map(str::trim)
        .filter(|piece| !piece.is_empty())
        .find_map(|piece| {
            let whole = vocab::exact("qualifier", piece).or(vocab::exact("doubt", piece));
            let t = if whole.is_some() || piece == "?" {
                tie(piece)
            } else {
                leading_tie(piece)
            };
            t.map(|t| (t, piece.to_owned()))
        })
}

fn role_of(meaning: &str) -> Role {
    match meaning {
        "photographer" => Role::Photographer,
        "acquirer" => Role::Acquirer,
        "previous_owner" => Role::PreviousOwner,
        "commissioner" => Role::Commissioner,
        "curator" => Role::Curator,
        "restorer" => Role::Restorer,
        "organizer" => Role::Organizer,
        "publisher" => Role::Publisher,
        "printer" => Role::Printer,
        "finder" => Role::Finder,
        "contributor" => Role::Contributor,
        "creator" => Role::Creator,
        _ => Role::Other,
    }
}

/// Whether an artist named in such an event is its author's.
fn makes(kind: EventKind) -> bool {
    matches!(
        kind,
        EventKind::Production | EventKind::Conception | EventKind::Publication | EventKind::Capture
    )
}

/// The part of an actor whose role the source does not give.
pub(super) fn default_role(kind: EventKind) -> Role {
    match kind {
        EventKind::Production | EventKind::Conception => Role::Creator,
        EventKind::Capture => Role::Photographer,
        EventKind::Publication => Role::Publisher,
        EventKind::Find => Role::Finder,
        _ => Role::Other,
    }
}

/// "died 1576": the sentence, and the date after its first word.
fn life_date(value: &str) -> DateSpan {
    const WORDS: &[&str] = &[
        "born",
        "died",
        "b.",
        "d.",
        "geboren",
        "gestorben",
        "geb.",
        "gest.",
        "né",
        "née",
        "mort",
        "morte",
    ];
    let whole = DateSpan::parse(value);
    match value.split_once(' ') {
        Some((word, rest))
            if !whole.has_bounds() && WORDS.contains(&word.to_lowercase().as_str()) =>
        {
            let rest = DateSpan::parse(rest);
            DateSpan {
                display: whole.display,
                ..rest
            }
        }
        _ => whole,
    }
}

/// The role a concept says in an event of that kind.
pub(super) fn role_of_label(label: &Concept, kind: EventKind) -> Role {
    let labels = label.labels.iter().map(|t| t.value.as_str());
    let known = labels
        .chain(label.ids.iter().map(String::as_str))
        .find_map(|v| vocab::meaning("role", v));
    let role = match known {
        Some(m) => role_of(m),
        None if label.labels.iter().any(|t| leading_tie(&t.value).is_some()) => default_role(kind),
        None => Role::Other,
    };
    match role {
        Role::Creator | Role::Photographer if !makes(kind) => Role::Other,
        role => role,
    }
}

impl Walk {
    /// An `actor`, or the legal body of a repository, a right or a source.
    pub fn agent(&self, e: &Element) -> Option<Agent> {
        let mut out = Agent::default();
        if let Some(kind) = e.attr("type").and_then(|t| vocab::meaning("actor", t)) {
            self.attr(e, "type");
            out.kind = match kind {
                "person" => AgentKind::Person,
                _ => AgentKind::Group,
            };
        }
        out.ids = self.iris(e.all("actorID").chain(e.all("legalBodyID")));
        let names: Vec<_> = e
            .all("nameActorSet")
            .chain(e.all("legalBodyName"))
            .flat_map(|s| s.all("appellationValue"))
            .filter(|n| n.value().is_some())
            .collect();
        let labelled = |n: &Element| n.attr("label").is_some_and(|l| !l.trim().is_empty());
        let all_labelled = names.iter().all(|n| labelled(n));
        let preferred = |n: &&Element| n.attr("pref").is_some_and(is_preferred);
        let (first, others): (Vec<_>, Vec<_>) = names.into_iter().partition(preferred);
        for name in first.into_iter().chain(others) {
            if labelled(name) && !all_labelled {
                self.refuse(name, LABELLED_NAME);
                continue;
            }
            self.attrs(name, &["pref", "label"]);
            // A name has a language only when it is written on it.
            if let Some(text) = self.text(name, None)
                && out.names.iter().all(|n| n.value != text.value)
            {
                out.names.push(text);
            }
        }
        for e in e.all("nationalityActor") {
            let about_life = |id: &Element| {
                let words = fold(id.attr("type").unwrap_or_default());
                words
                    .split(' ')
                    .any(|w| ["place", "ort", "lieu"].contains(&w))
            };
            let mut nation = Concept::default();
            for id in e.all("conceptID") {
                if about_life(id) {
                    self.refuse(id, PLACE_OF_LIFE);
                } else {
                    nation.ids.extend(self.iri(id));
                }
            }
            if e.elements().next().is_none() || e.first("Concept").is_some() {
                nation = self.concept(e, None).unwrap_or_default();
            }
            for term in e.all("term") {
                push_new(
                    &mut nation.labels,
                    match self.text(term, None) {
                        Some(text) => text,
                        None => continue,
                    },
                );
            }
            if !nation.is_empty() {
                push_new(&mut out.nationalities, nation);
            }
        }
        for vital in e.all("vitalDatesActor") {
            for (name, bound) in [
                ("earliestDate", &mut out.birth),
                ("latestDate", &mut out.death),
            ] {
                for e in vital.all(name) {
                    self.vital_date(e, name == "earliestDate", out.kind, bound);
                }
            }
        }
        (out != Agent {
            kind: out.kind,
            ..Agent::default()
        })
        .then_some(out)
    }

    fn vital_date(&self, e: &Element, birth: bool, kind: AgentKind, held: &mut Option<DateSpan>) {
        let Some(value) = e.value() else {
            self.attrs(e, &["type", "label"]);
            return;
        };
        let words = [e.attr("type"), e.attr("label"), Some(value.as_str())];
        let said: Vec<_> = words
            .into_iter()
            .flatten()
            .filter_map(|v| vocab::meaning("date", v))
            .collect();
        let approximate = said.contains(&"approximate");
        let expected = if birth { "birth" } else { "death" };
        let sure = match said.first() {
            Some(what) if *what == expected => true,
            Some(&"activity") => {
                self.refuse(e, YEARS_OF_ACTIVITY);
                return;
            }
            // An untyped date is one of a life, for whoever has one.
            _ => kind != AgentKind::Group,
        };
        if !sure || held.is_some() || value.starts_with("9999") {
            return;
        }
        self.attr(e, "type");
        if approximate {
            self.attr(e, "label");
        }
        let date = match Point::parse_iso(&value) {
            Some(p) => DateSpan::stated(None, Some(p), Some(p)),
            None => life_date(&value),
        };
        *held = Some(DateSpan {
            approximate: date.approximate || approximate,
            ..date
        });
        self.done(e);
    }

    /// The participations one `eventActor` states.
    pub fn participations(&self, e: &Element, kind: EventKind, lang: Lang) -> Vec<Participation> {
        let display = self.pick(
            e.all("displayActorInRole")
                .filter(|d| d.attr("label").is_none()),
            lang,
        );
        let mut out = Vec::new();
        for in_role in e.all("actorInRole") {
            let Some(agent) = in_role.first("actor").and_then(|a| self.agent(a)) else {
                continue;
            };
            out.extend(self.in_role(in_role, agent, display.as_ref(), kind, lang));
        }
        if let Some(display) = display {
            if out.is_empty() {
                let agent = Agent {
                    names: vec![display.clone()],
                    ..Agent::default()
                };
                let tie = leading_tie(&display.value).unwrap_or_default();
                out.push(Participation {
                    agent,
                    role: default_role(kind),
                    attribution: tie.attribution,
                    certainty: tie.certainty,
                    ..Participation::default()
                });
            } else if !repeats(&display.value, &out) {
                for d in e.all("displayActorInRole") {
                    self.refuse(d, SAID_ELSEWHERE);
                }
            }
        }
        out
    }

    fn in_role(
        &self,
        e: &Element,
        agent: Agent,
        display: Option<&Text>,
        kind: EventKind,
        lang: Lang,
    ) -> Vec<Participation> {
        let mut roles: Vec<(Role, Option<Concept>)> = Vec::new();
        let mut role_tie = None;
        for r in e.all("roleActor") {
            let of_life = |id: &Element| {
                id.attr("type")
                    .is_some_and(|t| fold(t).split(' ').any(|w| w == "life"))
            };
            if r.all("conceptID").any(of_life) {
                self.refuse(r, LIFE_ROLE);
                continue;
            }
            let Some(mut label) = self.concept(r, lang) else {
                continue;
            };
            role_tie = role_tie.or(label.labels.iter().find_map(|t| leading_tie(&t.value)));
            let role = role_of_label(&label, kind);
            // Our own word for the role is not the source's.
            if let Some(first) = label.labels.first()
                && first.lang.is_none()
                && first.value == role_word(role)
            {
                label.labels.remove(0);
            }
            let label = Some(label).filter(|l| !l.is_empty());
            if roles.iter().any(|(held, _)| *held == role) {
                self.refuse(r, SAME_ROLE);
            } else {
                roles.push((role, label));
            }
        }
        if roles.is_empty() {
            roles.push((default_role(kind), None));
        }

        let qualifiers: Vec<_> = e
            .all("attributionQualifierActor")
            .filter(|q| q.value().is_some())
            .collect();
        let label = match qualifiers.first() {
            Some(q) if q.elements().next().is_some() => self
                .concept(q, lang)
                .and_then(|c| c.labels.into_iter().next()),
            _ => self.pick(qualifiers.iter().copied(), lang),
        };
        let explicit = label.as_ref().map(|l| {
            // Some write the role there ("Print made by", "Published by").
            if tie(&l.value).is_none()
                && let Some(role) = vocab::exact("role", &l.value).map(role_of)
            {
                roles.truncate(1);
                roles[0].0 = role;
                return (Tie::default(), Some(l.clone()));
            }
            (tie(&l.value).unwrap_or(UNKNOWN), Some(l.clone()))
        });
        let shown = display.and_then(|d| {
            let (tie, words) = display_tie(&d.value, &agent)?;
            let text = Text::with_lang(words, d.lang.as_deref());
            Some((tie, Some(text)))
        });
        let named = agent
            .first_name()
            .and_then(|n| leading_tie(n).or_else(|| bracketed_tie(n)))
            .map(|t| (t, None));
        let evidence: Vec<_> = [explicit, shown, named, role_tie.map(|t| (t, None))]
            .into_iter()
            .flatten()
            .collect();
        let chosen = evidence
            .iter()
            .find(|(t, _)| !t.attribution.is_direct())
            .or(evidence.iter().find(|(t, _)| !t.certainty.is_stated()))
            .or(evidence.first())
            .cloned()
            .unwrap_or_default();
        let doubted = evidence
            .iter()
            .any(|(t, _)| t.certainty == Certainty::Uncertain);
        let certainty = match chosen.0.certainty {
            Certainty::Stated if doubted => Certainty::Uncertain,
            c => c,
        };
        let (attribution, certainty) = (chosen.0.attribution, certainty);
        // Our own word for the attribution is not the source's; the source's
        // follows it, if there was one.
        let ours = |l: &Text| {
            l.lang.is_none() && Some(l.value.as_str()) == qualifier_word(attribution, certainty)
        };
        if label.as_ref().is_some_and(ours) {
            let second = qualifiers.get(1).and_then(|q| self.text(q, lang));
            if let Some(q) = qualifiers.get(1) {
                self.unrefuse(q);
            }
            return self.with_extent(e, agent, roles, (attribution, second, certainty));
        }
        // When the display contradicts the qualifier, both words are kept.
        let attribution_label = match (chosen.1, label) {
            (Some(a), Some(b)) if a != b => Some(Text {
                value: format!("{} / {}", a.value, b.value),
                lang: a.lang,
            }),
            (a, b) => a.or(b),
        };
        self.with_extent(e, agent, roles, (attribution, attribution_label, certainty))
    }

    fn with_extent(
        &self,
        e: &Element,
        agent: Agent,
        roles: Vec<(Role, Option<Concept>)>,
        (attribution, attribution_label, certainty): (Attribution, Option<Text>, Certainty),
    ) -> Vec<Participation> {
        let extents: Vec<_> = e.all("extentActor").filter_map(|x| self.value(x)).collect();
        roles
            .into_iter()
            .map(|(role, role_label)| Participation {
                agent: agent.clone(),
                role,
                role_label,
                attribution,
                attribution_label: attribution_label.clone(),
                certainty,
                extent: Some(extents.join("; ")).filter(|x| !x.is_empty()),
            })
            .collect()
    }
}

/// "Rembrandt (zugeschrieben)", "Rembrandt (?)", "Rembrandt?".
fn bracketed_tie(name: &str) -> Option<Tie> {
    if name.trim_end().ends_with('?') {
        return tie("?");
    }
    let (_, rest) = name.split_once('(')?;
    let inside = rest.split(')').next()?;
    leading_tie(inside).or_else(|| {
        (inside.trim() == "?" || vocab::exact("qualifier", inside).is_some())
            .then(|| tie(inside))
            .flatten()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::parse;

    fn read(display: &str, qualifier: &str, name: &str, role: &str) -> Participation {
        let xml = format!(
            "<eventActor><displayActorInRole>{display}</displayActorInRole><actorInRole>\
             <actor type=\"person\"><nameActorSet><appellationValue>{name}</appellationValue>\
             </nameActorSet></actor><roleActor><term>{role}</term></roleActor>\
             <attributionQualifierActor>{qualifier}</attributionQualifierActor>\
             </actorInRole></eventActor>"
        );
        let e = parse(xml.as_bytes()).unwrap();
        Walk::default()
            .participations(&e, EventKind::Production, None)
            .remove(0)
    }

    #[test]
    fn only_a_plain_statement_makes_an_author() {
        use Attribution::*;
        for (display, qualifier, name, role, want) in [
            ("", "", "Dürer", "Maler", Direct),
            ("", "by", "Titian", "artist", Direct),
            ("", "gesichert", "Dürer", "Maler", Direct),
            (
                "",
                "nach schriftlicher Mitteilung",
                "Roche",
                "Bildhauer",
                Direct,
            ),
            ("Paul Klee, Maler", "", "Paul Klee", "Maler", Direct),
            ("", "", "Atelier Nadar", "photographer", Direct),
            ("nach Dürer", "gesichert", "Dürer", "Maler", After),
            ("", "follower of", "Varley", "Artist", FollowerOf),
            (
                "",
                "Formerly attributed to",
                "Constable",
                "Artist",
                FormerlyAttributedTo,
            ),
            ("", "attribué à", "Poussin", "peintre", AttributedTo),
            (
                "Poussin (attribué à)",
                "",
                "Poussin",
                "peintre",
                AttributedTo,
            ),
            ("", "", "Umkreis des Rembrandt", "Maler", CircleOf),
            ("", "", "Rembrandt (Werkstatt)", "Maler", WorkshopOf),
            ("", "", "Atelier de Rubens", "peintre", WorkshopOf),
            ("", "", "Rubens", "attributed to", AttributedTo),
            ("", "Kopie nach", "Rubens", "Maler", After),
            ("", "Print made by", "Schiavonetti", "Artist", Direct),
            ("nach Albrecht Dürer", "", "Dürer, Albrecht", "Maler", After),
        ] {
            let p = read(display, qualifier, name, role);
            let case = format!("{display}|{qualifier}|{name}|{role}");
            assert_eq!(p.attribution, want, "{case}");
            assert_eq!(p.is_maker(), want == Direct, "{case}");
        }
        for (display, qualifier, name) in [
            ("", "fraglich", "Rodin"),
            ("", "zz9", "Rodin"),
            ("Rodin?", "", "Rodin"),
            ("", "", "Rodin (?)"),
            ("vermutlich Rodin", "", "Rodin"),
        ] {
            let p = read(display, qualifier, name, "Bildhauer");
            assert_eq!(
                p.certainty,
                Certainty::Uncertain,
                "{display}|{qualifier}|{name}"
            );
            assert!(!p.is_maker());
        }
    }
}
