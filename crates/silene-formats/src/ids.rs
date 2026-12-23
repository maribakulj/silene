//! Identifiers that can be recognised without a guess.

use silene_model::{Identifier, IdentifierKind};

/// An ISBN whose check digit holds, without hyphens.
pub fn isbn(text: &str) -> Option<String> {
    let text = text.trim();
    let text = text
        .strip_prefix("urn:isbn:")
        .or_else(|| text.strip_prefix("URN:ISBN:"))
        .or_else(|| text.strip_prefix("ISBN"))
        .unwrap_or(text)
        .trim_start_matches([':', ' ']);
    // "0801486394 (pbk.) :"
    let text = text.split_once('(').map_or(text, |(number, _)| number);
    let text = text.trim_end_matches([':', ' ']);
    let digits: String = text
        .chars()
        .filter(|c| !matches!(c, '-' | ' ' | '\u{2010}'..='\u{2013}'))
        .collect::<String>()
        .to_uppercase();
    let bytes = digits.as_bytes();
    let value = |b: &u8| match b {
        b'0'..=b'9' => Some(u32::from(b - b'0')),
        _ => None,
    };
    let sum = match bytes {
        [head @ .., last] if bytes.len() == 10 => {
            let mut sum = 0;
            for (i, b) in head.iter().enumerate() {
                sum += value(b)? * (10 - i as u32);
            }
            let last = if *last == b'X' { 10 } else { value(last)? };
            (sum + last) % 11
        }
        _ if bytes.len() == 13 && (digits.starts_with("978") || digits.starts_with("979")) => {
            let mut sum = 0;
            for (i, b) in bytes.iter().enumerate() {
                sum += value(b)? * if i % 2 == 0 { 1 } else { 3 };
            }
            sum % 10
        }
        _ => return None,
    };
    (sum == 0).then_some(digits)
}

/// An ISSN whose check digit holds, as `1234-567X`.
pub fn issn(text: &str) -> Option<String> {
    let text = text.trim();
    let text = text
        .strip_prefix("urn:issn:")
        .or_else(|| text.strip_prefix("ISSN"))
        .unwrap_or(text)
        .trim_start_matches([':', ' ']);
    let (a, b) = match text.split_once('-') {
        Some(parts) => parts,
        None if text.len() == 8 && text.is_ascii() => text.split_at(4),
        None => return None,
    };
    if a.len() != 4 || b.len() != 4 || !a.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut sum = 0;
    for (i, c) in a.bytes().chain(b.bytes()).enumerate() {
        let v = match c {
            b'0'..=b'9' => u32::from(c - b'0'),
            b'X' | b'x' if i == 7 => 10,
            _ => return None,
        };
        sum += v * (8 - i as u32);
    }
    (sum % 11 == 0).then(|| format!("{a}-{}", b.to_uppercase()))
}

/// The ARK inside an address or a value ("ark:/12148/cb…").
pub fn ark(text: &str) -> Option<&str> {
    let start = text.find("ark:/")?;
    let ark = text[start..]
        .split(|c: char| c.is_whitespace() || matches!(c, '?' | '#' | '"' | '<' | '>'))
        .next()?;
    let (naan, name) = ark["ark:/".len()..].split_once('/')?;
    (naan.len() == 5 && naan.bytes().all(|b| b.is_ascii_digit()) && !name.is_empty()).then_some(ark)
}

/// A DOI, without the resolver's address.
pub fn doi(text: &str) -> Option<&str> {
    let text = text.trim();
    let rest = [
        "https://doi.org/",
        "http://doi.org/",
        "https://dx.doi.org/",
        "http://dx.doi.org/",
        "info:doi/",
        "doi:",
        "DOI:",
        "DOI ",
    ]
    .iter()
    .find_map(|p| text.strip_prefix(p))
    .unwrap_or(text)
    .trim();
    let (prefix, name) = rest.strip_prefix("10.")?.split_once('/')?;
    (prefix.len() >= 4
        && prefix.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        && !name.is_empty()
        && !rest.contains(char::is_whitespace))
    .then_some(rest)
}

pub fn is_web(text: &str) -> bool {
    let rest = text
        .strip_prefix("https://")
        .or_else(|| text.strip_prefix("http://"));
    rest.is_some_and(|r| r.len() > 3 && !r.contains(char::is_whitespace) && r.contains('.'))
}

/// The value with the kind its own form proves, `otherwise` if it proves none.
pub fn identify(value: &str, otherwise: IdentifierKind) -> Identifier {
    let value = value.trim();
    let (value, kind) = if let Some(v) = isbn(value) {
        (v, IdentifierKind::Isbn)
    } else if let Some(v) = value.contains('-').then(|| issn(value)).flatten() {
        (v, IdentifierKind::Issn)
    } else if let Some(v) = ark(value) {
        (v.to_owned(), IdentifierKind::Ark)
    } else if let Some(v) = doi(value) {
        (v.to_owned(), IdentifierKind::Doi)
    } else {
        (value.to_owned(), otherwise)
    };
    Identifier {
        value,
        kind,
        source: None,
    }
}

/// As [`identify`], for the numbers an institution gives itself: one in eleven
/// passes for an ISBN or an ISSN, which must then be said or of 13 figures.
pub fn told(value: &str, otherwise: IdentifierKind) -> Identifier {
    let id = identify(value, otherwise);
    let upper = value.to_ascii_uppercase();
    let said = match id.kind {
        IdentifierKind::Isbn => id.value.len() == 13 || upper.contains("ISBN"),
        IdentifierKind::Issn => upper.contains("ISSN"),
        _ => true,
    };
    match said {
        true => id,
        false => Identifier {
            value: value.trim().to_owned(),
            kind: otherwise,
            source: None,
        },
    }
}

/// The address of an authority record, when its form names its register:
/// a web address, or a number after the register's code in parentheses.
pub fn authority(value: &str) -> Option<String> {
    let value = value.trim();
    if let Some(at) = value.find("http://").or_else(|| value.find("https://")) {
        let iri = value[at..].trim_end_matches([')', '.', ',']);
        // The page about an authority is not the authority.
        let iri = match iri.strip_suffix(".html") {
            Some(bare) if iri.contains("://id.loc.gov/") => bare,
            _ => iri,
        };
        return is_web(iri).then(|| iri.to_owned());
    }
    let (register, number) = value.strip_prefix('(')?.split_once(')')?;
    let number: String = number.chars().filter(|c| !c.is_whitespace()).collect();
    let plain =
        |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if !plain(&number) {
        return None;
    }
    let base = match register.to_ascii_lowercase().as_str() {
        "de-588" => "https://d-nb.info/gnd/",
        "viaf" => "http://viaf.org/viaf/",
        "idref" => "https://www.idref.fr/",
        "isni" | "uri-isni" => "https://isni.org/isni/",
        "orcid" => "https://orcid.org/",
        "uri-ulan" | "ulan" => "http://vocab.getty.edu/ulan/",
        "aat" | "uri-aat" => "http://vocab.getty.edu/aat/",
        "wikidata" | "wikidata-id" => "http://www.wikidata.org/entity/",
        "dlc" => return loc_authority(&number),
        "ocolc" => {
            let n = number.strip_prefix("fst")?.trim_start_matches('0');
            return Some(format!("http://id.worldcat.org/fast/{n}"));
        }
        _ => return None,
    };
    Some(format!("{base}{number}"))
}

/// The address of a Library of Congress control number: its prefix tells names
/// from subjects.
pub fn loc_authority(number: &str) -> Option<String> {
    let number: String = number.chars().filter(|c| !c.is_whitespace()).collect();
    let prefix = number.trim_end_matches(|c: char| c.is_ascii_digit());
    let digits = &number[prefix.len()..];
    let list = match prefix {
        "sh" | "sj" => "subjects",
        "n" | "nb" | "nr" | "no" | "ns" => "names",
        "gf" => "genreForms",
        _ => return None,
    };
    ((8..=10).contains(&digits.len()))
        .then(|| format!("http://id.loc.gov/authorities/{list}/{number}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_by_check_digit_and_form() {
        assert_eq!(isbn("978-2-07-040850-4").as_deref(), Some("9782070408504"));
        assert_eq!(isbn("0-306-40615-2").as_deref(), Some("0306406152"));
        assert_eq!(isbn("080442957X").as_deref(), Some("080442957X"));
        for bad in ["9782070408505", "1234567890", "", "é", "2-07-040850"] {
            assert_eq!(isbn(bad), None, "{bad}");
        }
        assert_eq!(issn("0317-8471").as_deref(), Some("0317-8471"));
        assert_eq!(issn("2434-561x").as_deref(), Some("2434-561X"));
        assert_eq!(issn("1914-1918"), None);
        assert_eq!(
            ark("http://catalogue.bnf.fr/ark:/12148/cb39508046q"),
            Some("ark:/12148/cb39508046q")
        );
        assert_eq!(doi("https://doi.org/10.1000/182"), Some("10.1000/182"));
        assert_eq!(doi("10.5"), None);
    }

    #[test]
    fn authority_addresses_come_from_the_form_alone() {
        for (value, want) in [
            ("(DE-588)118554654", Some("https://d-nb.info/gnd/118554654")),
            (
                "(DLC)n  79091479",
                Some("http://id.loc.gov/authorities/names/n79091479"),
            ),
            (
                "(uri) http://viaf.org/viaf/9847974",
                Some("http://viaf.org/viaf/9847974"),
            ),
            (
                "(OCoLC)fst00969633",
                Some("http://id.worldcat.org/fast/969633"),
            ),
            ("11907966", None),
            ("(LOCAL)12", None),
            ("(DE-588)11/8", None),
        ] {
            assert_eq!(authority(value).as_deref(), want, "{value}");
        }
    }
}
