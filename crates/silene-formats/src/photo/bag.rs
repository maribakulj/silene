//! What a photograph's metadata say, whatever the block they stand in.
//!
//! IPTC-IIM and EXIF are read into the names XMP gives the same things, so
//! that one mapping serves all.

use crate::xml::{self, Element};
use silene_model::Text;

/// A property of XMP: a text, a list, or a structure.
#[derive(Debug, Clone, Default)]
pub(super) struct Node {
    text: Option<Text>,
    items: Vec<Node>,
    fields: Vec<(String, Node)>,
}

impl Node {
    fn of(text: impl Into<String>) -> Self {
        Self {
            text: Some(Text::new(text)),
            ..Self::default()
        }
    }

    /// Its texts, and those of its items.
    pub fn texts(&self) -> Vec<Text> {
        let own = self.text.iter().filter(|t| !t.value.trim().is_empty());
        let items = self.items.iter().flat_map(Node::texts);
        own.cloned().chain(items).collect()
    }

    pub fn first(&self) -> Option<Text> {
        self.texts().into_iter().next()
    }

    pub fn field(&self, name: &str) -> Option<&Node> {
        self.fields.iter().find(|(n, _)| n == name).map(|(_, v)| v)
    }

    pub fn field_text(&self, name: &str) -> Option<Text> {
        self.field(name).and_then(Node::first)
    }

    /// The structures it holds: itself, or its items.
    pub fn structures(&self) -> Vec<&Node> {
        let own = (!self.fields.is_empty()).then_some(self);
        let items = self.items.iter().flat_map(Node::structures);
        own.into_iter().chain(items).collect()
    }

    /// The fields that tell where to reach someone.
    pub fn contacts(&self) -> impl Iterator<Item = &(String, Node)> {
        let how = ["Email", "Telephone", "Address", "City", "PostalCode"];
        let reaches = move |name: &str| how.iter().any(|h| name.contains(h));
        self.fields.iter().filter(move |(name, _)| reaches(name))
    }

    fn is_empty(&self) -> bool {
        self.texts().is_empty() && self.fields.is_empty() && self.items.iter().all(Node::is_empty)
    }
}

/// Properties by their usual prefixed name ("dc:creator").
#[derive(Debug, Clone, Default)]
pub(super) struct Bag(pub Vec<(String, Node)>);

impl Bag {
    pub fn get(&self, name: &str) -> Option<&Node> {
        self.0.iter().find(|(n, _)| n == name).map(|(_, v)| v)
    }

    fn push(&mut self, name: &str, node: Node) {
        if node.is_empty() {
            return;
        }
        match self.0.iter_mut().find(|(n, _)| n == name) {
            Some((_, held)) => held.items.push(node),
            None => self.0.push((name.to_owned(), node)),
        }
    }
}

const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";

/// `None` for the namespaces of software settings.
fn prefixed(ns: &str, name: &str) -> Option<String> {
    let prefix = match ns {
        "http://purl.org/dc/elements/1.1/" => "dc",
        "http://ns.adobe.com/photoshop/1.0/" => "photoshop",
        "http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/" => "core",
        "http://iptc.org/std/Iptc4xmpExt/2008-02-29/" => "ext",
        "http://ns.useplus.org/ldf/xmp/1.0/" => "plus",
        "http://ns.adobe.com/xap/1.0/rights/" => "rights",
        "http://ns.adobe.com/exif/1.0/" => "exif",
        _ => return None,
    };
    Some(format!("{prefix}:{name}"))
}

/// Reads an XMP packet or a sidecar file.
pub(super) fn xmp(packet: &[u8]) -> Result<Bag, crate::ReadError> {
    // Embedded packets are padded, sometimes with zeros.
    let end = packet.iter().rposition(|b| *b == b'>').map_or(0, |i| i + 1);
    let root = xml::parse(&packet[..end])?;
    let rdf = match &*root.ns == RDF {
        true => Some(&root),
        false => root.elements().find(|e| &*e.ns == RDF && e.name == "RDF"),
    };
    let mut bag = Bag::default();
    for d in rdf.into_iter().flat_map(|rdf| rdf.all("Description")) {
        for (name, node) in properties(d) {
            bag.push(&name, node);
        }
    }
    Ok(bag)
}

/// The properties of a description, as attributes or as elements.
fn properties(d: &Element) -> Vec<(String, Node)> {
    let attrs = d
        .attrs
        .iter()
        .filter_map(|a| Some((prefixed(&a.ns, &a.name)?, Node::of(a.value.clone()))));
    let elements = d
        .elements()
        .filter_map(|e| Some((prefixed(&e.ns, &e.name)?, node(e))));
    attrs.chain(elements).collect()
}

fn node(e: &Element) -> Node {
    let mut out = Node {
        fields: properties(e),
        ..Node::default()
    };
    for child in e.elements().filter(|c| &*c.ns == RDF) {
        match child.name.as_str() {
            "Bag" | "Seq" | "Alt" => out.items.extend(child.all("li").map(node)),
            "Description" => out.fields.extend(properties(child)),
            _ => {}
        }
    }
    // A default that one of the languages says again.
    let texts: Vec<Text> = out.items.iter().filter_map(|i| i.text.clone()).collect();
    out.items.retain(|i| match &i.text {
        Some(Text { value, lang: None }) => {
            let same = |t: &&Text| t.lang.is_some() && t.value == *value;
            texts.iter().find(same).is_none()
        }
        _ => true,
    });
    out.text = match e.attr("resource") {
        Some(resource) => Some(Text::new(resource)),
        None if e.elements().next().is_some() => None,
        None => {
            let lang = e.attr("lang").filter(|l| *l != "x-default");
            e.value().map(|v| Text::with_lang(v, lang))
        }
    };
    out
}

/// Reads the datasets of an IPTC-IIM block.
pub(super) fn iim(block: &[u8]) -> Bag {
    let mut sets: Vec<(u8, u8, &[u8])> = Vec::new();
    let mut rest = block;
    while let [0x1C, record, number, high, low, tail @ ..] = rest {
        let length = usize::from(u16::from_be_bytes([*high, *low]));
        // The extended form is for lengths no text here reaches.
        if *high & 0x80 != 0 || length > tail.len() || sets.len() > 5000 {
            break;
        }
        sets.push((*record, *number, &tail[..length]));
        rest = &tail[length..];
    }
    let is_utf8 = sets.contains(&(1, 90, b"\x1b%G"));
    let mut bag = Bag::default();
    for (_, number, value) in sets.into_iter().filter(|(record, ..)| *record == 2) {
        let name = match number {
            5 => "dc:title",
            25 => "dc:subject",
            40 => "photoshop:Instructions",
            55 => "photoshop:DateCreated",
            80 => "dc:creator",
            90 => "photoshop:City",
            92 => "core:Location",
            95 => "photoshop:State",
            101 => "photoshop:Country",
            103 => "photoshop:TransmissionReference",
            105 => "photoshop:Headline",
            110 => "photoshop:Credit",
            115 => "photoshop:Source",
            116 => "dc:rights",
            118 => "core:CreatorContactInfo",
            120 => "dc:description",
            122 => "photoshop:CaptionWriter",
            _ => continue,
        };
        let text = match is_utf8 {
            true => String::from_utf8_lossy(value).into_owned(),
            false => utf8_or_1252(value),
        };
        let text = text.trim_matches(['\0', ' ']);
        match number {
            55 => bag.push(name, Node::of(compact_date(text).unwrap_or_default())),
            _ => bag.push(name, Node::of(text)),
        }
    }
    bag
}

fn utf8_or_1252(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned(),
    }
}

/// "19870500": a month or a day of zeros is unknown.
fn compact_date(s: &str) -> Option<String> {
    if s.len() != 8 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (year, month, day) = (&s[..4], &s[4..6], &s[6..]);
    match (year, month, day) {
        ("0000", ..) => None,
        (_, "00", _) => Some(year.to_owned()),
        (_, _, "00") => Some(format!("{year}-{month}")),
        _ => Some(format!("{year}-{month}-{day}")),
    }
}

/// What an EXIF block tells, and the blocks of others it holds in a TIFF file.
#[derive(Default)]
pub(super) struct Exif {
    pub bag: Bag,
    pub iim: Vec<u8>,
    pub xmp: Vec<u8>,
}

pub(super) fn exif(tiff: Vec<u8>) -> Option<Exif> {
    use exif::{Context, In, Tag, Value};
    let mut reader = exif::Reader::new();
    reader.continue_on_error(true);
    let read = reader
        .read_raw(tiff)
        .or_else(|e| e.distill_partial_result(|_| {}))
        .ok()?;
    let field = |tag| read.get_field(tag, In::PRIMARY).map(|f| &f.value);
    let bytes = |number| match field(Tag(Context::Tiff, number)) {
        Some(Value::Byte(b) | Value::Undefined(b, _)) => b.clone(),
        // Some software writes IPTC as numbers, in the order of the file.
        Some(Value::Long(words)) if read.little_endian() => {
            words.iter().flat_map(|w| w.to_le_bytes()).collect()
        }
        Some(Value::Long(words)) => words.iter().flat_map(|w| w.to_be_bytes()).collect(),
        _ => Vec::new(),
    };
    let text = |tag| match field(tag) {
        Some(Value::Ascii(parts)) => {
            let text = utf8_or_1252(parts.first()?);
            Some(text.trim_matches(['\0', ' ']).to_owned())
        }
        _ => None,
    };
    let mut bag = Bag::default();
    for (tag, name) in [
        (Tag::ImageDescription, "dc:description"),
        (Tag::Artist, "dc:creator"),
        (Tag::Copyright, "dc:rights"),
    ] {
        bag.push(name, Node::of(text(tag).unwrap_or_default()));
    }
    // The fields Windows writes, in UTF-16.
    for (number, name) in [
        (0x9C9B, "dc:title"),
        (0x9C9D, "dc:creator"),
        (0x9C9E, "dc:subject"),
    ] {
        if bag.get(name).is_some() {
            continue;
        }
        let wide = bytes(number);
        let (text, _) = encoding_rs::UTF_16LE.decode_without_bom_handling(&wide);
        for part in text.trim_end_matches('\0').split(';') {
            bag.push(name, Node::of(part.trim()));
        }
    }
    if let Some(taken) = text(Tag::DateTimeOriginal)
        && let Some(day) = taken.get(..10)
        && !day.starts_with("0000")
    {
        bag.push("exif:DateTimeOriginal", Node::of(day.replace(':', "-")));
    }
    for (value, side, below, name) in [
        (
            Tag::GPSLatitude,
            Tag::GPSLatitudeRef,
            "S",
            "exif:GPSLatitude",
        ),
        (
            Tag::GPSLongitude,
            Tag::GPSLongitudeRef,
            "W",
            "exif:GPSLongitude",
        ),
    ] {
        let (Some(Value::Rational(parts)), Some(side)) = (field(value), text(side)) else {
            continue;
        };
        let part = |i: usize| parts.get(i).map_or(0.0, |r| r.to_f64());
        let degrees = part(0) + part(1) / 60.0 + part(2) / 3600.0;
        if degrees.is_finite() {
            let sign = if side.starts_with(below) { -1.0 } else { 1.0 };
            bag.push(name, Node::of((sign * degrees).to_string()));
        }
    }
    Some(Exif {
        bag,
        iim: bytes(0x83BB),
        xmp: bytes(0x02BC),
    })
}
