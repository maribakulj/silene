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
    collections::{BTreeSet, HashMap, HashSet},
    sync::LazyLock,
};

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
                words: words(bare),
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

/// Words that name nothing by themselves.
const EMPTY: &[&str] = &[
    "a", "au", "aux", "d", "da", "das", "de", "del", "della", "dello", "den", "der", "des", "di",
    "die", "do", "du", "e", "el", "en", "et", "for", "het", "in", "l", "la", "las", "le", "les",
    "los", "of", "par", "pour", "the", "to", "und", "van", "von", "y", "zu", "zum", "zur",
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
    "bio",
    "biographie",
    "biography",
    "gender",
    "id",
    "nationalite",
    "nationality",
    "role",
    "sexe",
    "sort",
    "suffix",
    "typ",
    "type",
    "ulan",
    "uri",
    "url",
    "viaf",
    "wikidata",
];
/// Empty words that mean something at the end of a name: "Datum von", "part of".
const LAST: &[&str] = &["of", "to", "van", "von"];
/// "N°", in the languages of the catalogues.
const NUMBER: &[&str] = &[
    "n", "nbr", "ndeg", "no", "nr", "nro", "num", "number", "numero", "nummer",
];

/// The words of a name, folded, in the singular, its own numbers left out.
fn words(name: &str) -> BTreeSet<String> {
    let mut spaced = String::with_capacity(name.len() + 8);
    let mut before = ' ';
    for c in name.replace('ß', "ss").chars() {
        // "objectNumber", "auteur1"
        let hump = c.is_uppercase() && before.is_lowercase();
        if hump || c.is_ascii_digit() != before.is_ascii_digit() {
            spaced.push(' ');
        }
        spaced.push(c);
        before = c;
    }
    let folded = fold(&spaced);
    let mut parts: Vec<&str> = folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !w.bytes().all(|b| b.is_ascii_digit()))
        .collect();
    let last = parts.pop_if(|w| LAST.contains(w));
    parts.retain(|w| !EMPTY.contains(w));
    parts.extend(last);
    parts.into_iter().map(single).collect()
}

/// The singular of a word, and one word for all the "numbers".
fn single(word: &str) -> String {
    match word.strip_suffix(['s', 'x']) {
        _ if NUMBER.contains(&word) => "number",
        // In the French databases, those who wrote the notice.
        _ if word == "noms" => word,
        Some(single) if single.len() > 2 && !single.ends_with('s') => single,
        _ => word,
    }
    .to_owned()
}

/// The words of a name, those written as one apart: "displaydate".
fn known_words(name: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for word in words(name) {
        let known = |w: &str| DICTIONARY.knows(w) || NEUTRAL.contains(&w);
        let mut cuts = word.char_indices().skip(3).map(|(i, _)| word.split_at(i));
        let halves = cuts
            .find_map(|(a, b)| {
                let (a, b) = (single(a), single(b));
                (known(&a) && known(&b)).then_some([a, b])
            })
            .filter(|_| !known(&word));
        match halves {
            Some(halves) => out.extend(halves),
            None => {
                out.insert(word);
            }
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
}

/// The reading of one name, sensitive ones first unless another is exact and
/// longer ("conditions d'utilisation" are not a condition report).
fn by_name(name: &str) -> Option<Match> {
    let own = known_words(name);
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
            let exact = more.clone().all(|w| NEUTRAL.contains(&w.as_str()));
            let is_sensitive = entry.target.is_sensitive();
            if !is_sensitive && more.any(|w| FEATURES.contains(&w.as_str())) {
                continue;
            }
            let found = Match {
                target: entry.target,
                sure: is_sensitive || (exact && !entry.doubtful),
                size: entry.words.len() * 2 + usize::from(entry.words == own),
            };
            let best = match is_sensitive {
                true => &mut sensitive,
                false => &mut plain,
            };
            let rank = |m: &Match| (m.size, m.sure);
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
        Target::Isbn => values.share(|v| ids::isbn(v).is_some()),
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
        t if t.is_measure() => values.share(|v| self::values::measure(v).is_some()),
        t if t.is_date() => {
            values.share(|v| DateSpan::parse(self::values::bare_date(v)).has_bounds())
        }
        _ => return None,
    })
}

/// What the values alone tell of a column whose name says nothing.
fn by_values(values: &Values) -> Option<Target> {
    type Test = fn(&str) -> bool;
    let tests: [(Target, Test); 8] = [
        (Target::Isbn, |v| ids::isbn(v).is_some()),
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
        (Target::Dimensions, is_sized),
    ];
    let found = tests.into_iter().find(|(_, test)| values.share(test) >= 90);
    found.map(|(target, _)| target)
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
        held.extend(values.iter().map(|v| v.trim()).filter(|v| !v.is_empty()));
    }
    let mut columns: Vec<Suggestion> = order
        .into_iter()
        .map(|path| column(path, &Values(cells.remove(path).unwrap_or_default())))
        .collect();
    let domain = hint.unwrap_or_else(|| domain_of(&columns));
    for suggestion in &mut columns {
        adapt(suggestion, domain);
    }
    settle(&mut columns);
    let mut deciding = columns.iter().filter(|s| s.target == Target::Visibility);
    let public_values = match (deciding.next(), deciding.next()) {
        (Some(only), None) => only.public_values.clone(),
        _ => Vec::new(),
    };
    Proposal {
        domain,
        columns,
        public_values,
    }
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
            } else if t == Target::Id {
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
        target = by_values(values);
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

/// Some names mean another thing in another trade.
fn adapt(s: &mut Suggestion, domain: Domain) {
    let own = known_words(&s.path);
    let is = |names: &[&str]| own.len() == 1 && names.iter().any(|n| own.contains(*n));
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

/// One column at most for what a record has once: the best named, then the
/// first.
fn settle(columns: &mut [Suggestion]) {
    let whole = |s: &Suggestion| {
        let own = known_words(&s.path);
        let mut entries = DICTIONARY.entries.iter();
        let named = entries.any(|e| e.target == s.target && e.words == own);
        (named, s.reason == Reason::NameAndValues)
    };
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
