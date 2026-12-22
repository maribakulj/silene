//! What each column of a table seems to hold.
//!
//! The names decide, with the dictionary of `data/columns.txt`; the values
//! confirm or contradict them. A sensitive name wins over any other reading.

use super::{
    Confidence, Proposal, Reason, Suggestion, Target,
    values::{self, Answer},
};
use crate::{ids, lang, table::Row, text::fold};
use silene_model::{DateSpan, Domain, Point};
use std::{
    cmp::Reverse,
    collections::{BTreeSet, HashMap, HashSet},
    sync::LazyLock,
};

/// What an export writes where there is nothing.
const NOTHING: &[&str] = &["", "-", "#N/A", "N/A", "NULL", "NaN", "n/a", "null"];
const EXAMPLES: usize = 3;
const EXAMPLE_CHARS: usize = 120;

struct Entry {
    target: Target,
    words: BTreeSet<String>,
    /// Only when it is the whole name.
    alone: bool,
    doubtful: bool,
}

struct Dictionary {
    entries: Vec<Entry>,
    /// The entries each word stands in.
    by_word: HashMap<String, Vec<usize>>,
}

impl Dictionary {
    fn knows(&self, word: &str) -> bool {
        word == "id" || (word.len() > 2 && self.by_word.contains_key(word))
    }
}

static DICTIONARY: LazyLock<Dictionary> = LazyLock::new(|| {
    let mut entries = Vec::new();
    for line in include_str!("../../data/columns.txt").lines() {
        let Some((target, names)) = line.split_once(": ") else {
            continue;
        };
        let Some(target) = Target::from_name(target) else {
            continue;
        };
        for name in names.split(", ") {
            let bare = name.trim_start_matches(['=', '?']);
            entries.push(Entry {
                target,
                words: words(bare).into_iter().collect(),
                alone: name.starts_with('='),
                doubtful: name.trim_start_matches('=').starts_with('?'),
            });
        }
    }
    let mut by_word: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, entry) in entries.iter().enumerate() {
        for word in &entry.words {
            by_word.entry(word.clone()).or_default().push(i);
        }
    }
    Dictionary { entries, by_word }
});

/// The first words of a kind of object, of a material: `data/values.txt`.
static KINDS: LazyLock<Vec<(Target, Vec<Vec<String>>)>> = LazyLock::new(|| {
    let lines = include_str!("../../data/values.txt").lines();
    lines
        .filter_map(|line| {
            let (target, names) = line.split_once(": ")?;
            let words = |name: &str| name.split(' ').map(single).collect();
            Some((
                Target::from_name(target)?,
                names.split(", ").map(words).collect(),
            ))
        })
        .collect()
});

/// Words that name nothing by themselves.
const EMPTY: &[&str] = &[
    "a", "au", "aux", "d", "da", "das", "de", "del", "della", "dello", "den", "der", "des", "di",
    "die", "do", "du", "e", "el", "en", "et", "for", "het", "in", "l", "la", "las", "le", "les",
    "los", "of", "pour", "the", "to", "und", "van", "von", "y", "zu", "zum", "zur",
];
/// Words that change nothing to the one beside them.
const NEUTRAL: &[&str] = &[
    "principal",
    "main",
    "full",
    "complet",
    "libelle",
    "texte",
    "text",
    "label",
    "display",
    "value",
    "name",
    "nom",
    "original",
    "originale",
    "field",
    "champ",
    "info",
    "oeuvre",
    "objet",
    "object",
    "web",
    "cm",
    "mm",
    "m",
    "kg",
    "g",
    "gr",
    "artwork",
    "liste",
    "list",
    "term",
    "item",
    "record",
    "werk",
    "objekt",
    "kunstwerk",
    "naam",
    "obj",
    "obra",
    "opera",
    "principale",
    "s",
    "par",
    "numerique",
    "digital",
    "digitale",
];
/// What stands between a thing and what it is a thing of: "échelle du plan".
const LINKS: &[&str] = &[
    "avec", "d", "de", "del", "della", "dello", "der", "des", "di", "du", "of", "sur", "van", "von",
];
/// Names that say nothing without the one above them ("auteur/nom").
const GENERIC: &[&str] = &[
    "value",
    "text",
    "label",
    "name",
    "nom",
    "id",
    "content",
    "valeur",
    "libelle",
    "term",
    "url",
    "uri",
    "href",
    "src",
    "display",
    "titre",
    "title",
    "en",
    "fr",
    "de",
    "wert",
    "item",
    "appellation",
    "type",
];
/// Words that make of a thing one of its features: the nationality of the
/// author is not the author.
const FEATURES: &[&str] = &[
    "abbr",
    "authorship",
    "bio",
    "biografia",
    "biografie",
    "biographie",
    "biography",
    "cadre",
    "code",
    "codice",
    "codigo",
    "daten",
    "frame",
    "funktion",
    "gender",
    "geschlecht",
    "id",
    "kode",
    "nacionalidad",
    "nationalite",
    "nationalitat",
    "nationality",
    "nazionalita",
    "protocol",
    "protocole",
    "rahmen",
    "rank",
    "rol",
    "role",
    "rolle",
    "ruolo",
    "sesso",
    "sexe",
    "sexo",
    "sistema",
    "sort",
    "suffix",
    "system",
    "systeme",
    "typ",
    "type",
    "ulan",
    "uncertainty",
    "uri",
    "url",
    "viaf",
    "wikidata",
];
/// Words beside a date that leave it the same date.
const SAME_DATE: &[&str] = &[
    "annee",
    "approximatif",
    "approximative",
    "art",
    "begin",
    "beginning",
    "certain",
    "certaine",
    "creation",
    "date",
    "display",
    "end",
    "estime",
    "estimee",
    "exact",
    "exacte",
    "execution",
    "extreme",
    "format",
    "genau",
    "iso",
    "jahr",
    "normalise",
    "normalisee",
    "period",
    "periode",
    "precise",
    "precision",
    "probable",
    "production",
    "realisation",
    "ungefahr",
    "verbatim",
    "wort",
    "worten",
    "year",
];
/// Empty words that mean something at the end of a name: "Datum von", "part of".
const LAST: &[&str] = &["of", "to", "van", "von"];
/// "N°", in the languages of the catalogues.
const NUMBER: &[&str] = &[
    "n", "nbr", "ndeg", "no", "nr", "nro", "num", "number", "numero", "nummer",
];

/// A name folded, its humps and its numbers apart: "objectNumber", "auteur1".
fn spaced(name: &str) -> String {
    let mut spaced = String::with_capacity(name.len() + 8);
    let mut before = ' ';
    for c in name.replace('ß', "ss").chars() {
        let hump = c.is_uppercase() && before.is_lowercase();
        if hump || c.is_ascii_digit() != before.is_ascii_digit() {
            spaced.push(' ');
        }
        spaced.push(c);
        before = c;
    }
    fold(&spaced)
}

/// The words of a name in their order, in the singular, its numbers left out.
fn words(name: &str) -> Vec<String> {
    let folded = spaced(name);
    let mut parts: Vec<&str> = folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !w.bytes().all(|b| b.is_ascii_digit()))
        .collect();
    let last = parts.pop_if(|w| LAST.contains(w));
    parts.retain(|w| !EMPTY.contains(w));
    parts.extend(last);
    parts.into_iter().map(single).collect()
}

/// The words before the first link: what the name is about. None without a
/// link, or when they say nothing.
fn head(name: &str) -> Option<Vec<String>> {
    let folded = spaced(name);
    let parts: Vec<&str> = folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let link = parts.iter().position(|w| LINKS.contains(w))?;
    let mut head = known_words(&parts[..link].join(" "));
    head.retain(|w| !NEUTRAL.contains(&w.as_str()));
    (!head.is_empty()).then_some(head)
}

/// The singular of a word, and one word for all the "numbers".
fn single(word: &str) -> String {
    match word.strip_suffix(['s', 'x']) {
        _ if NUMBER.contains(&word) => "number",
        // In the French databases, those who wrote the notice; a bequest is not
        // a caption ("LEG").
        _ if matches!(word, "noms" | "legs") => word,
        Some(single) if single.len() > 2 && !single.ends_with('s') => single,
        _ => word,
    }
    .to_owned()
}

/// The words of a name, those written as one apart: "displaydate". An umlaut
/// may be spelt out: "kuenstler".
fn known_words(name: &str) -> Vec<String> {
    let known = |w: &str| DICTIONARY.knows(w) || NEUTRAL.contains(&w);
    let mut out = Vec::new();
    for word in words(name) {
        if known(&word) {
            out.push(word);
            continue;
        }
        let plain = word
            .replace("ue", "u")
            .replace("oe", "o")
            .replace("ae", "a");
        let mut cuts = plain.char_indices().skip(3).map(|(i, _)| plain.split_at(i));
        let halves = cuts.find_map(|(a, b)| {
            let (a, b) = (single(a), single(b));
            (known(&a) && known(&b)).then_some([a, b])
        });
        match halves {
            _ if known(&plain) => out.push(plain),
            Some(halves) => out.extend(halves),
            None => out.push(word),
        }
    }
    out
}

fn number_at_end(name: &str) -> Option<u32> {
    let bare = name.trim_end_matches(|c: char| c.is_ascii_digit());
    name[bare.len()..].parse().ok()
}

struct Match {
    target: Target,
    sure: bool,
    size: usize,
    /// Where it stands in the name.
    at: usize,
}

/// The reading of one name, sensitive ones first unless another is exact and
/// longer ("conditions d'utilisation" are not a condition report).
fn by_name(name: &str) -> Option<Match> {
    let order = known_words(name);
    let own: BTreeSet<String> = order.iter().cloned().collect();
    let head = head(name);
    let mut seen = HashSet::new();
    let mut plain: Option<Match> = None;
    let mut sensitive: Option<Match> = None;
    for word in &own {
        let holding = DICTIONARY.by_word.get(word).into_iter().flatten();
        for at in holding.filter(|at| seen.insert(**at)) {
            let entry = &DICTIONARY.entries[*at];
            if !entry.words.is_subset(&own) || (entry.alone && entry.words != own) {
                continue;
            }
            let mut more = own.difference(&entry.words);
            // A text on the artist does not name him.
            let told = |w: &&String| w.starts_with("text") && entry.target == Target::Creator;
            let neutral = |w: &String| NEUTRAL.contains(&w.as_str());
            let exact = more.clone().all(|w| neutral(w) && !told(&w));
            let is_sensitive = entry.target.is_sensitive();
            let is_place = matches!(
                entry.target,
                Target::Coordinates | Target::Latitude | Target::Longitude
            );
            // Whatever stands beside it, it is asked about.
            let is_asked = entry.target == Target::Visibility;
            let is_plain = !is_sensitive && !is_asked;
            let feature = |w: &String| match is_asked {
                true => matches!(w.as_str(), "id" | "uri" | "url"),
                false => FEATURES.contains(&w.as_str()),
            };
            if (!is_sensitive || is_place) && more.clone().any(feature) {
                continue;
            }
            // The scale of the plan is not the plan.
            let beside = |head: &Vec<String>| !head.iter().any(|w| entry.words.contains(w));
            if is_plain && head.as_ref().is_some_and(beside) {
                continue;
            }
            // A date with another word is the date of something else.
            let same = |w: &String| neutral(w) || SAME_DATE.contains(&w.as_str());
            if entry.target.is_date() && entry.words.len() == 1 && !more.all(same) {
                continue;
            }
            let found = Match {
                target: entry.target,
                sure: exact && !entry.doubtful,
                size: entry.words.len() * 2 + usize::from(entry.words == own),
                at: order
                    .iter()
                    .position(|w| entry.words.contains(w))
                    .unwrap_or(0),
            };
            let best = match is_sensitive {
                true => &mut sensitive,
                false => &mut plain,
            };
            let asked = |m: &Match| m.target == Target::Visibility;
            let rank = |m: &Match| (m.size, asked(m), m.sure, Reverse(m.at));
            if best.as_ref().is_none_or(|b| rank(&found) > rank(b)) {
                *best = Some(found);
            }
        }
    }
    // "date_du_de": a name cut short means more than it says.
    let folded = fold(name);
    let ends = folded.split(|c: char| !c.is_alphanumeric()).next_back();
    if let Some(p) = &mut plain
        && ends.is_some_and(|w| EMPTY.contains(&w))
        && (p.target.is_date() || language_of(name).is_none())
    {
        p.sure = false;
    }
    match (plain, sensitive) {
        (Some(p), Some(s)) if p.sure && p.size > s.size => Some(p),
        (plain, sensitive) => sensitive.or(plain),
    }
}

/// The reading of a path: its last name, with the one above when it says
/// nothing alone. What stands within a sensitive part is sensitive.
fn by_path(path: &str) -> Option<Match> {
    if path.contains(" / ") {
        return by_name(path);
    }
    let parts: Vec<&str> = path.split('/').map(|p| p.trim_start_matches('@')).collect();
    let (last, above) = parts.split_last()?;
    let own = by_name(last);
    let hiding = |m: &Match| m.target.is_sensitive();
    if own.as_ref().is_some_and(hiding) {
        return own;
    }
    if let Some(found) = above.iter().filter_map(|p| by_name(p)).find(hiding) {
        return Some(found);
    }
    let Some(parent) = above.last() else {
        return own;
    };
    let of_parent = by_name(parent);
    // The width and the number of a picture are not those of the work.
    let of_picture = of_parent.as_ref().is_some_and(|m| {
        matches!(
            m.target,
            Target::Image | Target::Thumbnail | Target::Document
        )
    });
    let folded = fold(last);
    if of_picture {
        let address = matches!(folded.as_str(), "url" | "uri" | "href" | "src" | "link");
        return of_parent.filter(|_| address);
    }
    // "Künstler/Hersteller" is one name.
    let whole = by_name(&path.replace('/', " "));
    if let Some(whole) = whole.filter(|m| m.sure) {
        return Some(whole);
    }
    if GENERIC.contains(&folded.as_str()) {
        return by_name(&format!("{parent} {last}")).or(of_parent);
    }
    own
}

/// "title_en", "Titre (fr)".
fn language_of(name: &str) -> Option<String> {
    let folded = fold(name);
    let parts = folded.split(|c: char| !c.is_alphanumeric());
    let last = parts.filter(|w| !w.is_empty()).skip(1).last()?;
    ["fr", "en", "de", "es", "it", "nl", "pt", "ca"]
        .contains(&last)
        .then(|| last.to_owned())
}

fn unit_of(name: &str) -> Option<String> {
    let folded = fold(name);
    let parts = folded.split(|c: char| !c.is_alphanumeric()).skip(1);
    parts.filter_map(values::unit).last().map(str::to_owned)
}

struct Values<'a>(Vec<&'a str>);

impl Values<'_> {
    /// How many in a hundred of them stand only once.
    fn distinct(&self) -> usize {
        let distinct: HashSet<&&str> = self.0.iter().collect();
        (distinct.len() * 100)
            .checked_div(self.0.len())
            .unwrap_or(0)
    }

    /// How many in a hundred of them pass.
    fn share(&self, passes: impl Fn(&str) -> bool) -> usize {
        let good = self.0.iter().filter(|v| passes(v)).count();
        (good * 100).checked_div(self.0.len()).unwrap_or(0)
    }

    fn all_differ(&self) -> bool {
        let distinct: HashSet<&&str> = self.0.iter().collect();
        distinct.len() == self.0.len()
    }
}

/// "12 x 9 cm"
fn is_sized(value: &str) -> bool {
    let folded = fold(value).replace('×', "x");
    let sides: Vec<&str> = folded.split('x').collect();
    sides.len() > 1
        && sides
            .iter()
            .all(|side| side.bytes().any(|b| b.is_ascii_digit()) && side.trim().len() < 16)
}

/// How many values in a hundred have the form the target asks for, if it asks
/// for one.
fn conform(target: Target, values: &Values) -> Option<usize> {
    Some(match target {
        Target::Isbn => values.share(is_isbn),
        Target::Issn => values.share(|v| ids::issn(v).is_some()),
        Target::Ark => values.share(|v| ids::ark(v).is_some()),
        Target::Doi => values.share(|v| ids::doi(v).is_some()),
        Target::Image | Target::Thumbnail => {
            values.share(|v| ids::is_web(v) || self::values::is_picture_name(v))
        }
        Target::Document | Target::Page | Target::IiifManifest => values.share(ids::is_web),
        Target::Language => values.share(|v| {
            let mut parts = v.split([',', ';', '/', '|']);
            parts.all(|p| lang::bcp47(p).is_some())
        }),
        Target::Modified => values.share(|v| v.get(..10).and_then(Point::parse_iso).is_some()),
        // "Format : in-folio" is one; "sheet music" is none.
        Target::Dimensions => values.share(|v| v.bytes().any(|b| b.is_ascii_digit())),
        t if t.is_measure() => values.share(|v| self::values::measure(v).is_some()),
        t if t.is_date() => {
            values.share(|v| DateSpan::parse(self::values::bare_date(v)).has_bounds())
        }
        _ => return None,
    })
}

fn is_isbn(value: &str) -> bool {
    let mut parts = value.split([';', '|', ',']);
    parts.any(|p| ids::isbn(p.split('(').next().unwrap_or(p)).is_some())
}

/// "48.8566, 2.3522"
fn is_position(value: &str) -> bool {
    let mut parts = value.split([',', ';', ' ']).filter(|p| !p.is_empty());
    let mut degrees = |most: f64| {
        let part = parts.next().filter(|p| p.contains('.'));
        part.and_then(|p| p.parse::<f64>().ok())
            .is_some_and(|d| d.abs() <= most)
    };
    degrees(90.) && degrees(180.) && parts.next().is_none()
}

/// "386 p. : ill.", "2 vol."
fn is_extent(value: &str) -> bool {
    let folded = fold(value);
    let mut words = folded.split_whitespace();
    let mut counted = false;
    words.any(|w| {
        let unit = matches!(
            w.trim_end_matches([',', ':', ';', '.', ')']),
            "p" | "pp"
                | "page"
                | "pages"
                | "f"
                | "ff"
                | "leaves"
                | "v"
                | "vol"
                | "volumes"
                | "bl"
                | "blatt"
                | "bd"
                | "seiten"
                | "pag"
                | "ml"
        );
        let found = unit && counted;
        let count = w.trim_matches(['[', ']', ',', '(', ')']);
        counted = !count.is_empty() && count.bytes().all(|b| b.is_ascii_digit());
        found
    })
}

/// What the values alone tell of a column whose name says nothing. `nameless`:
/// it has none ("column 3").
fn by_values(values: &Values, nameless: bool) -> Option<Target> {
    type Test = fn(&str) -> bool;
    let tests: [(Target, Test); 11] = [
        (Target::Isbn, is_isbn),
        (Target::Issn, |v| ids::issn(v).is_some()),
        (Target::Doi, |v| ids::doi(v).is_some()),
        (Target::Ark, |v| ids::ark(v).is_some()),
        (Target::IiifManifest, |v| {
            ids::is_web(v) && v.contains("manifest")
        }),
        (Target::Image, |v| {
            ids::is_web(v) && values::is_picture_name(v)
        }),
        (Target::Page, ids::is_web),
        (Target::Coordinates, is_position),
        (Target::Dimensions, is_sized),
        (Target::Extent, is_extent),
        (Target::CreationDate, |v| {
            v.len() > 3 && DateSpan::parse(self::values::bare_date(v)).has_bounds()
        }),
    ];
    let mut tests = tests.into_iter();
    let found = tests.find(|(target, test)| {
        (nameless || !target.is_date()) && values.share(test) >= if nameless { 80 } else { 90 }
    });
    let kind = || {
        let begins = |v: &str, kinds: &[Vec<String>]| {
            let folded = fold(v);
            let own = folded.split(|c: char| !c.is_alphanumeric());
            let own: Vec<String> = own.filter(|w| !w.is_empty()).map(single).collect();
            kinds.iter().any(|k| own.starts_with(k))
        };
        let mut kinds = KINDS.iter();
        let found = kinds.find(|(_, kinds)| values.share(|v| begins(v, kinds)) >= 80);
        found.map(|(target, _)| *target)
    };
    found.map(|(target, _)| target).or_else(kind)
}

/// "column 3", as the reader of tables names one without a name, and as
/// spreadsheets do.
fn is_nameless(path: &str) -> bool {
    let nothing = [
        "column", "colonne", "columna", "colonna", "kolom", "spalte", "unnamed",
    ];
    matches!(&words(path)[..], [word] if nothing.contains(&word.as_str()))
}

/// "Longitud" is also a length.
fn is_longitude(path: &str) -> bool {
    words(path).iter().any(|w| w == "longitud")
}

/// Whether the name tells a number of something unknown: "Database ID".
fn is_number(path: &str) -> bool {
    let numbers = [
        "number",
        "id",
        "identifier",
        "identifiant",
        "identificativo",
    ];
    let number = |w: &String| numbers.contains(&w.as_str());
    let plain = |w: &String| number(w) || !DICTIONARY.knows(w);
    let of_nothing = |own: Vec<String>| own.iter().any(number) && own.iter().all(plain);
    of_nothing(words(path)) || of_nothing(known_words(path))
}

/// What stands between the values of one cell.
fn separator_of(target: Target, values: &Values) -> Option<String> {
    if !target.is_list() {
        return None;
    }
    for mark in ["|", ";", "\n"] {
        if values.0.iter().any(|v| v.contains(mark)) {
            return Some(mark.to_owned());
        }
    }
    // A comma is within names, and within sentences.
    let listed = matches!(
        target,
        Target::Subject | Target::Material | Target::Technique | Target::Language
    );
    let short = |v: &str| v.split(',').all(|p| p.split_whitespace().count() <= 5);
    (listed && values.share(|v| v.contains(',')) >= 15 && values.share(short) >= 80)
        .then(|| ",".to_owned())
}

/// Reads the columns of a sample. `hint` is the trade, when it is known.
pub fn suggest(rows: &[Row], hint: Option<Domain>) -> Proposal {
    let mut order: Vec<&str> = Vec::new();
    let mut cells: HashMap<&str, Vec<&str>> = HashMap::new();
    for (path, values) in rows.iter().flatten() {
        let held = cells.entry(path).or_insert_with(|| {
            order.push(path);
            Vec::new()
        });
        let told = values.iter().map(|v| v.trim());
        held.extend(told.filter(|v| !NOTHING.contains(v)));
    }
    let mut columns: Vec<Suggestion> = order
        .into_iter()
        .map(|path| column(path, &Values(cells.get(path).cloned().unwrap_or_default())))
        .collect();
    let domain = hint.unwrap_or_else(|| domain_of(&columns));
    let ground = Ground::of(&columns, domain);
    for suggestion in &mut columns {
        adapt(suggestion, domain, &ground);
    }
    settle(&mut columns);
    entitle(&mut columns, &cells);
    Proposal { domain, columns }
}

/// Names under which "yes" hides, or may.
const HIDING: &[&str] = &[
    "cache",
    "embargo",
    "hidden",
    "masque",
    "nicht",
    "no",
    "non",
    "not",
    "opacsuppressed",
    "pas",
    "sans",
    "sauf",
    "secret",
    "suppressed",
    "unpublished",
    "confidentiel",
    "confidential",
    "confidentialite",
    "vertraulich",
    "confidencial",
    "riservato",
    "vertrouwelijk",
];
/// Names that say nothing of what is answered yes or no: "Web", "Statut".
const BLANK: &[&str] = &[
    "actif",
    "active",
    "catalogue",
    "catalog",
    "flag",
    "ok",
    "opac",
    "portail",
    "portal",
    "site",
    "status",
    "statut",
    "valide",
    "valid",
    "validated",
];

fn has_word(name: &str, words: &[&str]) -> bool {
    let folded = fold(name);
    let mut plain = folded.split(|c: char| !c.is_alphanumeric());
    plain.any(|w| words.contains(&w)) || self::words(name).iter().any(|w| words.contains(&&**w))
}

/// Whether a value is proposed as "visible to all". Never under a name that
/// hides, nor a "yes" under a name that says nothing: the person chooses.
fn says_public(path: &str, reason: Reason, value: &str) -> bool {
    let shown = match values::answer(value) {
        Some(Answer::Shown | Answer::Open) => true,
        Some(Answer::Yes) => reason != Reason::Values,
        _ => false,
    };
    shown && !has_word(path, HIDING)
}

/// What a column of answers is, when it may be the one that says who sees
/// each record. `named` is what its name says it holds.
fn by_answers(path: &str, named: Option<Target>, values: &Values) -> Option<Target> {
    use Answer::{Closed, Hidden, Open, Shown};
    if values.share(|v| values::answer(v).is_some()) < 90 {
        return None;
    }
    let says = |of: &[Answer]| values.share(|v| values::answer(v).is_some_and(|a| of.contains(&a)));
    let blank = |w: &String| {
        let mut nothing = NEUTRAL.iter().chain(BLANK).chain(HIDING);
        nothing.any(|n| single(n) == *w)
    };
    let last = path.rsplit('/').next().unwrap_or(path);
    let visibility = match named {
        Some(Target::Confidential) => has_word(path, HIDING),
        // "État : brouillon"
        Some(_) => says(&[Shown, Hidden]) >= 50,
        None => says(&[Shown, Hidden, Open, Closed]) >= 50 || known_words(last).iter().all(blank),
    };
    let words = values.share(|v| v.len() > 1 && values::answer(v).is_some());
    match named {
        _ if visibility => Some(Target::Visibility),
        None => Some(Target::Ignore),
        // "no" is Norwegian.
        Some(Target::Language) => None,
        // "1" may be a number.
        Some(t) => (t == Target::OnDisplay || words >= 90 && !t.is_sensitive()).then_some(t),
    }
}

fn column(path: &str, values: &Values) -> Suggestion {
    let named = by_path(path);
    let mut target = named.as_ref().map(|m| m.target);
    let mut sure = named.as_ref().is_some_and(|m| m.sure);
    let mut reason = Reason::Name;
    // What the values show of people and money, whatever the name.
    let personal = values.share(|v| self::values::is_email(v) || self::values::is_phone(v));
    let money = values.share(self::values::is_money);
    let shown = match (personal >= 30, money >= 50) {
        (true, _) => Some(Target::Contact),
        (_, true) => Some(Target::Price),
        _ => None,
    };
    if shown.is_some() && target.is_none_or(|t| !t.is_sensitive()) {
        (target, sure, reason) = (shown, true, Reason::Values);
    }
    // A name read by half that no value agrees with was misread: "Datum: WGS84".
    let misread = |t: Target| {
        let half = !sure && t.is_date() || t == Target::Dimensions || t.is_measure();
        let half = half && !is_longitude(path);
        half && values.0.len() > 2 && conform(t, values) == Some(0)
    };
    target = target.filter(|t| !misread(*t));
    if let Some(t) = target {
        match conform(t, values) {
            Some(share) if share >= 70 => reason = Reason::NameAndValues,
            Some(share) if share < 50 && !values.0.is_empty() => sure = false,
            _ => {}
        }
        // A key that stands twice is no key.
        if matches!(t, Target::Id | Target::Inventory) && values.0.len() > 1 {
            if values.all_differ() {
                reason = Reason::NameAndValues;
            } else if t == Target::Id || values.distinct() < 80 {
                sure = false;
            }
        }
        // "auteur_2" is another author; "titre_2" is another thing.
        if t.is_single() && number_at_end(path).is_some_and(|n| n > 1) {
            sure = false;
        }
        if !t.is_sensitive() && personal > 0 {
            sure = false;
        }
    } else {
        target = by_values(values, is_nameless(path));
        if target.is_none()
            && is_number(path)
            && values.0.len() > 1
            && values.distinct() >= 90
            && !values.0.iter().any(|v| v.contains('|'))
        {
            target = Some(Target::OtherIdentifier);
        }
        reason = match target {
            Some(_) => Reason::Values,
            None => Reason::Unknown,
        };
    }
    let named = target.filter(|_| reason != Reason::Values);
    let answers = match named {
        Some(Target::Visibility) => named,
        _ => by_answers(path, named, values),
    };
    if let Some(found) = answers.filter(|t| Some(*t) != named) {
        reason = match found {
            Target::Ignore => Reason::Unknown,
            _ => Reason::Values,
        };
        target = Some(found).filter(|t| *t != Target::Ignore);
    }
    sure &= answers.is_none();
    let confidence = match target {
        None => Confidence::None,
        Some(_) if sure => Confidence::Sure,
        Some(_) => Confidence::Doubtful,
    };
    let target = target.unwrap_or(Target::Ignore);
    let mut examples = Vec::new();
    if !target.is_sensitive() && personal == 0 && money == 0 {
        let most = match target {
            Target::Visibility => 20,
            _ => EXAMPLES,
        };
        for value in &values.0 {
            let short: String = value.chars().take(EXAMPLE_CHARS).collect();
            if examples.len() < most && !examples.contains(&short) {
                examples.push(short);
            }
        }
    }
    let mut public_values = examples.clone();
    public_values.retain(|v| target == Target::Visibility && says_public(path, reason, v));
    let is_text = !target.is_sensitive() && !target.is_date() && !target.is_measure();
    Suggestion {
        path: path.to_owned(),
        target,
        confidence,
        reason,
        separator: separator_of(target, values),
        language: language_of(path).filter(|_| is_text),
        unit: unit_of(path).filter(|_| target.is_measure()),
        asked: answers.is_some(),
        public_values,
        examples,
    }
}

fn domain_of(columns: &[Suggestion]) -> Domain {
    let score = |targets: &[Target]| {
        let own = columns.iter().filter(|s| s.confidence == Confidence::Sure);
        own.filter(|s| targets.contains(&s.target)).count()
    };
    let library = score(&[
        Target::Isbn,
        Target::Issn,
        Target::Publisher,
        Target::PublicationDate,
    ]);
    let photo = score(&[
        Target::Photographer,
        Target::CaptureDate,
        Target::CapturePlace,
    ]);
    let archive = score(&[
        Target::Level,
        Target::Extent,
        Target::CallNumber,
        Target::PartOf,
    ]);
    let museum = score(&[
        Target::Inventory,
        Target::Material,
        Target::Technique,
        Target::Dimensions,
        Target::Height,
        Target::FindPlace,
        Target::AcquisitionMethod,
    ]);
    let scores = [
        (Domain::Library, library),
        (Domain::Photo, photo * 2),
        (Domain::Archive, archive),
        (Domain::Museum, museum),
    ];
    let best = scores.iter().map(|(_, n)| *n).max().unwrap_or(0);
    let mut first = scores.iter().filter(|(_, n)| *n == best);
    match (best, first.next(), first.next()) {
        (2.., Some((domain, _)), None) => *domain,
        _ => Domain::General,
    }
}

/// What the other columns tell of a place, and of a length.
struct Ground {
    /// What "lieu" or "pays" alone is the place of.
    place: Target,
    /// "Longitud" is a length, but beside a latitude.
    latitude: bool,
}

impl Ground {
    fn of(columns: &[Suggestion], domain: Domain) -> Self {
        let has = |targets: &[Target]| columns.iter().any(|s| targets.contains(&s.target));
        let latitude = has(&[Target::Latitude]);
        let place = if has(&[Target::FindDate, Target::Finder]) {
            Target::FindPlace
        } else if domain == Domain::Museum && !latitude && !has(&[Target::Coordinates]) {
            Target::CreationPlace
        } else {
            Target::PlaceShown
        };
        Self { place, latitude }
    }
}

/// Some names mean another thing in another trade, or beside other columns.
fn adapt(s: &mut Suggestion, domain: Domain, ground: &Ground) {
    if ground.latitude && s.target == Target::Length && is_longitude(&s.path) {
        s.target = Target::Longitude;
        s.examples.clear();
    }
    let hint = s.confidence == Confidence::Doubtful && s.reason == Reason::Name;
    let found = ground.place == Target::FindPlace && s.target == Target::PlaceShown;
    if hint && (found || s.target == Target::CreationPlace) {
        s.target = ground.place;
    }
    let own = known_words(&s.path);
    let is = |names: &[&str]| own.len() == 1 && names.contains(&own[0].as_str());
    // In German, a shelfmark or a signature.
    if domain == Domain::Museum && is(&["signatur"]) {
        (s.target, s.confidence) = (Target::Inscription, Confidence::Doubtful);
    }
    // The year of a plant is that of its gathering.
    let year = is(&["year", "annee", "jahr", "ano", "anno", "jaar"]);
    if ground.place == Target::FindPlace && s.target == Target::CreationDate && year {
        (s.target, s.confidence) = (Target::FindDate, Confidence::Doubtful);
    }
    s.target = match (domain, s.target) {
        (Domain::Library, Target::Collection) if is(&["collection"]) => Target::Series,
        (Domain::Library, Target::CreationDate) if is(&["date", "annee", "year", "jahr"]) => {
            Target::PublicationDate
        }
        (Domain::Photo, Target::CreationDate) if is(&["date"]) => Target::CaptureDate,
        (Domain::Photo, Target::Creator) if is(&["auteur", "author", "creator"]) => {
            Target::Photographer
        }
        (_, target) => target,
    };
}

/// A record is called something: when no name says which column does, the first
/// that differs from row to row and is made of words may.
fn entitle(columns: &mut [Suggestion], cells: &HashMap<&str, Vec<&str>>) {
    let titled = |s: &Suggestion| {
        let named = [Target::Title, Target::AlternativeTitle, Target::Description];
        named.contains(&s.target)
    };
    if columns.iter().any(titled) {
        return;
    }
    // Names of people have no common word: they are not proposed.
    let common = |w: &str| w.len() > 3 && w.chars().all(char::is_lowercase);
    let is_title = |v: &str| {
        let words = v
            .split_whitespace()
            .filter(|w| w.chars().any(char::is_alphabetic));
        let reaches = values::is_email(v) || values::is_phone(v);
        !ids::is_web(v)
            && !reaches
            && v.len() < 200
            && words.count() > 2
            && v.split_whitespace().any(common)
    };
    let found = columns.iter_mut().find(|s| {
        let values = Values(cells.get(s.path.as_str()).cloned().unwrap_or_default());
        s.confidence == Confidence::None
            && !s.asked
            && values.0.len() > 2
            && values.distinct() >= 70
            && values.share(is_title) >= 60
    });
    if let Some(s) = found {
        (s.target, s.confidence, s.reason) = (Target::Title, Confidence::Doubtful, Reason::Values);
    }
}

/// One column at most for what a record has once: the best named, then the
/// first.
fn settle(columns: &mut [Suggestion]) {
    let whole = |s: &Suggestion| {
        let own: BTreeSet<String> = known_words(&s.path).into_iter().collect();
        let mut entries = DICTIONARY.entries.iter();
        let named = entries.any(|e| e.target == s.target && e.words == own);
        (named, s.reason == Reason::NameAndValues)
    };
    // A number named as that of something is one of the others.
    let keyed = |s: &Suggestion| s.target == Target::Id && s.confidence == Confidence::Sure;
    let mut keyed = columns.iter().any(keyed);
    for s in columns.iter_mut() {
        if s.target == Target::Id && s.confidence == Confidence::Doubtful {
            if keyed || s.reason != Reason::NameAndValues {
                s.target = Target::OtherIdentifier;
            }
            keyed = true;
        }
    }
    let mut held: HashMap<Target, usize> = HashMap::new();
    for i in 0..columns.len() {
        let target = columns[i].target;
        if !target.is_single() || columns[i].confidence != Confidence::Sure {
            continue;
        }
        let loser = match held.get(&target) {
            None => {
                held.insert(target, i);
                continue;
            }
            Some(&other) if whole(&columns[i]) > whole(&columns[other]) => {
                held.insert(target, i);
                other
            }
            Some(_) => i,
        };
        let s = &mut columns[loser];
        s.confidence = Confidence::Doubtful;
        s.target = match target {
            Target::Id => Target::OtherIdentifier,
            Target::Title => Target::AlternativeTitle,
            other => other,
        };
    }
}
