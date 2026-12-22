//! XML, one element tree at a time.
//!
//! Large files are cut at the record element: memory is bounded by the biggest
//! record, not by the file. Document types are refused, so there is no entity
//! to expand and nothing to fetch.

use crate::ReadError;
use quick_xml::{Reader, escape::resolve_predefined_entity, events::Event};
use std::{collections::HashMap, io::BufRead, ops::ControlFlow, rc::Rc};

const FORMAT: &str = "XML";
const MAX_DEPTH: usize = 128;
/// Text and markup kept for one record.
const MAX_RECORD_BYTES: usize = 32 * 1024 * 1024;

/// An element with its namespace resolved. Prefixes are gone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element {
    /// The namespace address, empty when there is none.
    pub ns: Rc<str>,
    pub name: String,
    pub attrs: Vec<Attr>,
    pub children: Vec<Node>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attr {
    pub ns: Rc<str>,
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    Element(Element),
    Text(String),
}

impl Element {
    /// The attribute of that local name, whatever its namespace.
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|a| a.name == name)
            .map(|a| a.value.as_str())
    }

    /// `xml:lang`.
    pub fn lang(&self) -> Option<&str> {
        self.attr("lang").filter(|l| !l.is_empty())
    }

    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|n| match n {
            Node::Element(e) => Some(e),
            Node::Text(_) => None,
        })
    }

    /// The direct children of that local name.
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> {
        self.elements().filter(move |e| e.name == name)
    }

    pub fn first(&self, name: &str) -> Option<&Element> {
        self.elements().find(|e| e.name == name)
    }

    /// The first element at the end of a path of local names.
    pub fn at(&self, path: &[&str]) -> Option<&Element> {
        match path {
            [] => Some(self),
            [name, rest @ ..] => self
                .elements()
                .filter(|e| e.name == *name)
                .find_map(|e| e.at(rest)),
        }
    }

    /// Every descendant of that local name, in document order.
    pub fn descendants(&self, name: &str) -> Vec<&Element> {
        let mut found = Vec::new();
        for e in self.elements() {
            if e.name == name {
                found.push(e);
            }
            found.extend(e.descendants(name));
        }
        found
    }

    /// All the text inside, spaces collapsed; empty when there is none.
    pub fn text(&self) -> String {
        fn walk(e: &Element, out: &mut String) {
            for n in &e.children {
                match n {
                    Node::Text(t) => out.push_str(t),
                    Node::Element(e) => walk(e, out),
                }
            }
        }
        let mut raw = String::new();
        walk(self, &mut raw);
        raw.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// [`Self::text`], or `None` when blank.
    pub fn value(&self) -> Option<String> {
        Some(self.text()).filter(|t| !t.is_empty())
    }
}

fn malformed(reason: impl ToString) -> ReadError {
    ReadError::Malformed {
        format: FORMAT,
        reason: reason.to_string(),
    }
}

/// Namespace declarations in force, one frame per open element.
struct Scope {
    frames: Vec<HashMap<String, Rc<str>>>,
    none: Rc<str>,
    xml: Rc<str>,
}

impl Scope {
    fn new() -> Self {
        Self {
            frames: Vec::new(),
            none: "".into(),
            xml: "http://www.w3.org/XML/1998/namespace".into(),
        }
    }

    fn resolve(&self, prefix: &str) -> Option<Rc<str>> {
        if prefix == "xml" {
            return Some(self.xml.clone());
        }
        let found = self
            .frames
            .iter()
            .rev()
            .find_map(|f| f.get(prefix))
            .cloned();
        if prefix.is_empty() {
            Some(found.unwrap_or_else(|| self.none.clone()))
        } else {
            found
        }
    }
}

fn split(name: &str) -> (&str, &str) {
    name.split_once(':').unwrap_or(("", name))
}

/// Hands out each outermost element that `wanted(namespace, local name)`
/// accepts. The rest of the document is read and dropped.
pub fn read_elements(
    input: impl BufRead,
    wanted: impl Fn(&str, &str) -> bool,
    mut each: impl FnMut(Element) -> ControlFlow<()>,
) -> Result<(), ReadError> {
    let mut reader = Reader::from_reader(input);
    reader.config_mut().expand_empty_elements = true;
    let mut scope = Scope::new();
    let mut open: Vec<Element> = Vec::new();
    let (mut buf, mut size, mut seen_root) = (Vec::new(), 0usize, false);
    loop {
        buf.clear();
        let event = reader.read_event_into(&mut buf).map_err(malformed)?;
        let mut text = None;
        match event {
            Event::Start(start) => {
                seen_root = true;
                if scope.frames.len() >= MAX_DEPTH {
                    return Err(ReadError::TooLarge("elements nested too deep"));
                }
                let mut frame = HashMap::new();
                let mut raw = Vec::new();
                for attr in start.attributes() {
                    let attr = attr.map_err(malformed)?;
                    let key = attr.key.as_ref().to_owned();
                    let value = attr
                        .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                        .map_err(malformed)?
                        .into_owned();
                    size += key.len() + value.len();
                    if key == "xmlns" {
                        frame.insert(String::new(), Rc::from(value));
                    } else if let Some(prefix) = key.strip_prefix("xmlns:") {
                        frame.insert(prefix.to_owned(), Rc::from(value));
                    } else {
                        raw.push((key, value));
                    }
                }
                scope.frames.push(frame);
                let name = start.name().as_ref().to_owned();
                let (prefix, local) = split(&name);
                let ns = scope
                    .resolve(prefix)
                    .ok_or_else(|| malformed(format!("undeclared prefix {prefix:?}")))?;
                if open.is_empty() {
                    size = 0;
                    if !wanted(&ns, local) {
                        continue;
                    }
                }
                size += name.len();
                let attrs = raw
                    .into_iter()
                    .map(|(key, value)| {
                        let (prefix, local) = split(&key);
                        let ns = if prefix.is_empty() {
                            Some(scope.none.clone())
                        } else {
                            scope.resolve(prefix)
                        };
                        let ns =
                            ns.ok_or_else(|| malformed(format!("undeclared prefix {prefix:?}")))?;
                        Ok(Attr {
                            ns,
                            name: local.to_owned(),
                            value,
                        })
                    })
                    .collect::<Result<_, ReadError>>()?;
                open.push(Element {
                    ns,
                    name: local.to_owned(),
                    attrs,
                    children: Vec::new(),
                });
            }
            Event::End(_) => {
                scope.frames.pop();
                if let Some(done) = open.pop() {
                    match open.last_mut() {
                        Some(parent) => parent.children.push(Node::Element(done)),
                        None => {
                            if each(done).is_break() {
                                return Ok(());
                            }
                        }
                    }
                }
            }
            Event::Text(t) if !open.is_empty() => text = Some(t.xml10_content().into_owned()),
            Event::CData(t) if !open.is_empty() => text = Some(t.xml10_content().into_owned()),
            Event::GeneralRef(r) if !open.is_empty() => {
                text = Some(match r.resolve_char_ref().map_err(malformed)? {
                    Some(c) => c.to_string(),
                    None => {
                        let name: &str = r.as_ref();
                        resolve_predefined_entity(name)
                            .ok_or_else(|| malformed(format!("unknown entity {name:?}")))?
                            .to_owned()
                    }
                });
            }
            Event::DocType(_) => return Err(malformed("document types are not accepted")),
            Event::Eof if !seen_root => return Err(malformed("no element")),
            Event::Eof if !scope.frames.is_empty() => {
                return Err(malformed("the document is cut short"));
            }
            Event::Eof => return Ok(()),
            _ => {}
        }
        if let (Some(text), Some(parent)) = (text, open.last_mut()) {
            size += text.len();
            match parent.children.last_mut() {
                Some(Node::Text(last)) => last.push_str(&text),
                _ => parent.children.push(Node::Text(text)),
            }
        }
        if size > MAX_RECORD_BYTES {
            return Err(ReadError::TooLarge("one record of more than 32 MB"));
        }
    }
}

/// The whole document as one tree: for responses already bounded in size.
pub fn parse(input: impl BufRead) -> Result<Element, ReadError> {
    let mut root = None;
    read_elements(
        input,
        |_, _| true,
        |e| {
            root = Some(e);
            ControlFlow::Continue(())
        },
    )?;
    root.ok_or_else(|| malformed("no element"))
}

/// Writes well-formed XML: every name is ours, every value is escaped.
#[derive(Debug, Default)]
pub struct XmlWriter {
    out: String,
    open: Vec<&'static str>,
    /// The last start tag has no `>` yet.
    pending: bool,
}

impl XmlWriter {
    /// Starts with the XML declaration.
    pub fn document() -> Self {
        Self {
            out: "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n".to_owned(),
            ..Self::default()
        }
    }

    fn settle(&mut self) {
        if std::mem::take(&mut self.pending) {
            self.out.push('>');
        }
    }

    pub fn open(&mut self, name: &'static str) -> &mut Self {
        self.settle();
        self.out.push('<');
        self.out.push_str(name);
        self.open.push(name);
        self.pending = true;
        self
    }

    /// On the element just opened. Ignored after its content has begun.
    pub fn attr(&mut self, name: &str, value: &str) -> &mut Self {
        debug_assert!(self.pending, "attribute {name} after content");
        if self.pending {
            self.out.push(' ');
            self.out.push_str(name);
            self.out.push_str("=\"");
            escape(value, true, &mut self.out);
            self.out.push('"');
        }
        self
    }

    pub fn attr_opt(&mut self, name: &str, value: Option<&str>) -> &mut Self {
        match value {
            Some(v) => self.attr(name, v),
            None => self,
        }
    }

    pub fn text(&mut self, value: &str) -> &mut Self {
        self.settle();
        escape(value, false, &mut self.out);
        self
    }

    pub fn close(&mut self) -> &mut Self {
        if let Some(name) = self.open.pop() {
            if std::mem::take(&mut self.pending) {
                self.out.push_str("/>");
            } else {
                self.out.push_str("</");
                self.out.push_str(name);
                self.out.push('>');
            }
        }
        self
    }

    /// An element that holds only text.
    pub fn leaf(&mut self, name: &'static str, value: &str) -> &mut Self {
        self.open(name).text(value).close()
    }

    /// Inserts what another `XmlWriter` wrote, without a declaration.
    pub fn fragment(&mut self, inner: XmlWriter) -> &mut Self {
        self.settle();
        self.out.push_str(&inner.finish());
        self
    }

    /// Inserts an element already written by an exporter. The caller answers for
    /// its being well formed, without a declaration.
    pub fn raw(&mut self, xml: &str) -> &mut Self {
        self.settle();
        self.out.push_str(xml);
        self
    }

    /// Closes what is still open and returns the text.
    pub fn finish(mut self) -> String {
        while !self.open.is_empty() {
            self.close();
        }
        self.out
    }
}

/// Characters XML 1.0 forbids are dropped: catalogues do hold some.
fn escape(value: &str, attribute: bool, out: &mut String) {
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attribute => out.push_str("&quot;"),
            '\n' | '\t' if attribute => out.push(' '),
            '\n' | '\t' => out.push(c),
            '\r' => out.push_str("&#13;"),
            c if c < ' ' || c == '\u{FFFE}' || c == '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = r#"<?xml version="1.0"?><a:list xmlns:a="urn:a" xmlns="urn:d">
      <item id="1" xml:lang="fr">caf&#233; &amp; <b>th&eacute2;</b></item></a:list>"#;

    #[test]
    fn resolves_names_and_text() {
        let doc = DOC.replace("&eacute2;", "<![CDATA[é <3]]>");
        let mut got = Vec::new();
        read_elements(
            doc.as_bytes(),
            |ns, n| ns == "urn:d" && n == "item",
            |e| {
                got.push(e);
                ControlFlow::Continue(())
            },
        )
        .unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].attr("id"), got[0].lang()), (Some("1"), Some("fr")));
        assert_eq!(got[0].text(), "café & thé <3");
        assert_eq!(&*got[0].first("b").unwrap().ns, "urn:d");
        assert_eq!(
            parse(doc.as_bytes())
                .unwrap()
                .at(&["item", "b"])
                .unwrap()
                .text(),
            "thé <3"
        );
    }

    #[test]
    fn refuses_what_is_unsafe_or_broken() {
        let deep = "<a>".repeat(MAX_DEPTH + 1);
        for bad in [
            DOC,
            "",
            "text",
            "<a><b></a>",
            "<a>",
            "<x:a/>",
            &deep,
            r#"<!DOCTYPE a [<!ENTITY e SYSTEM "file:///etc/passwd">]><a>&e;</a>"#,
        ] {
            assert!(parse(bad.as_bytes()).is_err(), "{bad:.60}");
        }
    }

    #[test]
    fn writes_what_it_reads_back() {
        let nasty = "a<b & \"c\" ]]> \u{1} é";
        let mut w = XmlWriter::document();
        w.open("r").attr("k", nasty).leaf("t", nasty).open("empty");
        let xml = w.finish();
        assert!(xml.ends_with("<empty/></r>"), "{xml}");
        let back = parse(xml.as_bytes()).unwrap();
        let clean = nasty.replace("\u{1} ", " ");
        assert_eq!(back.attr("k"), Some(clean.as_str()));
        assert_eq!(back.first("t").unwrap().children, vec![Node::Text(clean)]);
    }
}
