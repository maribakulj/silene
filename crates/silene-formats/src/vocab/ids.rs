/// An authority's names, the address its codes complete, the shape of a code.
type Scheme = (&'static [&'static str], &'static str, fn(&str) -> bool);

/// Authorities whose records are often cited by name and code.
const SCHEMES: &[Scheme] = &[
    (
        &[
            "aat",
            "getty aat",
            "art architecture thesaurus",
            "art and architecture thesaurus",
        ],
        "http://vocab.getty.edu/aat/",
        |c| getty(c, "3", 9),
    ),
    (
        &["ulan", "getty ulan", "union list of artist names"],
        "http://vocab.getty.edu/ulan/",
        |c| getty(c, "5", 9),
    ),
    (
        &["tgn", "getty tgn", "thesaurus of geographic names"],
        "http://vocab.getty.edu/tgn/",
        |c| getty(c, "17", 7),
    ),
    (
        &["gnd", "deutsche nationalbibliothek", "gemeinsame normdatei"],
        "https://d-nb.info/gnd/",
        gnd,
    ),
    (&["wikidata"], "http://www.wikidata.org/entity/", wikidata),
    (
        &["viaf", "virtual international authority file"],
        "http://viaf.org/viaf/",
        |c| digits(c) && !c.starts_with('0'),
    ),
    (
        &["isil", "isil iso 15511"],
        "http://ld.zdb-services.de/resource/organisations/",
        |c| c.starts_with("DE-") && c.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'),
    ),
];

fn digits(code: &str) -> bool {
    !code.is_empty() && code.bytes().all(|b| b.is_ascii_digit())
}

fn getty(code: &str, first: &str, len: usize) -> bool {
    code.len() == len && digits(code) && code.starts_with(|c| first.contains(c))
}

fn wikidata(code: &str) -> bool {
    code.strip_prefix('Q').is_some_and(digits)
}

/// Digits, one dash at most before the last character, which may be X.
fn gnd(code: &str) -> bool {
    let Some(last) = code.chars().last().filter(|c| c.is_ascii()) else {
        return false;
    };
    let start = &code[..code.len() - 1];
    (last.is_ascii_digit() || last == 'X')
        && (7..=11).contains(&code.len())
        && digits(start.strip_suffix('-').unwrap_or(start))
}

/// The full address of an identifier: itself when it is one, else what its
/// authority's name and code say. `None` when neither tells.
pub fn iri(source: Option<&str>, code: &str) -> Option<String> {
    let code = code.trim();
    if code.starts_with("http://") || code.starts_with("https://") {
        return (!code.contains(char::is_whitespace)).then(|| normalise(code));
    }
    let source = source?.trim();
    let name = super::fold(source);
    let base = source
        .trim_end_matches('/')
        .replacen("https://", "http://", 1);
    SCHEMES
        .iter()
        .find(|(names, prefix, _)| {
            names.contains(&name.as_str())
                || base
                    == prefix
                        .trim_end_matches('/')
                        .replacen("https://", "http://", 1)
        })
        .filter(|(_, _, shape)| shape(code))
        .map(|(_, prefix, _)| format!("{prefix}{code}"))
}

/// One spelling for the addresses the great authorities answer under several.
pub fn normalise(address: &str) -> String {
    let bare = address
        .trim_start_matches("https://")
        .trim_start_matches("http://");
    let bare = bare.trim_end_matches('/');
    for (from, to, shape) in [
        (
            "www.wikidata.org/entity/",
            "http://www.wikidata.org/entity/",
            wikidata as fn(&str) -> bool,
        ),
        (
            "www.wikidata.org/wiki/",
            "http://www.wikidata.org/entity/",
            wikidata,
        ),
        (
            "vocab.getty.edu/aat/",
            "http://vocab.getty.edu/aat/",
            digits,
        ),
        (
            "vocab.getty.edu/ulan/",
            "http://vocab.getty.edu/ulan/",
            digits,
        ),
        (
            "vocab.getty.edu/tgn/",
            "http://vocab.getty.edu/tgn/",
            digits,
        ),
        (
            "vocab.getty.edu/page/aat/",
            "http://vocab.getty.edu/aat/",
            digits,
        ),
        (
            "vocab.getty.edu/page/ulan/",
            "http://vocab.getty.edu/ulan/",
            digits,
        ),
        (
            "vocab.getty.edu/page/tgn/",
            "http://vocab.getty.edu/tgn/",
            digits,
        ),
        ("d-nb.info/gnd/", "https://d-nb.info/gnd/", gnd),
        ("viaf.org/viaf/", "http://viaf.org/viaf/", digits),
    ] {
        if let Some(code) = bare.strip_prefix(from).filter(|c| shape(c)) {
            return format!("{to}{code}");
        }
    }
    address.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completes_only_what_it_knows() {
        for (source, code, want) in [
            (
                Some("AAT"),
                "300033618",
                Some("http://vocab.getty.edu/aat/300033618"),
            ),
            (Some("AAT"), "33618", None),
            (
                Some("http://d-nb.info/gnd/"),
                "118506617",
                Some("https://d-nb.info/gnd/118506617"),
            ),
            (
                None,
                "http://d-nb.info/gnd/4037215-7",
                Some("https://d-nb.info/gnd/4037215-7"),
            ),
            (
                Some("x"),
                "https://www.wikidata.org/wiki/Q42",
                Some("http://www.wikidata.org/entity/Q42"),
            ),
            (Some("YCBA"), "24", None),
            (None, "300033618", None),
            (
                Some("ISIL (ISO 15511)"),
                "DE-MUS-046417",
                Some("http://ld.zdb-services.de/resource/organisations/DE-MUS-046417"),
            ),
            (None, "http://two words", None),
        ] {
            assert_eq!(iri(source, code).as_deref(), want, "{source:?} {code}");
        }
    }
}
