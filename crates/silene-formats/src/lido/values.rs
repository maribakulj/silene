//! The values LIDO repeats everywhere: concepts, places, dates, sentences.

use super::walk::{Walk, lang_of};
use crate::{
    vocab::{self, fold},
    xml::Element,
};
use serde::Serialize;
use silene_model::*;
use std::collections::HashSet;

pub(super) const UNKNOWN_ID: &str = "an identifier no known authority completes";
pub(super) const OTHER_LANGUAGE: &str = "another language of a field that takes one";
pub(super) const SEARCH_TERM: &str = "a term added for searching only";
pub(super) const NOT_A_DATE: &str = "not a date";
pub(super) const ONE_ONLY: &str = "a second value of a field that takes one";
pub(super) const SAID_ELSEWHERE: &str = "a sentence that says more than the structured values";
/// Marks the bounds this Silene computed, so that it knows them on reading.
pub(super) const COMPUTED: &str = "computed from the display date";

type Lang<'a> = Option<&'a str>;

/// The strings and numbers a value holds, as folded words.
fn words(value: &impl Serialize) -> HashSet<String> {
    fn walk(v: &serde_json::Value, out: &mut HashSet<String>) {
        match v {
            serde_json::Value::String(s) => out.extend(fold(s).split(' ').map(str::to_owned)),
            serde_json::Value::Number(n) => {
                out.insert(n.to_string());
            }
            serde_json::Value::Array(a) => a.iter().for_each(|v| walk(v, out)),
            serde_json::Value::Object(o) => o.values().for_each(|v| walk(v, out)),
            _ => {}
        }
    }
    let mut out = HashSet::new();
    if let Ok(value) = serde_json::to_value(value) {
        walk(&value, &mut out);
    }
    out
}

/// Whether every word of `text` already stands in `held`.
pub(super) fn repeats(text: &str, held: &impl Serialize) -> bool {
    let held = words(held);
    fold(text)
        .split(' ')
        .all(|w| w.is_empty() || held.contains(w))
}

pub(super) fn push_new<T: PartialEq>(list: &mut Vec<T>, item: T) {
    if !list.contains(&item) {
        list.push(item);
    }
}

impl Walk {
    /// Every text of `es`, once per value and language.
    pub fn texts<'e>(&self, es: impl IntoIterator<Item = &'e Element>, lang: Lang) -> Vec<Text> {
        let mut out = Vec::new();
        for e in es {
            if let Some(text) = self.text(e, lang) {
                push_new(&mut out, text);
            }
        }
        out
    }

    /// The text for a field that takes one: in the record's language, else
    /// without one, else the first. The others are reported.
    pub fn pick<'e>(&self, es: impl IntoIterator<Item = &'e Element>, lang: Lang) -> Option<Text> {
        let es: Vec<_> = es.into_iter().filter(|e| e.value().is_some()).collect();
        let written = |l: Lang| es.iter().position(|e| lang_of(e, None).as_deref() == l);
        let at = lang
            .and_then(|l| written(Some(l)))
            .or_else(|| written(None))
            .unwrap_or(0);
        let chosen = self.text(es.get(at)?, lang)?;
        for (i, e) in es.iter().enumerate() {
            if i == at || e.text() == chosen.value {
                self.done(e);
            } else if lang_of(e, lang) == chosen.lang {
                self.refuse(e, ONE_ONLY);
            } else {
                self.refuse(e, OTHER_LANGUAGE);
            }
        }
        Some(chosen)
    }

    /// The address an identifier element gives, or `None` after reporting it.
    pub fn iri(&self, e: &Element) -> Option<String> {
        let code = e.value()?;
        let scheme = e.attr("source").or(e.attr("type"));
        let Some(iri) = vocab::iri(scheme, &code).or_else(|| vocab::iri(e.attr("type"), &code))
        else {
            self.refuse(e, UNKNOWN_ID);
            return None;
        };
        self.done(e);
        self.attrs(e, &["source", "type", "pref"]);
        Some(iri)
    }

    /// The addresses of `es`: AAT first, then those marked as preferred.
    pub fn iris<'e>(&self, es: impl IntoIterator<Item = &'e Element>) -> Vec<String> {
        let mut found: Vec<_> = es
            .into_iter()
            .filter_map(|e| Some((self.iri(e)?, e.attr("pref").is_some_and(is_preferred))))
            .collect();
        found.sort_by_key(|(iri, preferred)| (!iri.contains("vocab.getty.edu/aat/"), !preferred));
        let mut out = Vec::new();
        for (iri, _) in found {
            push_new(&mut out, iri);
        }
        out
    }

    /// `conceptID` and `term`, or the `skos:Concept` of LIDO 1.1, or the plain
    /// text LIDO 1.0 had in the same place.
    pub fn concept(&self, e: &Element, lang: Lang) -> Option<Concept> {
        let lang = lang_of(e, lang);
        let lang = lang.as_deref();
        let mut out = Concept {
            ids: self.iris(e.all("conceptID")),
            labels: Vec::new(),
            ..Concept::default()
        };
        for term in e.all("term") {
            match term.attr("addedSearchTerm") {
                Some("yes") => self.refuse(term, SEARCH_TERM),
                _ => {
                    self.attr(term, "pref");
                    // Some put the address of a licence in the term.
                    if let Some(iri) = term.value().and_then(|v| vocab::iri(None, &v)) {
                        self.attrs(term, &["type"]);
                        self.done(term);
                        push_new(&mut out.ids, iri);
                    } else if let Some(text) = self.text(term, lang) {
                        push_new(&mut out.labels, text);
                    }
                }
            }
        }
        for skos in e.all("Concept") {
            let same = ["exactMatch", "closeMatch"];
            let about = self.attr(skos, "about").map(str::to_owned);
            let matches: Vec<_> = same
                .iter()
                .flat_map(|n| skos.all(n))
                .filter(|m| m.name == "exactMatch")
                .filter_map(|m| self.attr(m, "resource").map(str::to_owned))
                .collect();
            for id in about.into_iter().chain(matches) {
                if let Some(iri) = vocab::iri(None, &id) {
                    push_new(&mut out.ids, iri);
                }
            }
            for label in skos.all("prefLabel").chain(skos.all("altLabel")) {
                if let Some(text) = self.text(label, lang) {
                    push_new(&mut out.labels, text);
                }
            }
        }
        if e.elements().next().is_none()
            && let Some(text) = self.text(e, lang)
        {
            out.labels.push(text);
        }
        (!out.is_empty()).then_some(out)
    }

    /// `displayPlace` and `place` of one `eventPlace` or `subjectPlace`.
    pub fn place(&self, e: &Element, lang: Lang) -> Option<Place> {
        let mut out = Place::default();
        for place in e.all("place") {
            out.ids.extend(self.iris(place.all("placeID")));
            let names = place
                .all("namePlaceSet")
                .flat_map(|s| s.all("appellationValue"));
            for name in names {
                self.attr(name, "pref");
                if let Some(text) = self.text(name, lang) {
                    push_new(&mut out.names, text);
                }
            }
            if out.coordinates.is_none() {
                out.coordinates = place.first("gml").and_then(|g| self.position(g));
            }
        }
        if let Some(display) = self.pick(e.all("displayPlace"), lang)
            && !repeats(&display.value, &out.names)
        {
            out.names.push(display);
        }
        (out != Place::default()).then_some(out)
    }

    /// Latitude then longitude, as EPSG:4326 and the LIDO guides order them.
    fn position(&self, gml: &Element) -> Option<(f64, f64)> {
        let point = gml.first("Point")?;
        if point
            .attr("srsName")
            .is_some_and(|s| !s.ends_with("4326") && !s.ends_with("CRS84"))
        {
            return None;
        }
        let e = point.first("pos").or(point.first("coordinates"))?;
        let text = e.text();
        let mut numbers = text
            .split([' ', ','])
            .filter(|p| !p.is_empty())
            .map(str::parse::<f64>);
        let (Some(Ok(lat)), Some(Ok(lon)), None) = (numbers.next(), numbers.next(), numbers.next())
        else {
            return None;
        };
        if !((-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon)) {
            return None;
        }
        self.done(e);
        Some((lat, lon))
    }

    /// `displayDate` and `date` of one `eventDate` or `subjectDate`.
    pub fn date(&self, e: &Element, lang: Lang) -> Option<DateSpan> {
        let display = self.pick(e.all("displayDate"), lang);
        let read = display.clone().map(DateSpan::parse).unwrap_or_default();
        let years = (read.begin.map(|p| p.year), read.end.map(|p| p.year));
        let (mut begin, mut end) = (None, None);
        let (mut approximate, mut computed, mut wrong) = (read.approximate, false, false);
        let mut sentences = Vec::new();
        for date in e.all("date") {
            for (name, bound) in [("earliestDate", &mut begin), ("latestDate", &mut end)] {
                for e in date.all(name) {
                    let Some(value) = e.value() else { continue };
                    // "6" for "June 6, 1870", "0" for want of a year.
                    let short = value.len() <= 2 && value.bytes().all(|b| b.is_ascii_digit());
                    let year = value.parse().ok();
                    if value == "0"
                        || short && read.has_bounds() && ![years.0, years.1].contains(&year)
                    {
                        self.refuse(e, NOT_A_DATE);
                        wrong = true;
                        continue;
                    }
                    let Some(point) = point(&value, years.0) else {
                        // Some write a sentence there ("ca. 1810").
                        if display.is_none() {
                            sentences.extend(self.text(e, None));
                        } else {
                            self.refuse(e, NOT_A_DATE);
                        }
                        continue;
                    };
                    if bound.is_some() {
                        self.refuse(e, ONE_ONLY);
                        continue;
                    }
                    self.done(e);
                    *bound = Some(point);
                    for name in ["type", "label"] {
                        if e.attr(name).and_then(|v| vocab::meaning("date", v))
                            == Some("approximate")
                        {
                            self.attr(e, name);
                            approximate = true;
                        }
                    }
                    if e.attr("source") == Some(COMPUTED) {
                        self.attr(e, "source");
                        computed = true;
                    }
                }
            }
        }
        if (begin.is_none() && end.is_none()) || (wrong && read.has_bounds()) {
            let sentence = display.or_else(|| sentences.first().cloned())?;
            return Some(DateSpan::parse(sentence));
        }
        if let (Some(b), Some(e)) = (begin, end)
            && b.first_key() > e.last_key()
        {
            (begin, end) = (end, begin);
        }
        let mut out = DateSpan::stated(display, begin, end);
        out.approximate = approximate;
        if computed {
            out.certainty = Certainty::Derived;
        } else if read.certainty == Certainty::Uncertain {
            out.certainty = Certainty::Uncertain;
        }
        Some(out)
    }
}

pub(super) fn is_preferred(value: &str) -> bool {
    value.ends_with("lido00169") || fold(value).starts_with("prefer")
}

/// LIDO counts years without a zero: `-0270` is 270 BC. Some exporters count
/// like astronomers; the display date, read by itself, tells which.
fn point(value: &str, display_year: Option<i32>) -> Option<Point> {
    let (sign, digits) = match value.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", value),
    };
    let year_len = digits.find('-').unwrap_or(digits.len());
    let padded = format!(
        "{sign}{}{digits}",
        "0".repeat(4usize.saturating_sub(year_len))
    );
    let mut point = Point::parse_iso(&padded)?;
    // An open end, not the year 9999.
    if point.year == 9999 {
        return None;
    }
    if point.year < 0 && display_year != Some(point.year) {
        point.year += 1;
    }
    Some(point)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::parse;

    fn date(xml: &str) -> DateSpan {
        let e = parse(format!("<eventDate>{xml}</eventDate>").as_bytes()).unwrap();
        Walk::default().date(&e, None).unwrap()
    }

    #[test]
    fn reads_dates() {
        let years = |xml: &str| {
            let d = date(xml);
            (d.begin.map(|p| p.year), d.end.map(|p| p.year), d.certainty)
        };
        let bounds = |a: &str, b: &str| {
            format!("<date><earliestDate>{a}</earliestDate><latestDate>{b}</latestDate></date>")
        };
        let stated = Certainty::Stated;
        assert_eq!(
            years(&bounds("1840", "1850")),
            (Some(1840), Some(1850), stated)
        );
        assert_eq!(
            years(&bounds("1850", "1840")),
            (Some(1840), Some(1850), stated)
        );
        // 270 BC is the astronomical year -269.
        assert_eq!(
            years(&bounds("-0270", "-0200")),
            (Some(-269), Some(-199), stated)
        );
        assert_eq!(years(&bounds("50", "9999")), (Some(50), None, stated));
        assert_eq!(
            years("<displayDate>1810-1820</displayDate>"),
            (Some(1810), Some(1820), stated)
        );
        let wrong = format!("<displayDate>1870</displayDate>{}", bounds("6", "6"));
        assert_eq!(years(&wrong), (Some(1870), Some(1870), stated));
        let half = format!("<displayDate>1977</displayDate>{}", bounds("0", "1977"));
        assert_eq!(years(&half), (Some(1977), Some(1977), stated));
        let circa = format!(
            "<displayDate>um 1500</displayDate>{}",
            bounds("1490", "1510")
        );
        assert!(date(&circa).approximate);
        assert_eq!(years(&circa), (Some(1490), Some(1510), stated));
        let words = date("<displayDate>Bronzezeit</displayDate>");
        assert!(!words.has_bounds());
        assert_eq!(words.show(), "Bronzezeit");
    }
}
