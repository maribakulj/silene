//! Language codes and names, from the Library of Congress list of ISO 639-2.

use silene_model::Text;
use std::{collections::HashMap, sync::LazyLock};

struct Tables {
    /// Any code of ISO 639-1 or 639-2, to the BCP 47 one.
    codes: HashMap<&'static str, &'static str>,
    /// English and French names, folded.
    names: HashMap<String, &'static str>,
    /// BCP 47 to the bibliographic code MARC and EAD use.
    bibliographic: HashMap<&'static str, &'static str>,
}

static TABLES: LazyLock<Tables> = LazyLock::new(|| {
    let mut t = Tables {
        codes: HashMap::new(),
        names: HashMap::new(),
        bibliographic: HashMap::new(),
    };
    for line in include_str!("../data/iso639-2.txt").lines() {
        let line = line.trim_start_matches('\u{feff}');
        let [b, term, two, en, fr] = line.split('|').collect::<Vec<_>>()[..] else {
            continue;
        };
        // Not languages, or not one language.
        if b.len() != 3 || matches!(b, "und" | "zxx" | "mis") {
            continue;
        }
        let tag = [two, term, b]
            .into_iter()
            .find(|c| !c.is_empty())
            .unwrap_or(b);
        for code in [b, term, two] {
            if !code.is_empty() {
                t.codes.insert(code, tag);
            }
        }
        t.bibliographic.insert(tag, b);
        for name in en.split(';').chain(fr.split(';')) {
            t.names.entry(name.trim().to_lowercase()).or_insert(tag);
        }
    }
    // Codes withdrawn from ISO 639 and still found in catalogues.
    for (old, tag) in [("scr", "hr"), ("scc", "sr"), ("mol", "ro"), ("esp", "eo")] {
        t.codes.insert(old, tag);
    }
    for (name, tag) in [
        ("deutsch", "de"),
        ("español", "es"),
        ("castellano", "es"),
        ("italiano", "it"),
        ("nederlands", "nl"),
        ("português", "pt"),
        ("grec ancien", "grc"),
        ("ancient greek", "grc"),
        ("espagnol", "es"),
        ("spanish", "es"),
        ("néerlandais", "nl"),
        ("dutch", "nl"),
        ("arabe", "ar"),
    ] {
        t.names.insert(name.to_owned(), tag);
    }
    t
});

/// The language of a text, when it has the form `xml:lang` and RDF ask for:
/// letters first, then letters and digits, in pieces of eight at most.
pub(crate) fn tag(text: &Text) -> Option<&str> {
    let tag = text.lang.as_deref()?;
    let mut parts = tag.split('-');
    let first = parts.next()?;
    let sound = (2..=8).contains(&first.len())
        && first.bytes().all(|b| b.is_ascii_alphabetic())
        && parts
            .all(|p| (1..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()));
    sound.then_some(tag)
}

/// The BCP 47 code of an ISO 639 code, or of a language's name in French,
/// English or itself. `None` for what is none of these.
pub fn bcp47(text: &str) -> Option<String> {
    let text = text.trim().to_lowercase();
    let head = text.split(['-', '_']).next().unwrap_or_default();
    if let Some(tag) = TABLES.codes.get(text.as_str()) {
        return Some((*tag).to_owned());
    }
    if let Some(tag) = TABLES.names.get(text.as_str()) {
        return Some((*tag).to_owned());
    }
    // "fr-FR", "zh-Hant": a known language and short subtags.
    let rest = text.get(head.len() + 1..)?;
    let subtags = rest
        .split(['-', '_'])
        .all(|s| (2..=8).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric()));
    (head.len() <= 3 && subtags)
        .then(|| TABLES.codes.get(head))
        .flatten()
        .map(|tag| (*tag).to_owned())
}

/// The ISO 639-2 bibliographic code of a BCP 47 one ("fr" gives "fre").
pub fn iso639_2b(tag: &str) -> Option<&'static str> {
    let head = tag.split('-').next().unwrap_or_default();
    TABLES
        .bibliographic
        .get(head)
        .copied()
        .filter(|code| *code != "mul" || tag == "mul")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_and_names() {
        for (given, want) in [
            ("fre", "fr"),
            ("fra", "fr"),
            ("FR", "fr"),
            ("fr-FR", "fr"),
            ("ger", "de"),
            ("grc", "grc"),
            ("mul", "mul"),
            ("Français", "fr"),
            ("anglais", "en"),
            ("English", "en"),
            ("Deutsch", "de"),
            ("latin", "la"),
        ] {
            assert_eq!(bcp47(given).as_deref(), Some(want), "{given}");
        }
        for none in ["", "und", "zxx", "xyz", "   ", "|||", "texte", "é-é"] {
            assert_eq!(bcp47(none), None, "{none}");
        }
        assert_eq!(iso639_2b("fr"), Some("fre"));
        assert_eq!(iso639_2b("grc"), Some("grc"));
        assert_eq!(iso639_2b("xx"), None);
    }
}
