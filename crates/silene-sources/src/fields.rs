//! A JSON object read key by key, so that what no one asked for is reported.

use crate::json::scalar;
use serde_json::{Map, Value};
use silene_formats::xml::html_character;
use silene_model::{SensitiveKind, SourceRecord};
use std::cell::RefCell;
use std::collections::HashSet;

pub(crate) struct Fields<'a> {
    object: &'a Map<String, Value>,
    used: RefCell<HashSet<&'a str>>,
}

static NOTHING: std::sync::LazyLock<Map<String, Value>> = std::sync::LazyLock::new(Map::new);

impl<'a> Fields<'a> {
    pub fn of(value: &'a Value) -> Self {
        Self {
            object: value.as_object().unwrap_or(&NOTHING),
            used: RefCell::default(),
        }
    }

    pub fn get(&self, key: &str) -> Option<&'a Value> {
        let (key, value) = self.object.get_key_value(key)?;
        self.used.borrow_mut().insert(key);
        Some(value).filter(|v| !is_empty(v))
    }

    pub fn text(&self, key: &str) -> Option<String> {
        self.get(key).and_then(scalar)
    }

    /// The elements of a list; a single value counts for a list of one.
    pub fn list(&self, key: &str) -> Vec<&'a Value> {
        match self.get(key) {
            Some(Value::Array(list)) => list.iter().filter(|v| !is_empty(v)).collect(),
            // PHP writes a list with holes as an object.
            Some(Value::Object(map)) if map.keys().all(|k| k.parse::<u64>().is_ok()) => {
                map.values().filter(|v| !is_empty(v)).collect()
            }
            Some(one) => vec![one],
            None => Vec::new(),
        }
    }

    /// Keys that say nothing of the object: technical, or repeated elsewhere.
    pub fn skip(&self, keys: &[&str]) -> &Self {
        for key in keys {
            self.get(key);
        }
        self
    }

    /// A value the public must not see: its place is told, never its text.
    pub fn withhold(&self, out: &mut SourceRecord, kind: SensitiveKind, key: &str) {
        if self.get(key).is_some() {
            out.withhold(kind, key);
        }
    }

    pub fn left(&self) -> Vec<(&'a str, &'a Value)> {
        let used = self.used.borrow();
        self.object
            .iter()
            .map(|(k, v)| (k.as_str(), v))
            .filter(|(k, v)| !used.contains(k) && !is_empty(v))
            .collect()
    }

    /// Reports every key nobody asked for.
    pub fn finish(&self, out: &mut SourceRecord, path: &str) {
        for (key, _) in self.left() {
            out.not_read(format!("{path}{key}"), "not in the profile");
        }
    }
}

pub(crate) fn is_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(s) => s.trim().is_empty(),
        Value::Array(list) => list.iter().all(is_empty),
        Value::Object(map) => map.is_empty(),
        _ => false,
    }
}

/// Text without its HTML: some software stores formatted descriptions.
pub(crate) fn plain(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let tag = rest[at + 1..].trim_start_matches('/');
        // "a < b" is not a tag.
        let is_tag = tag.starts_with(|c: char| c.is_ascii_alphabetic() || c == '!');
        match rest[at..].find('>').filter(|_| is_tag) {
            Some(end) => {
                let name = tag.split(|c: char| !c.is_ascii_alphanumeric()).next();
                let name = name.unwrap_or("").to_ascii_lowercase();
                if matches!(
                    name.as_str(),
                    "br" | "p" | "div" | "li" | "tr" | "ul" | "ol"
                ) {
                    out.push('\n');
                }
                rest = &rest[at + end + 1..];
            }
            None => {
                out.push('<');
                rest = &rest[at + 1..];
            }
        }
    }
    out.push_str(rest);
    let mut read = String::with_capacity(out.len());
    let mut rest = out.as_str();
    while let Some(at) = rest.find('&') {
        read.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let named = rest.split_once(';').filter(|(name, _)| name.len() <= 32);
        match named.and_then(|(name, after)| Some((html_character(name)?, after))) {
            Some((character, after)) => {
                read.push_str(&character);
                rest = after;
            }
            None => read.push('&'),
        }
    }
    read.push_str(rest);
    let lines: Vec<String> = read
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect();
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_leaves_its_text() {
        assert_eq!(
            plain("Name:<br /><span>\u{a0}S.R. Crown &amp; Hall</span> <em>Guide</em>"),
            "Name:\nS.R. Crown & Hall Guide"
        );
        assert_eq!(plain("haut < 12 cm"), "haut < 12 cm");
        assert_eq!(plain("&amp;lt;"), "&lt;");
        assert_eq!(
            plain("Fran&ccedil;ois, l&#x2019;h&ocirc;te d&#146;ici, &#233;tranger &oelig;uvre"),
            "François, l’hôte d’ici, étranger œuvre"
        );
        assert_eq!(
            plain("R&D; Marks & Spencer &#0; &foo;"),
            "R&D; Marks & Spencer &#0; &foo;"
        );
    }

    #[test]
    fn what_nobody_asked_for_is_told_without_its_value() {
        let value = serde_json::json!({"title": "A", "price": 12, "note": "secret", "x": null});
        let fields = Fields::of(&value);
        let mut out = SourceRecord::default();
        assert_eq!(fields.text("title").as_deref(), Some("A"));
        fields.withhold(&mut out, SensitiveKind::Price, "price");
        fields.finish(&mut out, "");
        assert_eq!(out.unread.len(), 1);
        assert_eq!(out.unread[0].path, "note");
        assert!(!format!("{out:?}").contains("secret"));
    }
}
