//! Reading an element tree while remembering what was read.
//!
//! The reader marks each text and attribute it takes. What is left at the end
//! is reported, so nothing of a record can be dropped in silence.

use crate::xml::{Attr, Element, Node};
use silene_model::{SourceRecord, Text};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
};

const NO_FIELD: &str = "no field for it";

/// Attributes that only say how a value was arranged or exported.
const TECHNICAL: &[&str] = &[
    "lang",
    "sortorder",
    "encodinganalog",
    "relatedencoding",
    "mostNotableEvent",
    "schemaLocation",
    "srsName",
    "srsDimension",
    "id",
];

#[derive(Default)]
pub(super) struct Walk {
    /// Addresses only serve as identities: the tree does not move while read.
    texts: RefCell<HashSet<*const Element>>,
    attrs: RefCell<HashSet<*const Attr>>,
    refused: RefCell<HashMap<*const Element, &'static str>>,
}

impl Walk {
    /// All the text of `e`, or `None` when blank. Marks it as read.
    pub fn value(&self, e: &Element) -> Option<String> {
        self.done(e);
        e.value()
    }

    /// [`Self::value`] with the language written on `e`, else `inherited`.
    pub fn text(&self, e: &Element, inherited: Option<&str>) -> Option<Text> {
        Some(Text {
            value: self.value(e)?,
            lang: lang_of(e, inherited),
        })
    }

    /// A non-blank attribute, whatever its namespace. Marks it as read.
    pub fn attr<'e>(&self, e: &'e Element, name: &str) -> Option<&'e str> {
        let attr = e.attrs.iter().find(|a| a.name == name)?;
        self.attrs.borrow_mut().insert(attr);
        Some(attr.value.trim()).filter(|v| !v.is_empty())
    }

    /// Marks attributes whose sense the reader has taken into account.
    pub fn attrs(&self, e: &Element, names: &[&str]) {
        for name in names {
            self.attr(e, name);
        }
    }

    /// Marks the texts of `e` and of all it holds.
    pub fn done(&self, e: &Element) {
        self.texts.borrow_mut().insert(e);
        e.elements().for_each(|c| self.done(c));
    }

    /// Marks `e` and all it holds, attributes included.
    pub fn done_with(&self, e: &Element) {
        self.texts.borrow_mut().insert(e);
        self.attrs
            .borrow_mut()
            .extend(e.attrs.iter().map(std::ptr::from_ref));
        e.elements().for_each(|c| self.done_with(c));
    }

    /// Whether some text at or under `e` was read.
    pub fn has_read(&self, e: &Element) -> bool {
        self.texts.borrow().contains(&std::ptr::from_ref(e))
            || e.elements().any(|c| self.has_read(c))
    }

    /// `e` and all it holds will be reported once, with this reason.
    pub fn refuse(&self, e: &Element, reason: &'static str) {
        self.refused.borrow_mut().insert(e, reason);
    }

    /// The element was read after all.
    pub fn unrefuse(&self, e: &Element) {
        self.refused.borrow_mut().remove(&std::ptr::from_ref(e));
    }

    /// Reports what nobody read under `root`.
    pub fn report(&self, root: &Element, out: &mut SourceRecord) {
        self.collect(root, &mut String::new(), out);
        let mut seen = HashSet::new();
        out.unread
            .retain(|u| seen.insert((u.path.clone(), u.reason.clone())));
    }

    fn collect(&self, e: &Element, path: &mut String, out: &mut SourceRecord) {
        if let Some(reason) = self.refused.borrow().get(&std::ptr::from_ref(e)) {
            if e.value().is_some() || !e.attrs.is_empty() {
                out.not_read(path.clone(), *reason);
            }
            return;
        }
        let has_text = e
            .children
            .iter()
            .any(|n| matches!(n, Node::Text(t) if !t.trim().is_empty()));
        let unread = has_text && !self.texts.borrow().contains(&std::ptr::from_ref(e));
        if unread {
            out.not_read(path.clone(), NO_FIELD);
        }
        // The attributes of a value already reported only qualify it.
        for a in e.attrs.iter().filter(|_| !unread) {
            let idle = a.value.trim().is_empty()
                || TECHNICAL.contains(&a.name.as_str())
                || (a.name == "addedSearchTerm" && a.value == "no");
            if !idle && !self.attrs.borrow().contains(&std::ptr::from_ref(a)) {
                out.not_read(format!("{path}/@{}", a.name), NO_FIELD);
            }
        }
        for c in e.elements() {
            let kept = path.len();
            if kept > 0 {
                path.push('/');
            }
            path.push_str(&c.name);
            self.collect(c, path, out);
            path.truncate(kept);
        }
    }
}

/// The language written on `e`, else the inherited one.
pub(super) fn lang_of(e: &Element, inherited: Option<&str>) -> Option<String> {
    e.lang()
        .map(language)
        .or(inherited.map(str::to_owned))
        .filter(|l| l != "und")
}

/// BCP 47 wants the short code; catalogues also write the three-letter ones.
fn language(code: &str) -> String {
    match code.trim().to_ascii_lowercase().as_str() {
        "eng" => "en".into(),
        "fre" | "fra" => "fr".into(),
        "ger" | "deu" => "de".into(),
        "ita" => "it".into(),
        "spa" => "es".into(),
        "dut" | "nld" => "nl".into(),
        "por" => "pt".into(),
        _ => code.trim().to_owned(),
    }
}
