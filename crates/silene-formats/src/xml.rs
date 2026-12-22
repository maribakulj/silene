//! XML, one element tree at a time.
//!
//! Large files are cut at the record element: memory is bounded by the biggest
//! record, not by the file. No entity is ever expanded and nothing fetched: a
//! document type is refused, or skipped where a format cannot do without
//! ([`Doctype`]).

use crate::ReadError;
use quick_xml::{
    Reader,
    encoding::DecodingReader,
    escape::{resolve_html5_entity, resolve_predefined_entity},
    events::{BytesStart, Event},
};
use std::{
    collections::HashMap,
    io::{BufRead, Read},
    ops::ControlFlow,
    rc::Rc,
};

const FORMAT: &str = "XML";
const MAX_DEPTH: usize = 128;
/// Text and markup kept for one record.
const MAX_RECORD_BYTES: usize = 32 * 1024 * 1024;
/// An element weighs a hundred bytes in memory for four in the file.
const MAX_RECORD_ELEMENTS: usize = 2_000_000;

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

/// What to do with a `<!DOCTYPE>`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Doctype {
    #[default]
    Refuse,
    /// Pass over one that only names an external DTD, never read. An internal
    /// subset is still refused. The DTDs in question (EAD 2002) declare the
    /// ISO character names, so `&eacute;` is read as the character it is.
    Skip,
}

/// Refuses to hand quick-xml more than one bounded token at a time: it keeps a
/// whole text or tag in memory.
struct Metered<R> {
    inner: R,
    left: usize,
}

impl<R: BufRead> Read for Metered<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.fill_buf()?.read(buf)?;
        self.consume(n);
        Ok(n)
    }
}

impl<R: BufRead> BufRead for Metered<R> {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        if self.left == 0 {
            return Err(std::io::Error::other("one text or tag of more than 32 MB"));
        }
        self.inner.fill_buf()
    }

    fn consume(&mut self, n: usize) {
        self.left = self.left.saturating_sub(n);
        self.inner.consume(n);
    }
}

/// One step through a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// A start tag: its children are the steps that follow.
    Open(Element),
    Text(String),
    Close,
}

/// Walks a document step by step, for formats whose records hold records.
pub struct Walker<R> {
    reader: Reader<Metered<DecodingReader<R>>>,
    scope: Scope,
    doctype: Doctype,
    buf: Vec<u8>,
    started: bool,
    seen_root: bool,
}

impl<R: BufRead> Walker<R> {
    pub fn new(input: R, doctype: Doctype) -> Self {
        let mut reader = Reader::from_reader(Metered {
            inner: DecodingReader::new(input),
            left: MAX_RECORD_BYTES,
        });
        reader.config_mut().expand_empty_elements = true;
        Self {
            reader,
            scope: Scope::new(),
            doctype,
            buf: Vec::new(),
            started: false,
            seen_root: false,
        }
    }

    /// The next step, `None` at the end of a complete document.
    pub fn step(&mut self) -> Result<Option<Step>, ReadError> {
        loop {
            self.buf.clear();
            self.reader.get_mut().left = MAX_RECORD_BYTES;
            let event = self
                .reader
                .read_event_into(&mut self.buf)
                .map_err(malformed)?;
            let first = !std::mem::replace(&mut self.started, true);
            let inside = !self.scope.frames.is_empty();
            let step = match event {
                Event::Start(start) => {
                    self.seen_root = true;
                    if self.scope.frames.len() >= MAX_DEPTH {
                        return Err(ReadError::TooLarge("elements nested too deep"));
                    }
                    Step::Open(open(&start, &mut self.scope)?)
                }
                Event::End(_) => {
                    self.scope.frames.pop();
                    Step::Close
                }
                Event::Text(t) if inside => Step::Text(t.xml10_content().into_owned()),
                Event::CData(t) if inside => Step::Text(t.xml10_content().into_owned()),
                Event::GeneralRef(r) if inside => {
                    Step::Text(match r.resolve_char_ref().map_err(malformed)? {
                        Some(c) => c.to_string(),
                        None => {
                            let name: &str = r.as_ref();
                            resolve_predefined_entity(name)
                                .or_else(|| {
                                    resolve_html5_entity(name)
                                        .filter(|_| self.doctype == Doctype::Skip)
                                })
                                .ok_or_else(|| malformed(format!("unknown entity {name:?}")))?
                                .to_owned()
                        }
                    })
                }
                // Only at the very start: later, the decoder would panic.
                Event::Decl(d) if first => {
                    if let Some(encoding) = d.encoder() {
                        self.reader.get_mut().inner.set_encoding(encoding);
                    }
                    continue;
                }
                Event::DocType(d) => {
                    let text: &str = d.as_ref();
                    if self.doctype == Doctype::Refuse || text.contains('[') {
                        return Err(malformed("document types are not accepted"));
                    }
                    continue;
                }
                Event::Eof if !self.seen_root => return Err(malformed("no element")),
                Event::Eof if inside => return Err(malformed("the document is cut short")),
                Event::Eof => return Ok(None),
                _ => continue,
            };
            return Ok(Some(step));
        }
    }
}

/// The element of a start tag, its namespace declarations put in force.
fn open(start: &BytesStart, scope: &mut Scope) -> Result<Element, ReadError> {
    let mut frame = HashMap::new();
    let mut raw = Vec::new();
    for attr in start.attributes() {
        let attr = attr.map_err(malformed)?;
        let key = attr.key.as_ref().to_owned();
        let value = attr
            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
            .map_err(malformed)?
            .into_owned();
        if key == "xmlns" {
            frame.insert(String::new(), Rc::from(value));
        } else if let Some(prefix) = key.strip_prefix("xmlns:") {
            frame.insert(prefix.to_owned(), Rc::from(value));
        } else {
            raw.push((key, value));
        }
    }
    scope.frames.push(frame);
    let undeclared = |prefix: &str| malformed(format!("undeclared prefix {prefix:?}"));
    let name = start.name().as_ref().to_owned();
    let (prefix, local) = split(&name);
    let ns = scope.resolve(prefix).ok_or_else(|| undeclared(prefix))?;
    let attrs = raw
        .into_iter()
        .map(|(key, value)| {
            let (prefix, local) = split(&key);
            let ns = if prefix.is_empty() {
                scope.none.clone()
            } else {
                scope.resolve(prefix).ok_or_else(|| undeclared(prefix))?
            };
            Ok(Attr {
                ns,
                name: local.to_owned(),
                value,
            })
        })
        .collect::<Result<_, ReadError>>()?;
    Ok(Element {
        ns,
        name: local.to_owned(),
        attrs,
        children: Vec::new(),
    })
}

/// What HTML writes between "&" and ";": "eacute", "#233", "#xE9".
pub fn html_character(name: &str) -> Option<String> {
    let Some(number) = name.strip_prefix('#') else {
        return resolve_html5_entity(name).map(str::to_owned);
    };
    let code = match number.strip_prefix(['x', 'X']) {
        Some(hex) => u32::from_str_radix(hex, 16),
        None => number.parse(),
    };
    let code = code.ok().filter(|c| *c > 0)?;
    match u8::try_from(code) {
        // Browsers read these as Windows does.
        Ok(byte @ 0x80..=0x9F) => Some(encoding_rs::WINDOWS_1252.decode(&[byte]).0.into_owned()),
        _ => char::from_u32(code).map(String::from),
    }
}

/// Builds element trees from steps, within the size allowed to one record.
#[derive(Default)]
pub struct Builder {
    open: Vec<Element>,
    size: usize,
    elements: usize,
}

impl Builder {
    pub fn is_empty(&self) -> bool {
        self.open.is_empty()
    }

    /// The finished tree when `step` closes the element that began it.
    pub fn push(&mut self, step: Step) -> Result<Option<Element>, ReadError> {
        match step {
            Step::Open(e) => {
                if self.open.is_empty() {
                    (self.size, self.elements) = (0, 0);
                }
                self.elements += 1;
                self.size += e.name.len();
                self.size += e
                    .attrs
                    .iter()
                    .map(|a| a.name.len() + a.value.len())
                    .sum::<usize>();
                self.open.push(e);
            }
            Step::Text(text) => {
                if let Some(parent) = self.open.last_mut() {
                    self.size += text.len();
                    match parent.children.last_mut() {
                        Some(Node::Text(last)) => last.push_str(&text),
                        _ => parent.children.push(Node::Text(text)),
                    }
                }
            }
            Step::Close => {
                if let Some(done) = self.open.pop() {
                    match self.open.last_mut() {
                        Some(parent) => parent.children.push(Node::Element(done)),
                        None => return Ok(Some(done)),
                    }
                }
            }
        }
        if self.size > MAX_RECORD_BYTES {
            return Err(ReadError::TooLarge("one record of more than 32 MB"));
        }
        if self.elements > MAX_RECORD_ELEMENTS {
            return Err(ReadError::TooLarge("one record of too many elements"));
        }
        Ok(None)
    }
}

/// Hands out each outermost element that `wanted(namespace, local name)`
/// accepts. The rest of the document is read and dropped.
pub fn read_elements(
    input: impl BufRead,
    wanted: impl Fn(&str, &str) -> bool,
    mut each: impl FnMut(Element) -> ControlFlow<()>,
) -> Result<(), ReadError> {
    let mut walker = Walker::new(input, Doctype::Refuse);
    let mut builder = Builder::default();
    while let Some(step) = walker.step()? {
        if builder.is_empty() && !matches!(&step, Step::Open(e) if wanted(&e.ns, &e.name)) {
            continue;
        }
        if let Some(done) = builder.push(step)?
            && each(done).is_break()
        {
            return Ok(());
        }
    }
    Ok(())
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

    pub fn is_empty(&self) -> bool {
        self.out.is_empty()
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

    /// What was written so far, removed from here: to write a large document
    /// in pieces.
    pub fn take(&mut self) -> String {
        self.settle();
        std::mem::take(&mut self.out)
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
    fn a_record_of_very_many_elements_is_refused() {
        // Eight megabytes of text, and hundreds in memory.
        let doc = format!("<a>{}</a>", "<b/>".repeat(2_000_001));
        assert!(matches!(parse(doc.as_bytes()), Err(ReadError::TooLarge(_))));
    }

    #[test]
    fn skips_an_external_document_type_when_asked() {
        let read = |doc: &str| -> Result<String, ReadError> {
            let mut walker = Walker::new(doc.as_bytes(), Doctype::Skip);
            let mut text = String::new();
            while let Some(step) = walker.step()? {
                if let Step::Text(t) = step {
                    text.push_str(&t);
                }
            }
            Ok(text)
        };
        let named = r#"<!DOCTYPE ead PUBLIC "+//ISBN 1-931666-00-8//DTD ead.dtd//EN" "ead.dtd">"#;
        assert_eq!(
            read(&format!("{named}<ead>&eacute;t&#233;</ead>")).unwrap(),
            "été"
        );
        for bad in [
            r#"<!DOCTYPE a [<!ENTITY e "x">]><a>&e;</a>"#,
            "<!DOCTYPE a SYSTEM 'x'><a>&unknown;</a>",
        ] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn reads_the_encoding_declared() {
        let doc = b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><a>\xe9t\xe9</a>";
        assert_eq!(parse(&doc[..]).unwrap().text(), "\u{e9}t\u{e9}");
        let late = br#"<a/><?xml version="1.0" encoding="ISO-8859-1"?>"#;
        assert!(parse(&late[..]).is_ok());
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
