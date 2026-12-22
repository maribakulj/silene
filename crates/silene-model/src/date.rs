//! Dates as catalogues write them.
//!
//! A [`DateSpan`] always keeps the source's text. Its bounds come from the
//! source when it gives them; [`DateSpan::parse`] computes them otherwise, by
//! a closed grammar in French, English and the German of LIDO exports. What
//! the grammar does not recognise stays text: it abstains, it never guesses.
//!
//! Years are signed and astronomical: 1 BC is 0, 500 BC is -499.

use crate::{Certainty, Text};
use serde::{Deserialize, Serialize};

/// A year, a month or a day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Point {
    pub year: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub month: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub day: Option<u8>,
}

impl Point {
    pub fn year(year: i32) -> Self {
        Self {
            year,
            month: None,
            day: None,
        }
    }

    /// `None` for a day that does not exist.
    pub fn new(year: i32, month: Option<u8>, day: Option<u8>) -> Option<Self> {
        match (month, day) {
            (None, None) => {}
            (None, Some(_)) => return None,
            (Some(m), d) => {
                let last = days_in(year, m)?;
                if d.is_some_and(|d| d == 0 || d > last) {
                    return None;
                }
            }
        }
        Some(Self { year, month, day })
    }

    /// ISO 8601: `YYYY`, `YYYY-MM`, `YYYY-MM-DD`, with a sign before year 0,
    /// and an optional time that is left out.
    pub fn parse_iso(text: &str) -> Option<Self> {
        let text = text.trim();
        let (sign, rest) = match text.strip_prefix('-') {
            Some(rest) => (-1, rest),
            None => (1, text.strip_prefix('+').unwrap_or(text)),
        };
        let date = rest
            .split_once('T')
            .map_or(rest, |(d, _)| d)
            .trim_end_matches('Z');
        let mut parts = date.split('-');
        let year = parts.next()?;
        if !(3..=6).contains(&year.len()) || !year.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let number = |p: Option<&str>| -> Option<Option<u8>> {
            match p {
                None => Some(None),
                Some(p) if p.len() == 2 => p.parse().ok().map(Some),
                Some(_) => None,
            }
        };
        let (month, day) = (number(parts.next())?, number(parts.next())?);
        if parts.next().is_some() {
            return None;
        }
        Self::new(sign * year.parse::<i32>().ok()?, month, day)
    }

    /// Orders and compares: the first day this point covers.
    pub fn first_key(&self) -> i64 {
        i64::from(self.year) * 10_000
            + i64::from(self.month.unwrap_or(1)) * 100
            + i64::from(self.day.unwrap_or(1))
    }

    /// The last day this point covers.
    pub fn last_key(&self) -> i64 {
        i64::from(self.year) * 10_000
            + i64::from(self.month.unwrap_or(12)) * 100
            + i64::from(self.day.unwrap_or(31))
    }

    /// The same precision in ISO 8601, with at least four digits.
    pub fn to_iso(&self) -> String {
        let sign = if self.year < 0 { "-" } else { "" };
        let mut out = format!("{sign}{:04}", self.year.unsigned_abs());
        if let Some(m) = self.month {
            out.push_str(&format!("-{m:02}"));
        }
        if let Some(d) = self.day {
            out.push_str(&format!("-{d:02}"));
        }
        out
    }

    /// The first day covered, as an ISO 8601 day (for `xsd:dateTime`).
    pub fn first_day(&self) -> Point {
        Point {
            year: self.year,
            month: Some(self.month.unwrap_or(1)),
            day: Some(self.day.unwrap_or(1)),
        }
    }

    /// The last day covered.
    pub fn last_day(&self) -> Point {
        let month = self.month.unwrap_or(12);
        let day = self.day.or(days_in(self.year, month)).unwrap_or(31);
        Point {
            year: self.year,
            month: Some(month),
            day: Some(day),
        }
    }
}

fn days_in(year: i32, month: u8) -> Option<u8> {
    let leap = year.rem_euclid(4) == 0 && (year.rem_euclid(100) != 0 || year.rem_euclid(400) == 0);
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => Some(31),
        4 | 6 | 9 | 11 => Some(30),
        2 => Some(if leap { 29 } else { 28 }),
        _ => None,
    }
}

/// When something happened, as the source says it and as a search compares it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DateSpan {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub begin: Option<Point>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<Point>,
    /// "vers", "ca.": the bounds are the date named, not a margin around it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub approximate: bool,
    /// [`Certainty::Derived`] when the grammar computed the bounds.
    #[serde(default, skip_serializing_if = "Certainty::is_stated")]
    pub certainty: Certainty,
}

impl DateSpan {
    /// Bounds the source itself gives.
    pub fn stated(display: Option<Text>, begin: Option<Point>, end: Option<Point>) -> Self {
        Self {
            display,
            begin,
            end,
            ..Self::default()
        }
    }

    /// Reads a date as text. The text is always kept.
    pub fn parse(text: impl Into<Text>) -> Self {
        let text: Text = text.into();
        let mut out = parse(&text.value).unwrap_or_default();
        out.display = Some(text);
        out
    }

    /// Fills missing bounds from the displayed text; keeps those given.
    pub fn completed(mut self) -> Self {
        if self.begin.is_none()
            && self.end.is_none()
            && let Some(read) = self.display.as_ref().and_then(|d| parse(&d.value))
        {
            self = Self {
                display: self.display,
                ..read
            };
        }
        self
    }

    pub fn has_bounds(&self) -> bool {
        self.begin.is_some() || self.end.is_some()
    }

    /// The text to show: the source's, else the bounds.
    pub fn show(&self) -> String {
        if let Some(d) = &self.display {
            return d.value.clone();
        }
        match (&self.begin, &self.end) {
            (Some(b), Some(e)) if b == e => b.to_iso(),
            (b, e) => {
                let iso = |p: &Option<Point>| p.map(|p| p.to_iso()).unwrap_or_default();
                format!("{}/{}", iso(b), iso(e))
            }
        }
    }
}

const CIRCA: &[&str] = &[
    "vers ",
    "environ ",
    "env. ",
    "env ",
    "circa ",
    "ca. ",
    "ca ",
    "ca.",
    "c. ",
    "c.",
    "about ",
    "around ",
    "um ",
    "approximately ",
    "probablement vers ",
];
const BEFORE: &[&str] = &[
    "avant ",
    "before ",
    "ante ",
    "vor ",
    "jusqu'en ",
    "until ",
    "au plus tard en ",
];
const AFTER: &[&str] = &[
    "apres ",
    "after ",
    "post ",
    "nach ",
    "depuis ",
    "since ",
    "a partir de ",
    "from ",
];
const BC: &[&str] = &[
    " avant jesus-christ",
    " avant j.-c.",
    " avant j-c",
    " av. j.-c.",
    " av. j-c.",
    " av. j.c.",
    " av. j. c.",
    " av jc",
    " av. jc",
    " av j.-c.",
    " bce",
    " b.c.e.",
    " bc",
    " b.c.",
    " v. chr.",
    " v.chr.",
    " avant notre ere",
    " av. n. e.",
];
const AD: &[&str] = &[
    " apres jesus-christ",
    " apres j.-c.",
    " ap. j.-c.",
    " ap. j-c.",
    " ap. j.c.",
    " ap jc",
    " ap. jc",
    " ce",
    " c.e.",
    " ad",
    " a.d.",
    " n. chr.",
    " n.chr.",
    " de notre ere",
];
const NO_DATE: &[&str] = &[
    "s.d.",
    "s. d.",
    "sans date",
    "n.d.",
    "undated",
    "inconnue",
    "unknown",
    "o.j.",
];
const MONTHS: &[(&str, u8)] = &[
    ("janvier", 1),
    ("january", 1),
    ("januar", 1),
    ("janv.", 1),
    ("jan.", 1),
    ("jan", 1),
    ("fevrier", 2),
    ("february", 2),
    ("februar", 2),
    ("fevr.", 2),
    ("feb.", 2),
    ("feb", 2),
    ("mars", 3),
    ("march", 3),
    ("marz", 3),
    ("mar.", 3),
    ("mar", 3),
    ("avril", 4),
    ("april", 4),
    ("avr.", 4),
    ("apr.", 4),
    ("apr", 4),
    ("mai", 5),
    ("may", 5),
    ("juin", 6),
    ("june", 6),
    ("juni", 6),
    ("jun", 6),
    ("juillet", 7),
    ("july", 7),
    ("juli", 7),
    ("juil.", 7),
    ("jul", 7),
    ("aout", 8),
    ("august", 8),
    ("aug.", 8),
    ("aug", 8),
    ("septembre", 9),
    ("september", 9),
    ("sept.", 9),
    ("sep.", 9),
    ("sept", 9),
    ("sep", 9),
    ("octobre", 10),
    ("october", 10),
    ("oktober", 10),
    ("oct.", 10),
    ("oct", 10),
    ("novembre", 11),
    ("november", 11),
    ("nov.", 11),
    ("nov", 11),
    ("decembre", 12),
    ("december", 12),
    ("dezember", 12),
    ("dec.", 12),
    ("dec", 12),
];

/// Lower case without accents, with one kind of dash, quote and space.
fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        let mapped = match c {
            'à' | 'â' | 'ä' | 'á' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' | 'í' => 'i',
            'ô' | 'ö' | 'ó' => 'o',
            'û' | 'ù' | 'ü' | 'ú' => 'u',
            'ç' => 'c',
            '–' | '—' | '−' | '‑' => '-',
            '’' | 'ʼ' => '\'',
            'ᵉ' => 'e',
            c if c.is_whitespace() => ' ',
            c => c,
        };
        if mapped != ' ' || !out.ends_with(' ') {
            out.push(mapped);
        }
    }
    out.trim().to_owned()
}

/// Two years or centuries, both included.
#[derive(Clone, Copy)]
struct Range {
    begin: Point,
    end: Point,
    /// True when the source's text names these very bounds.
    literal: bool,
}

impl Range {
    fn exact(point: Point) -> Self {
        Self {
            begin: point,
            end: point,
            literal: true,
        }
    }

    fn years(begin: i32, end: i32) -> Self {
        Self {
            begin: Point::year(begin),
            end: Point::year(end),
            literal: false,
        }
    }
}

fn parse(text: &str) -> Option<DateSpan> {
    let folded = fold(text);
    if folded.is_empty() || folded.len() > 120 || NO_DATE.contains(&folded.as_str()) {
        return None;
    }
    // Cataloguing brackets and publishers' marks around a year.
    let mut s = folded
        .trim_matches(|c| matches!(c, '[' | ']' | '(' | ')' | ' ' | ';' | ','))
        .to_owned();
    for mark in [
        "cop. ",
        "cop.",
        "c1",
        "©",
        "dl ",
        "d.l. ",
        "impr. ",
        "imprime en ",
        "date ",
        "le ",
        "en ",
        "in ",
    ] {
        if mark == "c1" {
            if s.len() == 5 && s.starts_with(mark) {
                s.remove(0);
            }
        } else if let Some(rest) = s.strip_prefix(mark) {
            s = rest.trim_start().to_owned();
        }
    }
    let doubt = s.ends_with('?') || s.ends_with("(?)");
    let mut s = s
        .trim_end_matches(['?', '(', ')', ' ', ']', '.'])
        .to_owned();
    // The dot belongs to the era ("av. J.-C."), put it back.
    if folded.trim_end_matches([')', ']', ' ']).ends_with('.') && !s.ends_with('.') {
        s.push('.');
    }
    let mut approximate = false;
    if let Some(rest) = strip_any(&s, CIRCA) {
        approximate = true;
        s = rest;
    }
    let build = |begin, end, literal: bool, approximate: bool| {
        let certainty = if doubt {
            Certainty::Uncertain
        } else if literal {
            Certainty::Stated
        } else {
            Certainty::Derived
        };
        Some(DateSpan {
            display: None,
            begin,
            end,
            approximate,
            certainty,
        })
    };
    if let Some(r) = atom(&s) {
        return build(Some(r.begin), Some(r.end), r.literal, approximate);
    }
    if let Some(rest) = strip_any(&s, BEFORE)
        && let Some(r) = atom(&rest)
    {
        return build(None, Some(r.end), false, approximate);
    }
    if let Some((a, b)) = split_range(&s) {
        let (a, circa_a) = strip_any(&a, CIRCA).map_or((a.clone(), false), |r| (r, true));
        let (b, circa_b) = strip_any(&b, CIRCA).map_or((b.clone(), false), |r| (r, true));
        if let Some((a, b)) = pair(&a, &b)
            && a.begin.first_key() <= b.end.last_key()
        {
            return build(
                Some(a.begin),
                Some(b.end),
                a.literal && b.literal,
                approximate || circa_a || circa_b,
            );
        }
        return None;
    }
    if let Some(rest) = strip_any(&s, AFTER)
        && let Some(r) = atom(&rest)
    {
        return build(Some(r.begin), None, false, approximate);
    }
    None
}

fn strip_any(s: &str, prefixes: &[&str]) -> Option<String> {
    prefixes
        .iter()
        .find_map(|p| s.strip_prefix(p))
        .map(|r| r.trim().to_owned())
        .filter(|r| !r.is_empty())
}

fn split_range(s: &str) -> Option<(String, String)> {
    for (open, middle) in [
        ("entre ", " et "),
        ("between ", " and "),
        ("de ", " a "),
        ("du ", " au "),
        ("from ", " to "),
        ("zwischen ", " und "),
    ] {
        if let Some((a, b)) = s.strip_prefix(open).and_then(|r| r.split_once(middle)) {
            return Some((a.trim().to_owned(), b.trim().to_owned()));
        }
    }
    for middle in [
        " - ", " a ", " to ", " bis ", " / ", " au ", " et ", " and ",
    ] {
        if let Some((a, b)) = s.split_once(middle)
            && !b.contains(middle)
        {
            return Some((a.trim().to_owned(), b.trim().to_owned()));
        }
    }
    // "1871-1874", "1914-18", "17e-18e siecle", "1880/1890": one separator
    // between a digit or an ordinal and a digit or a numeral.
    for sep in ['-', '/'] {
        let mut found = s.char_indices().filter(|(i, c)| {
            *c == sep
                && *i > 0
                && s[i + 1..].starts_with(|c: char| c.is_ascii_digit() || "ivx".contains(c))
        });
        if let (Some((i, _)), None) = (found.next(), found.next()) {
            return Some((s[..i].trim().to_owned(), s[i + 1..].trim().to_owned()));
        }
    }
    None
}

/// Both ends of a range: the second may complete the first ("17e-18e siecle",
/// "500-450 av. J.-C.") or be cut short ("1914-18").
fn pair(a: &str, b: &str) -> Option<(Range, Range)> {
    if a.len() == 4 && b.len() == 2 && [a, b].iter().all(|s| s.bytes().all(|c| c.is_ascii_digit()))
    {
        let year: i32 = format!("{}{b}", &a[..2]).parse().ok()?;
        return Some((atom(a)?, Range::exact(Point::year(year))));
    }
    let right = atom(b)?;
    let era = BC.iter().find(|e| b.ends_with(*e));
    let a_has_era = BC.iter().chain(AD).any(|e| a.ends_with(e));
    let mut left = a.to_owned();
    if b.contains("siecle") && !a.contains("siecle") {
        left.push_str(" siecle");
    } else if b.contains("century") && !a.contains("century") {
        left.push_str(" century");
    } else if b.contains("jahrhundert") && !a.contains("jahrhundert") {
        left.push_str(" jahrhundert");
    }
    if let (Some(era), false) = (era, a_has_era) {
        left.push_str(era);
    }
    // "12 mars - 4 avril 1880": the year stands once.
    let left = atom(&left).or_else(|| {
        let year = b
            .rsplit(' ')
            .next()
            .filter(|y| y.len() == 4 && y.bytes().all(|c| c.is_ascii_digit()))?;
        atom(&format!("{a} {year}"))
    })?;
    Some((left, right))
}

fn atom(s: &str) -> Option<Range> {
    let s = s.trim();
    if let Some(p) = Point::parse_iso(s) {
        // "0500" and "-0500" are ISO years; a bare "500" is a year too.
        return Some(Range::exact(p));
    }
    for era in BC {
        if let Some(rest) = s.strip_suffix(era) {
            let rest = rest.trim();
            if let Ok(year) = rest.parse::<i32>() {
                return (year > 0).then(|| Range {
                    literal: true,
                    ..Range::years(1 - year, 1 - year)
                });
            }
            return century(rest, true);
        }
    }
    let s = AD
        .iter()
        .find_map(|era| s.strip_suffix(era))
        .unwrap_or(s)
        .trim();
    if s.bytes().all(|b| b.is_ascii_digit()) && (1..=4).contains(&s.len()) {
        // One or two digits alone are a day, a month, a century: abstain.
        return if s.len() >= 3 {
            s.parse().ok().map(|y| Range::exact(Point::year(y)))
        } else {
            None
        };
    }
    decade(s)
        .or_else(|| century(s, false))
        .or_else(|| day_or_month(s))
}

fn decade(s: &str) -> Option<Range> {
    let digits = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
    let base = s
        .strip_prefix("annees ")
        .or_else(|| s.strip_prefix("les annees "))
        .or_else(|| s.strip_suffix('s'))
        .or_else(|| s.strip_suffix("er jahre"));
    if let Some(y) = base
        && y.len() == 4
        && digits(y)
        && y.ends_with('0')
    {
        let year: i32 = y.parse().ok()?;
        return Some(Range::years(year, year + 9));
    }
    // Cataloguers' unknown digits: "189-", "18--", "19..".
    let known = s.trim_end_matches(['-', '.', '?']);
    if s.len() == 4 && digits(known) {
        let start: i32 = known.parse().ok()?;
        match known.len() {
            3 => return Some(Range::years(start * 10, start * 10 + 9)),
            2 => return Some(Range::years(start * 100, start * 100 + 99)),
            _ => {}
        }
    }
    None
}

fn roman(s: &str) -> Option<i32> {
    let value = |c| match c {
        'i' => Some(1),
        'v' => Some(5),
        'x' => Some(10),
        _ => None,
    };
    let digits: Vec<i32> = s.chars().map(value).collect::<Option<_>>()?;
    let mut total = 0;
    for (i, d) in digits.iter().enumerate() {
        total += if digits.get(i + 1).is_some_and(|n| n > d) {
            -d
        } else {
            *d
        };
    }
    // Only the canonical writing of 1 to 21.
    const ROMAN: [&str; 21] = [
        "i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x", "xi", "xii", "xiii", "xiv",
        "xv", "xvi", "xvii", "xviii", "xix", "xx", "xxi",
    ];
    (ROMAN.get(usize::try_from(total).ok()?.checked_sub(1)?) == Some(&s)).then_some(total)
}

fn ordinal(s: &str) -> Option<i32> {
    let s = s.trim();
    for suffix in ["eme", "ere", "er", "re", "nd", "st", "rd", "th", "e", "."] {
        if let Some(n) = s.strip_suffix(suffix) {
            if let Ok(n) = n.parse::<i32>() {
                return Some(n);
            }
            if let Some(n) = roman(n) {
                return Some(n);
            }
        }
    }
    roman(s).or_else(|| s.parse().ok()).or(match s {
        "premier" | "premiere" | "first" => Some(1),
        "deuxieme" | "second" | "seconde" => Some(2),
        "troisieme" | "third" => Some(3),
        "quatrieme" | "fourth" => Some(4),
        "dernier" | "derniere" | "last" => Some(-1),
        _ => None,
    })
}

fn century(s: &str, before_christ: bool) -> Option<Range> {
    let s = s
        .replace("siecles", "siecle")
        .replace("centuries", "century")
        .replace("s.", "siecle")
        .replace("jh.", "jahrhundert");
    let body = ["siecle", "century", "jahrhundert"]
        .iter()
        .find_map(|w| s.trim().strip_suffix(w))?
        .trim();
    let body = body.strip_suffix(" du").unwrap_or(body);
    // (part, of how many)
    let mut slice: Option<(i32, i32)> = None;
    let mut number = body.to_owned();
    for (word, of) in [
        ("quart", 4),
        ("quarter", 4),
        ("tiers", 3),
        ("third", 3),
        ("moitie", 2),
        ("half", 2),
        ("viertel", 4),
        ("halfte", 2),
    ] {
        let spaced = format!(" {word} ");
        if let Some((which, rest)) = body.split_once(&spaced) {
            let which = ordinal(which.trim_start_matches("the ").trim_start_matches("le "))?;
            slice = Some((if which == -1 { of } else { which }, of));
            number = rest.to_owned();
            break;
        }
    }
    if slice.is_none() {
        for (words, part) in [
            (&["debut ", "early ", "anfang "][..], 1),
            (&["milieu ", "middle ", "mid ", "mid-", "mitte "][..], 2),
            (&["fin ", "late ", "end of ", "ende "][..], 3),
        ] {
            if let Some(rest) = strip_any(body, words) {
                slice = Some((part, 3));
                number = rest;
                break;
            }
        }
    }
    let mut number = number.trim();
    for lead in ["du ", "de ", "of the ", "of ", "the ", "le ", "au ", "des "] {
        number = number.strip_prefix(lead).unwrap_or(number).trim();
    }
    let n = ordinal(number).filter(|n| (1..=21).contains(n))?;
    let first = if before_christ {
        1 - n * 100
    } else {
        (n - 1) * 100 + 1
    };
    let (from, to) = match slice {
        None => (0, 99),
        Some((k, 3)) => match k {
            1 => (0, 32),
            2 => (33, 65),
            3 => (66, 99),
            _ => return None,
        },
        Some((k, of)) if (1..=of).contains(&k) => ((k - 1) * 100 / of, k * 100 / of - 1),
        Some(_) => return None,
    };
    Some(Range::years(first + from, first + to))
}

fn day_or_month(s: &str) -> Option<Range> {
    let month = |w: &str| MONTHS.iter().find(|(n, _)| *n == w).map(|(_, m)| *m);
    let day = |w: &str| {
        w.trim_end_matches(['.', ','])
            .trim_end_matches("er")
            .trim_end_matches("th")
            .parse::<u8>()
            .ok()
    };
    let year = |w: &str| (w.len() == 4).then(|| w.parse::<i32>().ok()).flatten();
    let words: Vec<&str> = s.split([' ', ',']).filter(|w| !w.is_empty()).collect();
    let point = match words[..] {
        [m, y] => Point::new(year(y)?, Some(month(m)?), None),
        [d, m, y] if month(m).is_some() => Point::new(year(y)?, month(m), Some(day(d)?)),
        [m, d, y] => Point::new(year(y)?, Some(month(m)?), Some(day(d)?)),
        [one] => {
            let parts: Vec<&str> = one.split(['/', '.']).collect();
            let [a, b, y] = parts[..] else { return None };
            let (a, b, y) = (a.parse::<u8>().ok()?, b.parse::<u8>().ok()?, year(y)?);
            return match (a, b) {
                // Day first or month first cannot be told apart: keep the year.
                (1..=12, 1..=12) if a != b => Some(Range::years(y, y)),
                (_, 1..=12) => Point::new(y, Some(b), Some(a)).map(Range::exact),
                (1..=12, _) => Point::new(y, Some(a), Some(b)).map(Range::exact),
                _ => None,
            };
        }
        _ => None,
    };
    point.map(Range::exact)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(text: &str) -> (Option<String>, Option<String>) {
        let d = DateSpan::parse(text);
        assert_eq!(
            d.display.as_ref().map(|t| t.value.as_str()),
            Some(text),
            "the text is kept"
        );
        (d.begin.map(|p| p.to_iso()), d.end.map(|p| p.to_iso()))
    }

    #[track_caller]
    fn check(text: &str, begin: &str, end: &str) {
        let some = |s: &str| (!s.is_empty()).then(|| s.to_owned());
        assert_eq!(bounds(text), (some(begin), some(end)), "{text}");
    }

    #[test]
    fn years_and_ranges() {
        check("1861", "1861", "1861");
        check("[1861]", "1861", "1861");
        check("cop. 1999", "1999", "1999");
        check("©1999", "1999", "1999");
        check("1871 - 1874", "1871", "1874");
        check("1871–1874", "1871", "1874");
        check("1914-18", "1914", "1918");
        check("entre 1850 et 1860", "1850", "1860");
        check("between 1850 and 1860", "1850", "1860");
        check("vers 1880", "1880", "1880");
        check("ca. 1668 - 1670", "1668", "1670");
        check("ca. 1890 - ca. 1917", "1890", "1917");
        check("avant 1900", "", "1900");
        check("après 1900", "1900", "");
        check("1880s", "1880", "1889");
        check("années 1880", "1880", "1889");
        check("189-?", "1890", "1899");
        check("18--", "1800", "1899");
    }

    #[test]
    fn before_our_era() {
        check("500 av. J.-C.", "-0499", "-0499");
        check("1 BC", "0000", "0000");
        check("500-450 av. J.-C.", "-0499", "-0449");
        check("-0500", "-0500", "-0500");
        check("Ve siècle av. J.-C.", "-0499", "-0400");
        check("5th century BC", "-0499", "-0400");
        check("1er quart du 5e siècle av. J.-C.", "-0499", "-0475");
    }

    #[test]
    fn centuries() {
        check("19e siècle", "1801", "1900");
        check("XIXe siècle", "1801", "1900");
        check("XIXᵉ siècle", "1801", "1900");
        check("4e quart 19e siècle", "1876", "1900");
        check("4e quart du XIXe siècle", "1876", "1900");
        check("1ère moitié 18e siècle", "1701", "1750");
        check("2nd half of the 18th century", "1751", "1800");
        check("late 18th century", "1767", "1800");
        check("17e-18e siècle", "1601", "1800");
        check("XVIIe - XVIIIe siècle", "1601", "1800");
        check("dernier quart du 16e siècle", "1576", "1600");
        check("18. Jahrhundert", "1701", "1800");
    }

    #[test]
    fn months_and_days() {
        check("mars 1880", "1880-03", "1880-03");
        check("12 mars 1880", "1880-03-12", "1880-03-12");
        check("March 12, 1880", "1880-03-12", "1880-03-12");
        check("1er août 1944", "1944-08-01", "1944-08-01");
        check("25/12/1944", "1944-12-25", "1944-12-25");
        check("03/04/1944", "1944", "1944");
        check("12 mars - 4 avril 1880", "1880-03-12", "1880-04-04");
        check("1880-02-29", "1880-02-29", "1880-02-29");
    }

    #[test]
    fn abstains() {
        for text in [
            "",
            "s.d.",
            "époque Louis XV",
            "12",
            "1881-02-30",
            "règne de Ramsès II",
            "1900-1800",
            "99/99/1900",
            "avant",
            "vers",
            "19.12",
            "XXXe siècle",
            "siècle",
        ] {
            assert!(
                !DateSpan::parse(text).has_bounds(),
                "{text}: {:?}",
                DateSpan::parse(text)
            );
        }
    }

    #[test]
    fn says_how_it_knows() {
        assert_eq!(DateSpan::parse("1861").certainty, Certainty::Stated);
        assert_eq!(DateSpan::parse("1861 ?").certainty, Certainty::Uncertain);
        assert_eq!(DateSpan::parse("19e siècle").certainty, Certainty::Derived);
        assert!(DateSpan::parse("vers 1880").approximate);
        let given = DateSpan::stated(Some("vers 1880".into()), Some(Point::year(1875)), None);
        assert_eq!(given.clone().completed(), given, "the source's bounds win");
    }

    #[test]
    fn keys_order_across_year_zero() {
        let keys: Vec<i64> = ["-0499", "-0001", "0000", "0001", "1861"]
            .iter()
            .map(|s| Point::parse_iso(s).unwrap().first_key())
            .collect();
        assert!(keys.is_sorted_by(|a, b| a < b), "{keys:?}");
        assert!(Point::year(-1).last_key() < Point::year(0).first_key());
    }

    #[test]
    fn never_panics_on_odd_text() {
        for text in [
            "é-é",
            "€-1",
            "’",
            "1-",
            "-",
            "--",
            "0",
            "c1",
            "c1é99",
            "du a",
            "1e quart",
            "ᵉ",
            "e siècle",
            "18é-",
        ] {
            let _ = DateSpan::parse(text);
        }
    }
}
