//! What single values say, for the suggestions and for the records alike.

use crate::text::{fold, number};
use silene_model::{Attribution, Certainty};

const QUALIFIERS: &[(Attribution, &[&str])] = &[
    (
        Attribution::FormerlyAttributedTo,
        &[
            "ancienne attribution",
            "ancienne attribution a",
            "anciennement attribue a",
            "autrefois attribue a",
            "formerly attributed to",
            "ehemals zugeschrieben",
            "fruher zugeschrieben",
            "antigua atribucion",
        ],
    ),
    (
        Attribution::AttributedTo,
        &[
            "attribue a",
            "attribuee a",
            "attribue",
            "attribution",
            "attribution a",
            "attr. a",
            "attributed to",
            "attributed",
            "attrib. to",
            "attr. to",
            "zugeschrieben",
            "zugeschrieben an",
            "atribuido a",
            "atribuido",
            "attribuito a",
            "attribuito",
            "toegeschreven aan",
        ],
    ),
    (
        Attribution::WorkshopOf,
        &[
            "atelier de",
            "atelier",
            "workshop of",
            "workshop",
            "studio of",
            "werkstatt von",
            "werkstatt",
            "taller de",
            "bottega di",
            "atelier van",
        ],
    ),
    (
        Attribution::CircleOf,
        &[
            "cercle de",
            "entourage de",
            "entourage",
            "circle of",
            "umkreis von",
            "umkreis",
            "circulo de",
            "cerchia di",
            "kring van",
        ],
    ),
    (
        Attribution::FollowerOf,
        &[
            "suiveur de",
            "suiveur",
            "eleve de",
            "follower of",
            "pupil of",
            "nachfolger von",
            "nachfolger",
            "seguidor de",
            "seguace di",
            "navolger van",
        ],
    ),
    (
        Attribution::MannerOf,
        &[
            "maniere de",
            "a la maniere de",
            "dans le gout de",
            "genre de",
            "genre",
            "manner of",
            "in the manner of",
            "style of",
            "in the style of",
            "in der art von",
            "a la manera de",
            "maniera di",
            "in de stijl van",
        ],
    ),
    (
        Attribution::After,
        &[
            "d'apres",
            "apres",
            "copie d'apres",
            "copie de",
            "gravure d'apres",
            "after",
            "copy after",
            "copy of",
            "nach",
            "kopie nach",
            "segun",
            "copia de",
            "copia da",
            "naar",
        ],
    ),
];

/// Words that add no reserve to an author's name.
const PLAIN: &[&str] = &[
    "auteur", "artist", "artiste", "signe", "signed", "maker", "author", "certain",
];

/// How a qualifier ties a name to a work. One that is not known here leaves a
/// doubt rather than an author.
pub(super) fn attribution(text: &str) -> (Attribution, Certainty) {
    let text = fold(text);
    let text = text.trim_matches(['(', ')', '[', ']', ' ', ':']);
    if PLAIN.contains(&text) {
        return (Attribution::Direct, Certainty::Stated);
    }
    match known(text) {
        Some(kind) => (kind, Certainty::Stated),
        None => (Attribution::Direct, Certainty::Uncertain),
    }
}

/// The same, for words that may be a role: `None` when they hold no reserve.
pub(crate) fn reserve(text: &str) -> Option<(Attribution, Certainty)> {
    let folded = fold(text);
    match folded.trim_matches(['(', ')', ' ']) {
        "?" | "incertain" => Some((Attribution::Direct, Certainty::Uncertain)),
        text => known(text).map(|kind| (kind, Certainty::Stated)),
    }
}

fn known(folded: &str) -> Option<Attribution> {
    let mut all = QUALIFIERS.iter();
    all.find(|(_, words)| words.contains(&folded))
        .map(|(kind, _)| *kind)
}

/// "Attribué à Guido Reni", "RENI, Guido (d'après)", "Reni ?": the name, and
/// what stands with it.
pub(crate) fn qualified(name: &str) -> (String, Option<(Attribution, Certainty, String)>) {
    let words: Vec<&str> = name.split_whitespace().collect();
    // "Atelier Nadar" is a name: one word alone must leave no doubt.
    for n in (1..=4.min(words.len().saturating_sub(1))).rev() {
        let label = words[..n].join(" ");
        let folded = fold(&label);
        let sure = n > 1 || matches!(folded.as_str(), "d'apres" | "after" | "nach");
        if let Some(kind) = known(&folded).filter(|_| sure) {
            return (words[n..].join(" "), Some((kind, Certainty::Stated, label)));
        }
    }
    let name = words.join(" ");
    if let Some((before, inside)) = name.strip_suffix(')').and_then(|n| n.rsplit_once('(')) {
        let folded = fold(inside);
        let uncertain = matches!(
            folded.as_str(),
            "?" | "incertain" | "uncertain" | "fraglich"
        );
        let found = match uncertain {
            true => Some((Attribution::Direct, Certainty::Uncertain)),
            false => known(&folded).map(|kind| (kind, Certainty::Stated)),
        };
        if let Some((kind, certainty)) = found {
            return (
                before.trim().to_owned(),
                Some((kind, certainty, inside.trim().to_owned())),
            );
        }
    }
    if let Some(before) = name.strip_suffix('?') {
        return (
            before.trim().to_owned(),
            Some((Attribution::Direct, Certainty::Uncertain, "?".to_owned())),
        );
    }
    (name, None)
}

const UNITS: &[&str] = &[
    "mm", "cm", "dm", "m", "km", "in", "ft", "mg", "g", "kg", "px",
];

pub(super) fn unit(word: &str) -> Option<&'static str> {
    let word = word.trim_matches(['(', ')', '.']);
    UNITS.iter().find(|u| **u == word).copied()
}

/// "31,5" and "31.5 cm". Several figures are not one measure.
pub(super) fn measure(text: &str) -> Option<(f64, Option<&'static str>)> {
    let text = text.trim();
    let end = text
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | ',')))
        .unwrap_or(text.len());
    let (figure, rest) = text.split_at(end);
    let rest = rest.trim();
    let unit = match rest {
        "" => None,
        word => Some(unit(&word.to_lowercase())?),
    };
    Some((number(figure)?, unit))
}

/// A date without what software adds to it: "12e siècle : entre", "1797.0".
pub(super) fn bare_date(text: &str) -> &str {
    let bare = text.trim_end_matches(" et").trim_end_matches(" entre");
    let bare = bare.trim_end_matches([':', ' ']);
    bare.strip_suffix(".0").unwrap_or(bare)
}

/// A coordinate, in decimal degrees.
pub(super) fn degrees(text: &str) -> Option<f64> {
    let value: f64 = text.trim().replace(',', ".").parse().ok()?;
    value.is_finite().then_some(value)
}

pub(super) fn is_email(text: &str) -> bool {
    text.split([' ', ',', ';', '<', '>', '(', ')', '\n'])
        .any(|word| {
            word.split_once('@').is_some_and(|(name, host)| {
                !name.is_empty() && host.contains('.') && host.len() > 3
            })
        })
}

/// "+33 1 23 45 67 89", "01 23 45 67 89", "01.23.45.67.89".
pub(super) fn is_phone(text: &str) -> bool {
    let text = text.trim();
    let digits = text.bytes().filter(u8::is_ascii_digit).count();
    let shape = text
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '+' | ' ' | '.' | '-' | '(' | ')' | '/'));
    let pairs = text.split([' ', '.', '-']).filter(|p| !p.is_empty());
    shape
        && (9..=15).contains(&digits)
        && (text.starts_with('+') || (text.starts_with('0') && pairs.count() >= 5))
}

/// "12 700,00 €", "$1,200", "500,00 FRF".
pub(super) fn is_money(text: &str) -> bool {
    let sign: String = text
        .chars()
        .filter(|c| !(c.is_ascii_digit() || c.is_whitespace() || matches!(c, '.' | ',' | '\'')))
        .collect();
    text.bytes().any(|b| b.is_ascii_digit())
        && matches!(
            fold(&sign).as_str(),
            "€" | "$"
                | "£"
                | "¥"
                | "eur"
                | "euro"
                | "euros"
                | "usd"
                | "us$"
                | "gbp"
                | "chf"
                | "frf"
                | "ff"
                | "francs"
                | "dm"
                | "dem"
                | "nlg"
                | "itl"
                | "esp"
                | "pesetas"
        )
}

const PICTURES: [&str; 9] = [
    ".jpg", ".jpeg", ".png", ".tif", ".tiff", ".webp", ".gif", ".jp2", ".heic",
];

pub(super) fn is_picture_name(text: &str) -> bool {
    let name = text
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .to_lowercase();
    PICTURES.iter().any(|end| name.ends_with(end))
}

/// The address of a licence, when its name gives its version.
pub(super) fn licence(text: &str) -> Option<String> {
    if crate::ids::is_web(text.trim()) {
        return Some(text.trim().to_owned());
    }
    let words = fold(text).replace(['-', '_', '(', ')', ',', ';'], " ");
    let words: Vec<&str> = words.split_whitespace().collect();
    if words.contains(&"cc0") {
        return Some("https://creativecommons.org/publicdomain/zero/1.0/".to_owned());
    }
    let from = words.iter().position(|w| *w == "cc")? + 1;
    let kind: Vec<&str> = words[from..]
        .iter()
        .copied()
        .take_while(|w| matches!(*w, "by" | "sa" | "nc" | "nd"))
        .collect();
    let version = words.get(from + kind.len())?;
    let known = matches!(kind.as_slice(), ["by"] | ["by", "sa" | "nc" | "nd"])
        || matches!(kind.as_slice(), ["by", "nc", "sa" | "nd"]);
    (known && matches!(*version, "1.0" | "2.0" | "2.5" | "3.0" | "4.0")).then(|| {
        format!(
            "https://creativecommons.org/licenses/{}/{version}/",
            kind.join("-")
        )
    })
}

/// What a value says of who may see its row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Answer {
    Yes,
    No,
    /// "published", "online": it speaks of nothing else.
    Shown,
    Hidden,
    /// "public", "private": it may be said of an owner, or of a place.
    Open,
    Closed,
}

const ANSWERS: &[(Answer, &[&str])] = &[
    (
        Answer::Yes,
        &[
            "1", "x", "y", "o", "j", "yes", "oui", "ja", "si", "sim", "true", "vrai", "wahr",
        ],
    ),
    (
        Answer::No,
        &[
            "0", "n", "no", "non", "nein", "nee", "nao", "false", "faux", "falsch", "falso",
        ],
    ),
    (
        Answer::Shown,
        &[
            "published",
            "publish",
            "publie",
            "publiee",
            "publiable",
            "online",
            "on line",
            "en ligne",
            "visible",
            "diffusable",
            "veroffentlicht",
            "sichtbar",
            "publicado",
            "publicada",
            "en linea",
            "pubblicato",
            "pubblicata",
            "gepubliceerd",
        ],
    ),
    (
        Answer::Hidden,
        &[
            "unpublished",
            "not published",
            "draft",
            "offline",
            "off line",
            "hidden",
            "not visible",
            "brouillon",
            "non publie",
            "non publiee",
            "pas publie",
            "a publier",
            "ne pas publier",
            "non publiable",
            "hors ligne",
            "masque",
            "cache",
            "non visible",
            "non diffusable",
            "entwurf",
            "unveroffentlicht",
            "nicht veroffentlicht",
            "nicht sichtbar",
            "borrador",
            "no publicado",
            "bozza",
            "non pubblicato",
            "niet gepubliceerd",
        ],
    ),
    (
        Answer::Open,
        &[
            "public",
            "publique",
            "offentlich",
            "publico",
            "publica",
            "pubblico",
            "openbaar",
        ],
    ),
    (
        Answer::Closed,
        &[
            "private",
            "prive",
            "privee",
            "privat",
            "privado",
            "privato",
            "interne",
            "internal",
            "intern",
            "interno",
            "non public",
            "not public",
            "nicht offentlich",
            "no publico",
            "restricted",
            "restreint",
            "confidentiel",
            "confidential",
        ],
    ),
];

pub(super) fn answer(value: &str) -> Option<Answer> {
    let folded = fold(value);
    let mut kinds = ANSWERS.iter();
    let found = kinds.find(|(_, words)| words.contains(&folded.as_str()));
    found.map(|(answer, _)| *answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reserve_never_leaves_a_plain_author() {
        for (given, name, kind, certainty) in [
            (
                "Attribué à RENI, Guido",
                "RENI, Guido",
                Attribution::AttributedTo,
                Certainty::Stated,
            ),
            (
                "RENI, Guido (d'après)",
                "RENI, Guido",
                Attribution::After,
                Certainty::Stated,
            ),
            (
                "D’après Poussin",
                "Poussin",
                Attribution::After,
                Certainty::Stated,
            ),
            (
                "Workshop of Rubens",
                "Rubens",
                Attribution::WorkshopOf,
                Certainty::Stated,
            ),
            ("Reni ?", "Reni", Attribution::Direct, Certainty::Uncertain),
            (
                "Dupont (?)",
                "Dupont",
                Attribution::Direct,
                Certainty::Uncertain,
            ),
        ] {
            let (got, reserve) = qualified(given);
            assert_eq!(got, name);
            let (k, c, _) = reserve.expect(given);
            assert_eq!((k, c), (kind, certainty), "{given}");
        }
        for plain in [
            "Nadar",
            "Atelier Nadar",
            "Leonardo da Vinci",
            "Dupont, Jean (1801-1870)",
        ] {
            assert_eq!(qualified(plain), (plain.to_owned(), None));
        }
        assert_eq!(attribution("précision inconnue").1, Certainty::Uncertain);
    }

    #[test]
    fn shapes() {
        assert_eq!(measure("31,5"), Some((31.5, None)));
        assert_eq!(measure("12.5 cm"), Some((12.5, Some("cm"))));
        for many in ["3,9-4,8", "1,6 (anneau)", "12 x 9 cm", "", ","] {
            assert_eq!(measure(many), None, "{many}");
        }
        assert!(is_money("12 700,00 €") && is_money("$1,200") && !is_money("1885"));
        assert!(is_phone("+33 1 23 45 67 89") && is_phone("01.23.45.67.89"));
        assert!(!is_phone("0306406152") && !is_phone("1914-1918") && !is_phone("2000.391.70"));
        assert!(is_email("Mme X <x@example.org>") && !is_email("@home"));
        assert_eq!(
            licence("Librement réutilisable (CC-BY-4.0)").as_deref(),
            Some("https://creativecommons.org/licenses/by/4.0/")
        );
        assert_eq!(licence("CC BY"), None);
    }
}
