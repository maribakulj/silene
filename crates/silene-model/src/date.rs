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

/// After it, a year is of another calendar, or stands for none ("9999").
const LAST_YEAR: i32 = 2200;

impl DateSpan {
    /// Bounds the source itself gives.
    pub fn stated(display: Option<Text>, begin: Option<Point>, end: Option<Point>) -> Self {
        let known = |p: &Point| p.year <= LAST_YEAR;
        let (begin, end) = (begin.filter(known), end.filter(known));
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
        let read = parse(&text.value).unwrap_or_default();
        Self {
            approximate: read.approximate,
            certainty: read.certainty,
            ..Self::stated(Some(text), read.begin, read.end)
        }
    }

    /// Fills missing bounds from the displayed text; keeps those given.
    pub fn completed(mut self) -> Self {
        if self.begin.is_none()
            && self.end.is_none()
            && let Some(display) = self.display.take()
        {
            self = Self::parse(display);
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
    "c ",
    "about ",
    "around ",
    "um ",
    "approximately ",
];
const DOUBT: &[&str] = &["?", "probablement ", "probably ", "likely ", "wohl "];
const BEFORE: &[&str] = &[
    "avant ",
    "before ",
    "ante ",
    "vor ",
    "jusqu'en ",
    "until ",
    "au plus tard en ",
    "non post ",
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
    "non ante ",
];
/// Written before a year without changing it.
const MARKS: &[&str] = &[
    "cop. ",
    "cop.",
    "©",
    "dl ",
    "d.l. ",
    "impr. ",
    "imprime en ",
    "publie en ",
    "published ",
    "date ",
    "le ",
    "en ",
    "in ",
];
/// Eras, without their last dot.
const BC: &[&str] = &[
    " avant jesus-christ",
    " avant j.-c",
    " avant j-c",
    " avant j.c",
    " avant jc",
    " av. j.-c",
    " av. j-c",
    " av. j.c",
    " av. j. c",
    " av jc",
    " av. jc",
    " av j.-c",
    " av j.c",
    " bce",
    " b.c.e",
    " bc",
    " b.c",
    " v. chr",
    " v.chr",
    " avant notre ere",
    " av. n. e",
];
const AD: &[&str] = &[
    " apres jesus-christ",
    " apres j.-c",
    " apres j.c",
    " ap. j.-c",
    " ap. j-c",
    " ap. j.c",
    " ap jc",
    " ap. jc",
    " ce",
    " c.e",
    " ad",
    " a.d",
    " n. chr",
    " n.chr",
    " de notre ere",
];
const NO_DATE: &[&str] = &[
    "s.d",
    "s. d",
    "sans date",
    "n.d",
    "undated",
    "inconnue",
    "unknown",
    "o.j",
];
/// What may follow a date, after a colon, and leave it the date of the thing.
/// Any other explanation ("date of purchase") makes the grammar abstain.
const HARMLESS: &[&str] = &[
    "date par analyse stylistique",
    "date de l'inscription",
    "date de la fonte",
    "date d'emission",
    "date d'apres la date du deces",
    "date de la mort du modele",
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
    ("jun.", 6),
    ("jun", 6),
    ("juillet", 7),
    ("july", 7),
    ("juli", 7),
    ("juil.", 7),
    ("jul.", 7),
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

/// Lower case without accents, with one kind of dash, quote and space, and
/// without the brackets of cataloguers.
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
            '[' | ']' | '\u{300}'..='\u{36F}' => continue,
            c if c.is_whitespace() => ' ',
            c => c,
        };
        if mapped != ' ' || !out.ends_with(' ') {
            out.push(mapped);
        }
    }
    out.trim().to_owned()
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn is_year(s: &str) -> bool {
    s.len() == 4 && digits(s)
}

/// Two years, months, days or centuries, both included.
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

    /// From the start of one to the end of the other, if they are in order.
    fn between(a: Self, b: Self) -> Option<Self> {
        (a.begin.first_key() <= b.end.last_key()).then_some(Self {
            begin: a.begin,
            end: b.end,
            literal: a.literal && b.literal,
        })
    }
}

/// Which bounds a word around the date leaves.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Both,
    /// "before 1900"
    End,
    /// "after 1900"
    Begin,
}

fn parse(text: &str) -> Option<DateSpan> {
    let folded = fold(text);
    if folded.len() > 120 {
        return None;
    }
    let mut s = without_copyright(trim(&folded));
    let (mut side, mut approximate, mut doubt) = (Side::Both, false, false);
    // Databases write the qualifier last: "1845 : entre", "1650 vers".
    if let Some((date, word)) = s.clone().split_once(" : ") {
        s = match word {
            "debut" | "milieu" | "fin" => format!("{word} {date}"),
            "date de debut" => format!("{date} apres"),
            _ if HARMLESS.contains(&word) => date.to_owned(),
            _ => format!("{date} {word}"),
        };
    }
    if let Some(rest) = s.strip_suffix(", undated") {
        s = rest.to_owned();
    }
    // "Ottoman dynasty (1299-1923), late 16th century"
    if let Some((era, rest)) = s.split_once("), ")
        && era.contains(" dynasty (")
    {
        s = rest.to_owned();
    }
    let mut rest = s.as_str();
    while let Some(bare) = rest.strip_suffix(['?', '(', ')', ' ', ';', ',']) {
        doubt |= rest.ends_with('?');
        rest = bare;
    }
    if let Some((date, word)) = rest.rsplit_once(' ') {
        let (which, circa) = match word {
            "et" | "avant" | "anterieur" => (Side::End, false),
            "entre" | "apres" | "posterieur" => (Side::Begin, false),
            "vers" => (Side::Both, true),
            _ => (Side::Both, false),
        };
        if which != Side::Both || circa {
            (rest, side, approximate) = (date, which, circa);
        }
    }
    let mut rest = trim(rest);
    for mark in MARKS {
        rest = rest.strip_prefix(mark).unwrap_or(rest).trim_start();
    }
    if NO_DATE.contains(&rest) {
        return None;
    }
    if let Some(bare) = strip_any(rest, DOUBT) {
        (rest, doubt) = (bare, true);
    }
    if let Some(bare) = strip_any(rest, CIRCA) {
        (rest, approximate) = (bare, true);
    }
    if let Some(bare) = strip_any(rest, DOUBT) {
        (rest, doubt) = (bare, true);
    }
    let build = |begin, end, literal| {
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
    let halved = |r: Range, side| match side {
        Side::Both => (Some(r.begin), Some(r.end), r.literal),
        Side::End => (None, Some(r.end), false),
        Side::Begin => (Some(r.begin), None, false),
    };
    if let Some(r) = atom(rest) {
        let (begin, end, literal) = halved(r, side);
        return build(begin, end, literal);
    }
    if side != Side::Both {
        return None;
    }
    if let Some(r) = strip_any(rest, BEFORE).and_then(atom) {
        return build(None, Some(r.end), false);
    }
    // "2001-": a series still open.
    if let Some(year) = rest.strip_suffix('-').filter(|y| is_year(y)) {
        return build(atom(year).map(|r| r.begin), None, false);
    }
    if let Some((a, b)) = split_range(rest) {
        let bare = |s: &str| {
            let circa = strip_any(s, CIRCA);
            let known = trim(circa.unwrap_or(s));
            let sure = known.trim_end_matches([' ', '?']);
            (sure.to_owned(), circa.is_some(), sure != known)
        };
        let ((a, circa_a, doubt_a), (b, circa_b, doubt_b)) = (bare(a), bare(b));
        if let Some(r) = pair(&a, &b) {
            approximate |= circa_a || circa_b;
            let certainty = match (doubt || doubt_a || doubt_b, r.literal) {
                (true, _) => Certainty::Uncertain,
                (_, true) => Certainty::Stated,
                _ => Certainty::Derived,
            };
            return Some(DateSpan {
                display: None,
                begin: Some(r.begin),
                end: Some(r.end),
                approximate,
                certainty,
            });
        }
    }
    if let Some(r) = strip_any(rest, AFTER).and_then(atom) {
        return build(Some(r.begin), None, false);
    }
    let r = list(rest)?;
    build(Some(r.begin), Some(r.end), false)
}

/// Without the marks around a date; the dots that stand for unknown digits
/// ("19..", "196.") are kept.
fn trim(s: &str) -> &str {
    let s = s.trim_matches(['(', ')', ' ', ';', ',']);
    let bare = s.trim_end_matches('.');
    let last = s.rsplit([' ', '-', '/', '.']).find(|w| !w.is_empty());
    match last {
        Some(w)
            if digits(w) && (2..=3).contains(&w.len()) && s.len() == bare.len() + 4 - w.len() =>
        {
            s
        }
        _ => bare,
    }
}

/// "c1899" is a copyright year, "1900, c1899" a book of 1900.
fn without_copyright(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('c') {
        let (before, after) = rest.split_at(at);
        let start = out.is_empty() && before.is_empty() || before.ends_with([' ', '-']);
        let year = after.get(1..5).is_some_and(is_year)
            && !after[5..].starts_with(|c: char| c.is_ascii_alphanumeric());
        if start && year {
            let earlier = format!("{out}{before}");
            let earlier = trim(&earlier);
            if is_year(earlier) && !before.ends_with('-') && after.len() == 5 {
                return earlier.to_owned();
            }
            out += before;
        } else {
            out += before;
            out.push('c');
        }
        rest = &after[1..];
    }
    out + rest
}

fn strip_any<'a>(s: &'a str, prefixes: &[&str]) -> Option<&'a str> {
    prefixes
        .iter()
        .find_map(|p| s.strip_prefix(p))
        .map(str::trim)
        .filter(|r| !r.is_empty())
}

fn split_range(s: &str) -> Option<(&str, &str)> {
    for (open, middle) in [
        ("entre ", " et "),
        ("between ", " and "),
        ("de ", " a "),
        ("du ", " au "),
        ("from ", " to "),
        ("zwischen ", " und "),
    ] {
        if let Some((a, b)) = s.strip_prefix(open).and_then(|r| r.split_once(middle)) {
            return Some((a.trim(), b.trim()));
        }
    }
    for middle in [
        " - ", " a ", " to ", " bis ", " / ", " au ", " et ", " and ",
    ] {
        if let Some((a, b)) = s.split_once(middle)
            && !b.contains(middle)
        {
            return Some((a.trim(), b.trim()));
        }
    }
    // "1871-1874", "1914-18", "17e-18e siecle", "1880/1890": the one dash or
    // slash, but for those of "mid-1300s" and "av. j.-c.".
    for sep in ['-', '/'] {
        let mut found = s.char_indices().filter(|(i, c)| {
            let (before, after) = (&s[..*i], &s[i + c.len_utf8()..]);
            let christ = before.ends_with(['.', 'j']) && after.starts_with('c');
            *c == sep && *i > 0 && !before.ends_with("mid") && !christ
        });
        if let (Some((i, _)), None) = (found.next(), found.next()) {
            return Some((s[..i].trim(), s[i + 1..].trim()));
        }
    }
    None
}

/// "1914-18", "1602-4", "925-75", "1840s-50s": an end cut short.
fn completed_end(a: &str, b: &str) -> Option<String> {
    let (year, short) = match (a.strip_suffix('s'), b.strip_suffix('s')) {
        (Some(year), Some(short)) => (year, short),
        (None, None) => (a, b),
        _ => return None,
    };
    if !digits(year) || !digits(short) || !(3..=4).contains(&year.len()) || short.len() > 2 {
        return None;
    }
    let (kept, replaced) = year.split_at(year.len() - short.len());
    (short > replaced).then(|| format!("{kept}{b}"))
}

/// Both ends of a range: the second may complete the first ("17e-18e siecle",
/// "500-450 av. J.-C.") or be cut short.
fn pair(a: &str, b: &str) -> Option<Range> {
    if let Some(b) = completed_end(a, b) {
        return Range::between(atom(a)?, atom(&b)?);
    }
    let right = atom(b)?;
    let mut left = a.to_owned();
    for unit in ["siecle", "century", "jahrhundert"] {
        if b.contains(unit) && !a.contains(unit) && !a.ends_with('s') && !is_year(a) {
            left = format!("{left} {unit}");
        }
    }
    let has_era = |s: &str| BC.iter().chain(AD).any(|e| s.ends_with(e));
    if let Some(era) = BC.iter().find(|e| b.ends_with(*e))
        && !has_era(a)
    {
        left.push_str(era);
    } else if !has_era(a)
        && has_era(b)
        && digits(a)
        && let Ok(year @ 1..=9999) = a.parse()
    {
        return Range::between(Range::exact(Point::year(year)), right);
    }
    Range::between(atom(&left)?, right)
}

/// "1906, 1917-1918": from the first to the last, if each has its year.
fn list(s: &str) -> Option<Range> {
    let mut whole: Option<Range> = None;
    for part in s.split(", ") {
        let part = strip_any(part, CIRCA).unwrap_or(part);
        let part = part.trim_start_matches('?');
        let has_year = part.split(|c: char| !c.is_ascii_digit()).any(is_year);
        let r = atom(part).or_else(|| split_range(part).and_then(|(a, b)| pair(a, b)))?;
        whole = Some(match whole {
            _ if !has_year => return None,
            None => r,
            Some(before) if before.end.first_key() <= r.begin.first_key() => {
                Range::between(before, r)?
            }
            Some(_) => return None,
        });
    }
    whole
}

fn atom(s: &str) -> Option<Range> {
    let s = trim(s);
    if let Some(r) = year_and_two_digits(s) {
        return Some(r);
    }
    if let Some(p) = Point::parse_iso(s) {
        // "0500" and "-0500" are ISO years; a bare "500" is a year too.
        return Some(Range::exact(p));
    }
    for era in BC {
        if let Some(rest) = s.strip_suffix(era) {
            let rest = rest.trim();
            if let Ok(year) = rest.parse::<i32>() {
                return (1..=99_999)
                    .contains(&year)
                    .then(|| Range::exact(Point::year(1 - year)));
            }
            return hundreds(rest, true).or_else(|| century(rest, true));
        }
    }
    let era = AD.iter().find_map(|era| s.strip_suffix(era));
    let s = era.unwrap_or(s).trim();
    // A year read by a spreadsheet: "1795.0".
    let s = s.strip_suffix(".0").filter(|y| y.len() > 2).unwrap_or(s);
    if digits(s) {
        // One or two digits alone are a day, a month, a century: abstain.
        let year = (3..=4).contains(&s.len()) || era.is_some() && s.len() <= 4;
        let year = year.then(|| s.parse().ok()).flatten()?;
        return (year > 0).then(|| Range::exact(Point::year(year)));
    }
    republican(s)
        .or_else(|| unknown_digits(s))
        .or_else(|| hundreds(s, false))
        .or_else(|| century(s, false))
        .or_else(|| numeric_day(s))
        .or_else(|| calendar(s))
}

/// "1874/07" is a month and "1914-18" a range; "1900-02" can be both, and
/// 1900 to 1902 holds both.
fn year_and_two_digits(s: &str) -> Option<Range> {
    let (year, two) = s.split_once(['-', '/'])?;
    if !is_year(year) || two.len() != 2 || !digits(two) {
        return None;
    }
    let (from, short) = (year.parse().ok()?, two.parse().ok()?);
    let month = Point::new(from, Some(short), None);
    let to = from / 100 * 100 + i32::from(short);
    match month {
        _ if to > from => Some(Range {
            literal: month.is_none(),
            ..Range::years(from, to)
        }),
        Some(month) => Some(Range::exact(month)),
        None => None,
    }
}

/// "an xii-1803": the imprint gives the common year itself.
fn republican(s: &str) -> Option<Range> {
    let (year, common) = s.strip_prefix("an ")?.split_once(['-', ',', ' '])?;
    roman(year)?;
    let common = common.trim_matches([' ', '(', '-']);
    is_year(common)
        .then(|| common.parse().ok())
        .flatten()
        .map(|y| Range::exact(Point::year(y)))
}

/// Cataloguers' unknown digits: "189-", "18--", "19..".
fn unknown_digits(s: &str) -> Option<Range> {
    let known = s.trim_end_matches(['-', '.', '?']);
    if s.len() != 4 || !digits(known) {
        return None;
    }
    let start: i32 = known.parse().ok()?;
    match known.len() {
        3 => Some(Range::years(start * 10, start * 10 + 9)),
        2 => Some(Range::years(start * 100, start * 100 + 99)),
        _ => None,
    }
}

const EARLY: &[&str] = &["debut ", "early ", "anfang "];
const MIDDLE: &[&str] = &["milieu ", "middle ", "mid ", "mid-", "mitte "];
const LATE: &[&str] = &["fin ", "late ", "end of ", "ende "];

/// "early", "mid", "late": which third, and what it bears on.
fn third(s: &str) -> Option<(i32, &str)> {
    [EARLY, MIDDLE, LATE]
        .iter()
        .zip(1..)
        .find_map(|(words, part)| Some((part, strip_any(s, words)?)))
}

/// The years of a part of a hundred: (part, of how many).
fn part_of_hundred(part: Option<(i32, i32)>) -> Option<(i32, i32)> {
    Some(match part {
        None => (0, 99),
        Some((1, 3)) => (0, 32),
        Some((2, 3)) => (33, 65),
        Some((3, 3)) => (66, 99),
        Some((k, of)) if of != 3 && (1..=of).contains(&k) => ((k - 1) * 100 / of, k * 100 / of - 1),
        Some(_) => return None,
    })
}

/// "1880s", "annees 1880", and "1800s": the hundred years, since English
/// catalogues hardly ever mean the ten, but for the 2000s.
fn hundreds(s: &str, before_christ: bool) -> Option<Range> {
    let (part, body) = slice(s)
        .or_else(|| {
            let (third, rest) = third(s)?;
            Some(((third, 3), rest))
        })
        .map_or((None, s), |(part, rest)| (Some(part), rest));
    let body = body.strip_prefix("les ").unwrap_or(body);
    let french = body.strip_prefix("annees ");
    let english = body.strip_suffix('s').or(body.strip_suffix("er jahre"));
    let year = french.or(english)?;
    if !digits(year) || !(3..=4).contains(&year.len()) || !year.ends_with('0') {
        return None;
    }
    let number: i32 = year.parse().ok()?;
    let (from, to) = match (number % 100, part) {
        (0, _) if french.is_none() && number != 2000 => part_of_hundred(part)?,
        (_, None) => (0, 9),
        (_, Some((1, 3))) => (0, 3),
        (_, Some((2, 3))) => (3, 6),
        (_, Some((3, 3))) => (6, 9),
        _ => return None,
    };
    if before_christ {
        // The 500s BC run from 599 to 500.
        return (number % 100 == 0).then(|| {
            let first = 1 - (number + 99);
            Range::years(first + from, first + to)
        });
    }
    Some(Range::years(number + from, number + to))
}

fn roman(s: &str) -> Option<i32> {
    // Only the canonical writing of 1 to 21.
    const ROMAN: [&str; 21] = [
        "i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x", "xi", "xii", "xiii", "xiv",
        "xv", "xvi", "xvii", "xviii", "xix", "xx", "xxi",
    ];
    ROMAN
        .iter()
        .zip(1..)
        .find(|(r, _)| **r == s)
        .map(|(_, n)| n)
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

const PARTS: [(&str, i32); 8] = [
    ("quarter", 4),
    ("quart", 4),
    ("viertel", 4),
    ("tiers", 3),
    ("third", 3),
    ("moitie", 2),
    ("halfte", 2),
    ("half", 2),
];

/// "second half of the 18th": (2, 2) and what it bears on.
fn slice(s: &str) -> Option<((i32, i32), &str)> {
    let (which, of, rest) = PARTS.iter().find_map(|(word, of)| {
        let (which, rest) = s.split_once(&format!(" {word} "))?;
        Some((which, *of, rest))
    })?;
    let which = ordinal(which.trim_start_matches("the ").trim_start_matches("le "))?;
    Some(((if which == -1 { of } else { which }, of), rest.trim()))
}

fn century(s: &str, before_christ: bool) -> Option<Range> {
    let s = s
        .replace("siecles", "siecle")
        .replace("centuries", "century")
        .replace("s.", "siecle")
        .replace("jh.", "jahrhundert");
    let s = match s.strip_suffix(" s") {
        Some(number) => format!("{number} siecle"),
        None => s,
    };
    // "20e siecle 1ere moitie"
    let s = match s.split_once(" siecle ") {
        Some((number, part)) => format!("{part} {number} siecle"),
        None => s,
    };
    let s = s.trim();
    let (body, span) = ["siecle", "century", "jahrhundert"]
        .iter()
        .find_map(|w| s.strip_suffix(w))
        .map(|body| (body, 100))
        .or_else(|| {
            let words = ["millenaire", "millennium", "jahrtausend"];
            let body = words.iter().find_map(|w| s.strip_suffix(w))?;
            Some((body, 1000))
        })?;
    let body = body.trim();
    let (part, number) = match (slice(body), third(body)) {
        (Some((part, rest)), _) => (Some(part), rest),
        (None, Some((k, rest))) => (Some((k, 3)), rest),
        (None, None) => (None, body),
    };
    let mut number = number;
    for lead in ["du ", "de ", "of the ", "of ", "the ", "le ", "au ", "des "] {
        number = number.strip_prefix(lead).unwrap_or(number).trim();
    }
    let n = ordinal(number).filter(|n| (1..=21).contains(n))?;
    let first = if before_christ {
        1 - n * span
    } else {
        (n - 1) * span + 1
    };
    let (from, to) = match (span, part) {
        (1000, None) => (0, 999),
        (1000, _) => return None,
        _ => part_of_hundred(part)?,
    };
    Some(Range::years(first + from, first + to))
}

/// "25/12/1944", "1898/03/23".
fn numeric_day(s: &str) -> Option<Range> {
    let parts: Vec<&str> = s.split(['/', '.']).collect();
    let [a, b, c] = parts[..] else { return None };
    if ![a, b, c].iter().all(|p| digits(p)) {
        return None;
    }
    if is_year(a) {
        let day = Point::new(
            a.parse().ok()?,
            Some(b.parse().ok()?),
            Some(c.parse().ok()?),
        );
        return day.map(Range::exact);
    }
    let y: i32 = is_year(c).then(|| c.parse().ok()).flatten()?;
    match (a.parse::<u8>().ok()?, b.parse::<u8>().ok()?) {
        // Day first or month first cannot be told apart: keep the year.
        (a @ 1..=12, b @ 1..=12) if a != b => Some(Range::years(y, y)),
        (a, b @ 1..=12) => Point::new(y, Some(b), Some(a)).map(Range::exact),
        (a @ 1..=12, b) => Point::new(y, Some(a), Some(b)).map(Range::exact),
        _ => None,
    }
}

/// One end of a range of days or months, as far as it is written.
#[derive(Default, Clone, Copy)]
struct Partial {
    year: Option<i32>,
    month: Option<u8>,
    day: Option<u8>,
}

/// Dates with the name of a month, in any order, and ranges of them, where
/// what is common is written once: "12 mars - 4 avril 1880", "September 14-16,
/// 1976", "1914 November-December".
fn calendar(s: &str) -> Option<Range> {
    let spaced = s.replace(['-', '&'], " - ").replace(',', " ");
    let mut ends = vec![Partial::default()];
    // How this text orders its parts tells which neighbour completes an end.
    let (mut day_first, mut year_first) = (None, None);
    for word in spaced.split_whitespace() {
        if matches!(word, "-" | "and" | "et" | "to" | "au" | "a" | "bis") {
            ends.push(Partial::default());
            continue;
        }
        let end = ends.last_mut()?;
        let twice = if let Some((_, month)) = MONTHS.iter().find(|(name, _)| *name == word) {
            day_first = day_first.or(Some(end.day.is_some()));
            year_first = year_first.or(Some(end.year.is_some()));
            end.month.replace(*month).is_some()
        } else if is_year(word) {
            end.year.replace(word.parse().ok()?).is_some()
        } else {
            let day = ["er", "th", "st", "nd", "rd", "."]
                .iter()
                .find_map(|suffix| word.strip_suffix(suffix))
                .unwrap_or(word);
            if !digits(day) || day.len() > 2 {
                return None;
            }
            end.day.replace(day.parse().ok()?).is_some()
        };
        if twice {
            return None;
        }
    }
    let (day_first, year_first) = (day_first?, year_first?);
    let near = |i: usize, from_right: bool, of: fn(&Partial) -> Option<i32>| {
        let left = || ends[..i].iter().rev().find_map(of);
        let right = || ends[i + 1..].iter().find_map(of);
        if from_right {
            right().or_else(left)
        } else {
            left().or_else(right)
        }
    };
    let mut points = Vec::with_capacity(ends.len());
    for (i, end) in ends.iter().enumerate() {
        let month = match (end.month, end.day) {
            (None, Some(_)) => {
                let near = near(i, day_first, |p| p.month.map(i32::from));
                near.and_then(|m| u8::try_from(m).ok())
            }
            (month, _) => month,
        };
        let year = end.year.or_else(|| near(i, !year_first, |p| p.year))?;
        if month.is_none() && end.year.is_none() {
            return None;
        }
        points.push(Point::new(year, month, end.day)?);
    }
    let ordered = points.is_sorted_by_key(Point::first_key);
    let (first, last) = (points.first()?, points.last()?);
    ordered.then_some(Range {
        begin: *first,
        end: *last,
        literal: true,
    })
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
    fn a_year_far_ahead_is_none() {
        // A year of the Hebrew calendar, and what software writes for "none".
        for text in ["5774", "9999", "5774-5775"] {
            assert!(!DateSpan::parse(text).has_bounds(), "{text}");
        }
        let open = DateSpan::parse("1950-9999");
        assert_eq!((open.begin, open.end), (Some(Point::year(1950)), None));
        let given = DateSpan::stated(
            None,
            Some(Point::year(1950)),
            Point::parse_iso("9999-12-31"),
        );
        assert_eq!((given.begin, given.end), (Some(Point::year(1950)), None));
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
