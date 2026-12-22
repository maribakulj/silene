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

/// The AAT concept of a term: the one its source gives, else the one the
/// table has for its exact label. Never a guess: a label of two concepts, or
/// of another language than its own, gives nothing.
pub fn align(facet: Facet, concept: &Concept) -> Option<Aligned> {
    let table = table();
    let given = concept.ids.iter().find_map(|i| i.strip_prefix(AAT));
    let id = given.or_else(|| {
        concept.labels.iter().find_map(|label| {
            let word = fold(&label.value);
            let lang = label.lang.as_deref().and_then(|l| l.split('-').next());
            let mut found = ["en", "fr", "de"]
                .into_iter()
                .filter(|l| lang.is_none_or(|own| own == *l))
                .filter_map(|l| table.words.get(&(facet, l, word.clone())));
            let first = (*found.next()?)?;
            found.all(|other| *other == Some(first)).then_some(first)
        })
    })?;
    Some(Aligned {
        iri: format!("{AAT}{id}"),
        label: table.labels.get(id).copied(),
    })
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
        };
        assert_eq!(align(Facet::Type, &given).unwrap().iri, given.ids[0]);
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
