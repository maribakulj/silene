//! How words are compared: without case, accents or ligatures. The index, the
//! filters and the visitor's words all go through here, so they agree.

use crate::plural::singular;
use std::ops::Range;
use unicode_normalization::{UnicodeNormalization, char::canonical_combining_class};

const MAX_TERMS: usize = 32;
/// French elisions: "l'estampe" is a search for "estampe".
const ELISIONS: [&str; 14] = [
    "l", "d", "j", "m", "n", "s", "t", "c", "qu", "jusqu", "lorsqu", "puisqu", "quoiqu", "presqu",
];

pub(crate) struct Word {
    pub folded: String,
    /// Where it stands in the original text.
    pub at: Range<usize>,
}

/// Scripts written without spaces: each character is a word of its own, and a
/// run of them is searched as a phrase.
fn stands_alone(c: char) -> bool {
    matches!(u32::from(c),
        0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x3FFFF)
}

fn fold_char(c: char, out: &mut String) {
    if c.is_ascii() {
        out.push(c.to_ascii_lowercase());
        return;
    }
    for l in c.to_lowercase() {
        match l {
            'ß' => out.push_str("ss"),
            'œ' => out.push_str("oe"),
            'æ' => out.push_str("ae"),
            'ø' => out.push('o'),
            'ł' => out.push('l'),
            'đ' | 'ð' => out.push('d'),
            'þ' => out.push_str("th"),
            'ı' => out.push('i'),
            'ς' => out.push('σ'),
            _ => out.extend(std::iter::once(l).nfkd().filter(|d| {
                // Accents go; the signs of Indic and Japanese writing, which
                // make another letter, stay.
                match canonical_combining_class(*d) {
                    0 => d.is_alphanumeric() || unicode_normalization::char::is_combining_mark(*d),
                    7..=9 => true,
                    _ => false,
                }
            })),
        }
    }
}

pub(crate) fn words(text: &str) -> Vec<Word> {
    let mut out: Vec<Word> = Vec::new();
    let mut open = false;
    for (at, c) in text.char_indices() {
        let mark = !c.is_ascii() && unicode_normalization::char::is_combining_mark(c);
        if !(c.is_alphanumeric() || (mark && open)) {
            open = false;
            continue;
        }
        let end = at + c.len_utf8();
        let alone = stands_alone(c) && !mark;
        match out.last_mut() {
            Some(word) if open && !alone => {
                fold_char(c, &mut word.folded);
                word.at.end = end;
            }
            _ => {
                let mut folded = String::new();
                fold_char(c, &mut folded);
                out.push(Word {
                    folded,
                    at: at..end,
                });
            }
        }
        open = !alone;
    }
    out.retain(|w| !w.folded.is_empty());
    out
}

/// The words of `text`, folded, separated by one space: what labels are
/// compared by. Two labels that differ only by case, accents or punctuation
/// are the same one.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in words(text) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&word.folded);
    }
    out
}

/// The visitor's words as full-text phrases: all must match. What is written
/// in one piece ("1987.12.3", "Saint-Denis") must be found in one piece.
fn phrases(input: &str) -> Vec<Vec<String>> {
    let mut found = words(input);
    found.truncate(MAX_TERMS);
    let gap = |a: &Word, b: &Word| input.get(a.at.end..b.at.start).unwrap_or(" ").to_owned();
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut joined = false;
    for (i, word) in found.iter().enumerate() {
        let next = found.get(i + 1).map(|n| gap(word, n));
        let elided = matches!(next.as_deref(), Some("'" | "’"))
            && !joined
            && ELISIONS.contains(&word.folded.as_str());
        if !elided {
            match out.last_mut() {
                Some(phrase) if joined => phrase.push(word.folded.clone()),
                _ => out.push(vec![word.folded.clone()]),
            }
        }
        joined = !elided
            && matches!(
                next.as_deref(),
                Some("" | "'" | "’" | "-" | "‑" | "." | "/" | "_" | ":")
            );
    }
    out
}

/// What a visitor's words ask of the index: quoted words only, so nothing
/// typed is an operator.
#[derive(Debug, PartialEq)]
pub(crate) struct Wanted {
    /// The words as they are typed.
    pub exact: String,
    /// The words or their other number: `exact`, and more.
    pub either: String,
}

/// `None` when there is no word.
pub(crate) fn wanted(input: &str, title_only: bool) -> Option<Wanted> {
    let (as_typed, both) = match title_only {
        true => ("title", "title title_one"),
        false => ("title body", "title body title_one body_one"),
    };
    let (mut exact, mut either) = (Vec::new(), Vec::new());
    for phrase in phrases(input) {
        let words = format!("{{{as_typed}}} : \"{}\"", phrase.join(" "));
        either.push(match &phrase[..] {
            [word] => format!("{{{both}}} : \"{}\"", one(word)),
            // The words of a phrase follow each other only as written.
            _ => words.clone(),
        });
        exact.push(words);
    }
    (!exact.is_empty()).then(|| Wanted {
        exact: exact.join(" AND "),
        either: either.join(" AND "),
    })
}

/// The word that stands for `word` and its plural.
fn one(word: &str) -> String {
    singular(word).unwrap_or_else(|| word.to_owned())
}

/// The same with the last word unfinished, for suggestions.
pub(crate) fn prefix_expression(input: &str) -> Option<String> {
    let found = words(input);
    let parts: Vec<String> = found
        .iter()
        .take(MAX_TERMS)
        .enumerate()
        .map(|(i, w)| {
            let star = if i + 1 == found.len() { "*" } else { "" };
            format!("\"{}\"{star}", w.folded)
        })
        .collect();
    (!parts.is_empty()).then(|| parts.join(" AND "))
}

/// The passage of `text` around the first of the visitor's words, and where
/// they stand in it.
pub(crate) fn passage(text: &str, input: &str) -> Option<(String, Vec<Range<usize>>)> {
    const BEFORE: usize = 80;
    const LENGTH: usize = 260;
    let wanted: Vec<String> = phrases(input).iter().flatten().map(|w| one(w)).collect();
    let found = words(text);
    let hits: Vec<&Word> = found
        .iter()
        .filter(|w| wanted.contains(&one(&w.folded)))
        .collect();
    let first = hits.first()?.at.start;
    // Cut between words, on both sides.
    let start = if first <= BEFORE {
        0
    } else {
        found
            .iter()
            .map(|w| w.at.start)
            .find(|s| *s + BEFORE >= first)
            .unwrap_or(first)
    };
    let end = if text.len() <= start + LENGTH {
        text.len()
    } else {
        found
            .iter()
            .map(|w| w.at.end)
            .take_while(|e| *e <= start + LENGTH)
            .last()
            .filter(|e| *e > first)
            .unwrap_or(hits.first()?.at.end)
    };
    let marks = hits
        .iter()
        .filter(|w| w.at.end <= end)
        .map(|w| w.at.start - start..w.at.end - start)
        .collect();
    Some((text.get(start..end)?.to_owned(), marks))
}

/// Lower-case ASCII words joined by hyphens: a stable name for a URL.
pub(crate) fn slug(text: &str, max: usize) -> String {
    let mut out = String::new();
    for c in fold(text).chars() {
        if out.len() >= max {
            break;
        }
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.truncate(out.trim_end_matches('-').len());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folding_ignores_case_accents_and_ligatures() {
        assert_eq!(
            fold("  Œuvre d’Élisabeth VIGÉE-Le Brun "),
            "oeuvre d elisabeth vigee le brun"
        );
        assert_eq!(fold("STRASSE"), fold("Straße"));
        assert_eq!(fold("e\u{301}tude"), "etude");
        assert_eq!(fold("ΟΔΟΣ"), fold("οδος"));
        assert_eq!(fold("हिन्दी"), "हिन्दी");
        assert_eq!(fold("富士山"), "富 士 山");
        assert_eq!(fold("?!"), "");
    }

    #[test]
    fn a_visitor_types_no_operator() {
        let e = |s: &str| {
            let exact = wanted(s, true).map(|w| w.exact).unwrap_or_default();
            exact.replace("{title} : ", "")
        };
        assert_eq!(
            e("chat OR \"chien\" NEAR(x) title:y*"),
            r#""chat" AND "or" AND "chien" AND "near" AND "x" AND "title y""#
        );
        assert_eq!(
            e("l'estampe d’Hokusai, inv. 1987.12.3"),
            r#""estampe" AND "hokusai" AND "inv" AND "1987 12 3""#
        );
        assert_eq!(e("aujourd'hui"), r#""aujourd hui""#);
        assert_eq!(wanted(" -- ", false), None);
    }

    #[test]
    fn passages_stay_on_character_borders() {
        let text = format!(
            "{} Étude de nu à l’atelier {}",
            "é ".repeat(90),
            "à ".repeat(200)
        );
        let (shown, marks) = passage(&text, "etude atelier").expect("found");
        assert_eq!(marks.len(), 2);
        assert_eq!(&shown[marks[0].clone()], "Étude");
        assert_eq!(&shown[marks[1].clone()], "atelier");
        assert!(shown.len() < 300);
    }
}
