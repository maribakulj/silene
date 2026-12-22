use std::{collections::HashMap, sync::OnceLock};

struct Row {
    meaning: &'static str,
    codes: Vec<&'static str>,
    phrases: Vec<Phrase>,
}

struct Phrase {
    words: Vec<&'static str>,
    whole: bool,
}

impl Phrase {
    fn parse(text: &'static str) -> Self {
        let whole = text.starts_with('=');
        Self {
            words: text.trim_start_matches('=').split(' ').collect(),
            whole,
        }
    }

    fn starts(&self, tokens: &[&str]) -> bool {
        self.words.len() <= tokens.len() && self.words.iter().zip(tokens).all(|(p, t)| word(p, t))
    }

    fn is(&self, tokens: &[&str]) -> bool {
        self.words.len() == tokens.len() && self.starts(tokens)
    }

    fn within(&self, tokens: &[&str]) -> bool {
        if self.whole {
            return self.is(tokens);
        }
        (0..tokens.len()).any(|i| self.starts(&tokens[i..]))
    }
}

fn word(pattern: &str, token: &str) -> bool {
    match (pattern.strip_prefix('*'), pattern.strip_suffix('*')) {
        (Some(end), _) => token.ends_with(end),
        (None, Some(start)) => token.starts_with(start),
        (None, None) => pattern == token,
    }
}

fn table(name: &str) -> &'static [Row] {
    static TABLES: OnceLock<HashMap<&str, Vec<Row>>> = OnceLock::new();
    let tables = TABLES.get_or_init(|| {
        let mut out: HashMap<&str, Vec<Row>> = HashMap::new();
        for line in include_str!("../../data/vocab/lido-terms.tsv").lines() {
            let mut cells = line.split('\t');
            if let (Some(table), Some(meaning), Some(codes), Some(phrases)) =
                (cells.next(), cells.next(), cells.next(), cells.next())
            {
                out.entry(table).or_default().push(Row {
                    meaning,
                    codes: codes.split_whitespace().collect(),
                    phrases: phrases.split('|').map(Phrase::parse).collect(),
                });
            }
        }
        out
    });
    tables.get(name).map_or(&[], Vec::as_slice)
}

/// Lower case, without accents or punctuation, words one space apart.
pub(crate) fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        let plain = match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => "a",
            'ç' | 'č' | 'ć' => "c",
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ě' => "e",
            'ì' | 'í' | 'î' | 'ï' | 'ī' => "i",
            'ñ' | 'ń' => "n",
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => "o",
            'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ű' => "u",
            'ý' | 'ÿ' => "y",
            'š' | 'ś' => "s",
            'ž' | 'ź' | 'ż' => "z",
            'ß' => "ss",
            'æ' => "ae",
            'œ' => "oe",
            // The dot that lower-casing 'İ' leaves, and other combining marks.
            '\u{300}'..='\u{36f}' => "",
            c if c.is_alphanumeric() => {
                out.push(c);
                continue;
            }
            _ => " ",
        };
        out.push_str(plain);
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn search(name: &str, text: &str, hit: impl Fn(&Phrase, &[&str]) -> bool) -> Option<&'static str> {
    let folded = fold(text);
    let tokens: Vec<&str> = folded.split(' ').filter(|t| !t.is_empty()).collect();
    if tokens.is_empty() {
        return None;
    }
    table(name)
        .iter()
        .find(|row| row.phrases.iter().any(|p| hit(p, &tokens)))
        .map(|row| row.meaning)
}

/// The meaning of a text that holds one of the table's phrases.
pub(crate) fn find(name: &str, text: &str) -> Option<&'static str> {
    search(name, text, Phrase::within)
}

/// The meaning of a text that is one of the table's phrases, nothing more.
pub(crate) fn exact(name: &str, text: &str) -> Option<&'static str> {
    search(name, text, Phrase::is)
}

/// The meaning of the phrase a text begins with.
pub(crate) fn prefix(name: &str, text: &str) -> Option<&'static str> {
    search(name, text, |p, tokens| p.starts(tokens))
}

/// The meaning of a coded value: a LIDO Terminology address (LIDO 1.0 ended
/// them with a name, 1.1 with a code), an AAT address, or plain words.
pub(crate) fn meaning(name: &str, value: &str) -> Option<&'static str> {
    let value = value.trim();
    let last = value.rsplit(['/', '#']).next().unwrap_or(value);
    let aat = value.contains("vocab.getty.edu/aat/");
    let coded = table(name).iter().find(|row| {
        row.codes.iter().any(|c| match c.strip_prefix("aat:") {
            Some(id) => aat && id == last,
            None => *c == last,
        })
    });
    if let Some(row) = coded {
        return Some(row.meaning);
    }
    if !value.contains("://") {
        return find(name, value);
    }
    let named = [
        "lido-schema.org",
        "cidoc-crm.org",
        "purl.org/spectrum",
        "iiif.io",
    ];
    named
        .iter()
        .any(|n| value.contains(n))
        .then(|| find(name, last.trim_end_matches(".json")))
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_meanings() {
        let lido = "http://terminology.lido-schema.org/";
        for (table, value, want) in [
            ("event", "Hergestellt", Some("production")),
            (
                "event",
                &format!("{lido}eventType/production"),
                Some("production"),
            ),
            ("event", &format!("{lido}lido00034"), Some("modification")),
            (
                "event",
                "http://vocab.getty.edu/aat/300054766",
                Some("exhibition"),
            ),
            ("event", "https://example.org/production", None),
            ("event", "Event (non-specified)", Some("unspecified")),
            (
                "role",
                "Historienmalerin; Landschaftsmaler",
                Some("creator"),
            ),
            ("role", "Druckgrafikerin", Some("creator")),
            ("role", "neuer Eigentümer", Some("acquirer")),
            (
                "qualifier",
                "nach schriftlicher Mitteilung",
                Some("evidence"),
            ),
            ("qualifier", "nach Dürer", Some("after")),
            ("qualifier", "attributed to a follower of", Some("follower")),
            ("qualifier", "attribué à", Some("attributed")),
            ("qualifier", "gesichert", Some("certain")),
            ("sensitive", "Versicherungswert", Some("insurance")),
            ("sensitive", "reserved", None),
        ] {
            assert_eq!(meaning(table, value), want, "{table} {value}");
        }
    }

    #[test]
    fn the_table_is_well_formed() {
        for line in include_str!("../../data/vocab/lido-terms.tsv").lines() {
            if line.starts_with('#') {
                continue;
            }
            let cells: Vec<_> = line.split('\t').collect();
            assert_eq!(cells.len(), 4, "{line}");
            for phrase in cells[3].split('|') {
                let plain = phrase.replace(['=', '*'], "");
                assert_eq!(fold(&plain), plain, "{line}");
            }
        }
    }
}
