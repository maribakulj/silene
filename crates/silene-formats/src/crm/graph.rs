use silene_model::Text;
use std::{
    collections::{HashMap, HashSet},
    fmt::Write as _,
};

pub(super) const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const PREFIXES: &[(&str, &str)] = &[
    ("crm", "http://www.cidoc-crm.org/cidoc-crm/"),
    ("rdf", RDF),
    ("rdfs", "http://www.w3.org/2000/01/rdf-schema#"),
    ("xsd", "http://www.w3.org/2001/XMLSchema#"),
    ("owl", "http://www.w3.org/2002/07/owl#"),
    ("skos", "http://www.w3.org/2004/02/skos/core#"),
    ("dcterms", "http://purl.org/dc/terms/"),
    ("geo", "http://www.opengis.net/ont/geosparql#"),
];

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Object {
    /// A full address.
    Node(String),
    /// A name with one of the prefixes.
    Name(String),
    Literal {
        value: String,
        lang: Option<String>,
        datatype: Option<&'static str>,
    },
}

/// The triples of a record. Every node has an address, so the graphs of
/// several records can be put end to end.
#[derive(Default)]
pub(super) struct Graph {
    subjects: Vec<String>,
    triples: HashMap<String, Vec<(&'static str, Object)>>,
    seen: HashSet<(String, &'static str, Object)>,
}

impl Graph {
    pub fn add(&mut self, subject: &str, predicate: &'static str, object: Object) {
        if !self
            .seen
            .insert((subject.to_owned(), predicate, object.clone()))
        {
            return;
        }
        if !self.triples.contains_key(subject) {
            self.subjects.push(subject.to_owned());
        }
        let held = self.triples.entry(subject.to_owned()).or_default();
        held.push((predicate, object));
    }

    pub fn is_a(&mut self, subject: &str, class: &str) {
        self.add(subject, "rdf:type", Object::Name(format!("crm:{class}")));
    }

    pub fn link(&mut self, subject: &str, predicate: &'static str, object: &str) {
        self.add(subject, predicate, Object::Node(object.to_owned()));
    }

    pub fn say(&mut self, subject: &str, predicate: &'static str, text: &Text) {
        let lang = text.lang.clone().filter(|l| is_lang(l));
        self.add(
            subject,
            predicate,
            Object::Literal {
                value: text.value.clone(),
                lang,
                datatype: None,
            },
        );
    }

    pub fn value(
        &mut self,
        subject: &str,
        predicate: &'static str,
        datatype: &'static str,
        value: String,
    ) {
        self.add(
            subject,
            predicate,
            Object::Literal {
                value,
                lang: None,
                datatype: Some(datatype),
            },
        );
    }

    pub fn ntriples(&self) -> String {
        let mut out = String::new();
        for (subject, held) in self.by_subject() {
            for (predicate, object) in held {
                let _ = write!(out, "<{subject}> <{}> ", full(predicate));
                write_object(&mut out, object, |out, name| {
                    let _ = write!(out, "<{}>", full(name));
                });
                out.push_str(" .\n");
            }
        }
        out
    }

    pub fn turtle(&self) -> String {
        let mut out = String::new();
        for (prefix, namespace) in PREFIXES {
            let _ = writeln!(out, "@prefix {prefix}: <{namespace}> .");
        }
        for (subject, held) in self.by_subject() {
            let _ = write!(out, "\n<{subject}>");
            for (i, (predicate, object)) in held.iter().enumerate() {
                out.push_str(if i == 0 { " " } else { " ;\n    " });
                out.push_str(if *predicate == "rdf:type" {
                    "a"
                } else {
                    predicate
                });
                out.push(' ');
                write_object(&mut out, object, |out, name| out.push_str(name));
            }
            out.push_str(" .\n");
        }
        out
    }

    fn by_subject(&self) -> impl Iterator<Item = (&String, &Vec<(&'static str, Object)>)> {
        self.subjects
            .iter()
            .filter_map(|s| Some((s, self.triples.get(s)?)))
    }
}

/// `crm:P1_is_identified_by` in full.
fn full(name: &str) -> String {
    let (prefix, local) = name.split_once(':').unwrap_or(("", name));
    let namespace = PREFIXES
        .iter()
        .find(|(p, _)| *p == prefix)
        .map_or("", |(_, n)| n);
    format!("{namespace}{local}")
}

fn write_object(out: &mut String, object: &Object, name: impl Fn(&mut String, &str)) {
    match object {
        Object::Node(iri) => {
            let _ = write!(out, "<{iri}>");
        }
        Object::Name(n) => name(out, n),
        Object::Literal {
            value,
            lang,
            datatype,
        } => {
            out.push('"');
            for c in value.chars() {
                match c {
                    '"' => out.push_str("\\\""),
                    '\\' => out.push_str("\\\\"),
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    '\t' => out.push_str("\\t"),
                    c if c.is_control() => {
                        let _ = write!(out, "\\u{:04X}", u32::from(c));
                    }
                    c => out.push(c),
                }
            }
            out.push('"');
            if let Some(lang) = lang {
                let _ = write!(out, "@{lang}");
            } else if let Some(datatype) = datatype {
                out.push_str("^^");
                name(out, datatype);
            }
        }
    }
}

/// Letters first, then letters and digits, in pieces of eight at most.
fn is_lang(tag: &str) -> bool {
    let mut parts = tag.split('-');
    let short = |p: &str| (1..=8).contains(&p.len());
    parts
        .next()
        .is_some_and(|p| (2..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphabetic()))
        && parts.all(|p| short(p) && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}
