//! Reading an element tree while remembering what was read.
//!
//! The reader marks each text and attribute it takes. [`Walk::leftovers`]
//! lists the others, so nothing of a record can be dropped in silence.

use crate::xml::{Attr, Element, Node};
use silene_model::Text;
use std::{cell::RefCell, collections::HashSet};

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
    "parseType",
    "id",
];

#[derive(Default)]
pub(super) struct Walk {
    /// Addresses only serve as identities: the tree does not move while read.
    texts: RefCell<HashSet<*const Element>>,
    attrs: RefCell<HashSet<*const Attr>>,
}

impl Walk {
    /// All the text of `e`, or `None` when blank. Marks it as read.
    pub fn value(&self, e: &Element) -> Option<String> {
        self.mark_text(e);
        e.value()
    }

    /// [`Self::value`] with the language written on `e`, else `inherited`.
    pub fn text(&self, e: &Element, inherited: Option<&str>) -> Option<Text> {
        let value = self.value(e)?;
        let lang = e.lang().map(language).or(inherited.map(str::to_owned));
        Some(Text::with_lang(
            value,
            lang.as_deref().filter(|l| *l != "und"),
        ))
    }

    /// A non-blank attribute, whatever its namespace. Marks it as read.
    pub fn attr<'e>(&self, e: &'e Element, name: &str) -> Option<&'e str> {
        let attr = e.attrs.iter().find(|a| a.name == name)?;
        self.attrs.borrow_mut().insert(attr);
        Some(attr.value.trim()).filter(|v| !v.is_empty())
    }

    fn mark_text(&self, e: &Element) {
        self.texts.borrow_mut().insert(e);
        e.elements().for_each(|c| self.mark_text(c));
    }

    /// The paths of the texts and attributes nobody read, under `root`.
    pub fn leftovers(&self, root: &Element) -> Vec<String> {
        let mut out = Vec::new();
        self.collect(root, &mut String::new(), &mut out);
        out
    }

    fn collect(&self, e: &Element, path: &mut String, out: &mut Vec<String>) {
        let has_text = e
            .children
            .iter()
            .any(|n| matches!(n, Node::Text(t) if !t.trim().is_empty()));
        if has_text && !self.texts.borrow().contains(&std::ptr::from_ref(e)) {
            out.push(path.clone());
        }
        for a in &e.attrs {
            let idle = a.value.trim().is_empty()
                || TECHNICAL.contains(&a.name.as_str())
                || (a.name == "addedSearchTerm" && a.value == "no");
            if !idle && !self.attrs.borrow().contains(&std::ptr::from_ref(a)) {
                out.push(format!("{path}/@{}", a.name));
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

/// BCP 47 wants the short code; catalogues also write the three-letter ones.
pub(super) fn language(code: &str) -> String {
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
