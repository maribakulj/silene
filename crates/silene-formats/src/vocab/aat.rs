use super::fold;
use silene_model::Concept;
use std::{collections::HashMap, sync::OnceLock};

const AAT: &str = "http://vocab.getty.edu/aat/";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Facet {
    /// Kinds of objects.
    Type,
    Material,
    Technique,
    /// What is measured: a height, a weight.
    Dimension,
    Unit,
    /// By code or by name.
    Language,
}

/// A concept of the AAT.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Aligned {
    pub iri: String,
    /// The AAT's own preferred English label, when the table has the concept.
    pub label: Option<&'static str>,
}

#[derive(Default)]
struct Table {
    /// By facet, language and folded word; `None` where two concepts share it.
    words: HashMap<(Facet, &'static str, String), Option<&'static str>>,
    labels: HashMap<&'static str, &'static str>,
}

fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut out = Table::default();
        for line in include_str!("../../data/vocab/aat.tsv").lines() {
            let cells: Vec<&'static str> = line.split('\t').collect();
            let [facet, id, label, en, fr, de] = cells[..] else {
                continue;
            };
            let facet = match facet {
                "type" => Facet::Type,
                "material" => Facet::Material,
                "technique" => Facet::Technique,
                "dimension" => Facet::Dimension,
                "unit" => Facet::Unit,
                "language" => Facet::Language,
                _ => continue,
            };
            out.labels.insert(id, label);
            for (lang, words) in [("en", en), ("fr", fr), ("de", de)] {
                for word in words.split('|').filter(|w| !w.is_empty()) {
                    out.words
                        .entry((facet, lang, fold(word)))
                        .and_modify(|held| {
                            if *held != Some(id) {
                                *held = None;
                            }
                        })
                        .or_insert(Some(id));
                }
            }
        }
        out
    })
}

fn aligned(id: &str) -> Aligned {
    Aligned {
        iri: format!("{AAT}{id}"),
        label: table().labels.get(id).copied(),
    }
}

/// The AAT concept a term is known by: its source gives it, or the institution
/// validated it.
pub fn stated(concept: &Concept) -> Option<Aligned> {
    concept
        .known_as()
        .find_map(|i| i.strip_prefix(AAT))
        .map(aligned)
}

/// The AAT concept of a term: the one stated, else the one the table has for
/// its exact label. Never a guess: a label of two concepts, or of another
/// language than its own, gives nothing.
///
/// For a kind, a material or a technique, what the table says is a proposal: a
/// person decides before it is published.
pub fn align(facet: Facet, concept: &Concept) -> Option<Aligned> {
    if let Some(stated) = stated(concept) {
        return Some(stated);
    }
    let labels = concept.labels.iter();
    let id = labels
        .into_iter()
        .find_map(|l| lookup(facet, &l.value, l.lang.as_deref()))?;
    Some(aligned(id))
}

fn lookup(facet: Facet, word: &str, lang: Option<&str>) -> Option<&'static str> {
    let word = fold(word);
    let lang = lang.and_then(|l| l.split('-').next());
    let mut found = ["en", "fr", "de"]
        .into_iter()
        .filter(|l| lang.is_none_or(|own| own == *l))
        .filter_map(|l| table().words.get(&(facet, l, word.clone())));
    let first = (*found.next()?)?;
    found.all(|other| *other == Some(first)).then_some(first)
}

/// What joins the parts of a term that says several things.
const JOINTS: &[&str] = &[
    ", ", " / ", "/", " + ", " ; ", "; ", " & ", " sur ", " et ", " on ", " and ", " with ",
    " avec ", " auf ", " und ", " mit ",
];

/// The concepts of a term that says several things at once: "huile sur toile"
/// is oil paint and canvas. Nothing unless the table has every one of them.
pub fn parts(facet: Facet, concept: &Concept) -> Vec<Aligned> {
    let split = |label: &silene_model::Text| -> Option<Vec<&'static str>> {
        let mut said = label.value.to_lowercase();
        for joint in JOINTS {
            said = said.replace(joint, "\n");
        }
        let mut ids = Vec::new();
        for word in said.lines().map(str::trim) {
            let id = lookup(facet, word, label.lang.as_deref())?;
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        (ids.len() > 1).then_some(ids)
    };
    let found = concept.labels.iter().find_map(split);
    found.into_iter().flatten().map(aligned).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use silene_model::Text;

    #[test]
    fn aligns_exact_labels_only() {
        let of = |facet, label: &str, lang| {
            let concept = Concept {
                labels: vec![Text::with_lang(label, lang)],
                ids: Vec::new(),
                ..Concept::default()
            };
            align(facet, &concept).map(|a| a.iri)
        };
        let bronze = Some(format!("{AAT}300010957"));
        assert_eq!(of(Facet::Material, "Bronze", None), bronze);
        assert_eq!(of(Facet::Material, "bronze", Some("fr")), bronze);
        assert_eq!(of(Facet::Material, "bronze doré", Some("fr")), None);
        // Gold in French, nothing in English.
        assert!(of(Facet::Material, "or", Some("fr")).is_some());
        assert_eq!(of(Facet::Material, "or", Some("en")), None);
        // Without its language, "d" is a depth or a diameter.
        assert_eq!(of(Facet::Dimension, "d", None), None);
        assert_eq!(of(Facet::Unit, "cm", None), Some(format!("{AAT}300379098")));
        let given = Concept {
            labels: vec!["whatever".into()],
            ids: vec![format!("{AAT}300015050")],
            ..Concept::default()
        };
        assert_eq!(align(Facet::Type, &given).unwrap().iri, given.ids[0]);
    }

    #[test]
    fn a_term_of_several_things_has_all_its_parts_or_none() {
        let of = |label: &str, lang| {
            let concept = Concept {
                labels: vec![Text::with_lang(label, lang)],
                ..Concept::default()
            };
            let parts = parts(Facet::Material, &concept);
            let labels = parts.iter().map(|a| a.label.unwrap_or("?"));
            labels.collect::<Vec<_>>().join(" + ")
        };
        let oil = "oil paint (paint) + canvas (textile material)";
        assert_eq!(of("Huile sur toile", None), oil);
        assert_eq!(of("huile sur toile", Some("fr-FR")), oil);
        assert_eq!(of("Öl auf Leinwand", Some("de")), oil);
        assert_eq!(of("Huile sur contreplaqué marin", None), "");
        assert_eq!(of("Huile", None), "");
        assert_eq!(of("huile, huile", None), "");
    }

    #[test]
    fn the_table_is_well_formed() {
        let mut count = 0;
        for line in include_str!("../../data/vocab/aat.tsv").lines() {
            if line.starts_with('#') {
                continue;
            }
            let cells: Vec<_> = line.split('\t').collect();
            assert_eq!(cells.len(), 6, "{line}");
            assert!(cells[1].starts_with("300") && cells[1].len() == 9, "{line}");
            count += 1;
        }
        assert!(count > 300, "{count}");
    }
}
