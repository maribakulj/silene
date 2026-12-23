//! Finding aids: EAD 2002, with its DTD or its schema, and EAD3.
//!
//! One [`SourceRecord`] per unit, down to the last component. The document is
//! walked, never held: memory follows the depth of the tree and the size of
//! one unit's own description.

mod access;
mod describe;
mod write;

use crate::{
    ReadError, ReadSummary, Sink,
    xml::{Attr, Builder, Doctype, Element, Node, Step, Walker},
};
use access::Access;
use describe::{describe, flat, name_of, prose, title_of};
use silene_model::*;
use std::{
    collections::HashSet,
    hash::{DefaultHasher, Hash, Hasher},
    io::BufRead,
    ops::ControlFlow,
    rc::Rc,
};

pub use write::write;

const MAX_UNITS: usize = 5_000_000;
/// What one unit may hold besides its components.
const MAX_UNIT_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    /// Today: a term of non-communicability in the past no longer hides a
    /// unit. Without it, any such term does.
    pub today: Option<Point>,
    /// The key of the finding aid when it gives none (the file's name).
    pub fallback_id: Option<String>,
}

fn malformed(reason: &str) -> ReadError {
    ReadError::Malformed {
        format: "EAD",
        reason: reason.to_owned(),
    }
}

/// Reads every unit of the finding aids of a document. Components come in
/// their order; the fonds comes after them, since a finding aid may describe
/// it up to its last line.
pub fn read(input: impl BufRead, options: &Options, sink: Sink) -> Result<ReadSummary, ReadError> {
    let mut walker = Walker::new(input, Doctype::Skip);
    let mut state = State::new(options);
    while let Some(step) = walker.step()? {
        if state.step(step, sink)?.is_break() {
            return Ok(state.summary);
        }
    }
    if state.count == 0 {
        return Err(malformed("no archival description (archdesc)"));
    }
    Ok(state.summary)
}

/// The units of an `<ead>` or `<archdesc>` already parsed, such as a harvested
/// answer. Any term of non-communicability hides its unit.
pub fn from_xml(ead: &Element) -> Result<Vec<SourceRecord>, ReadError> {
    from_xml_with(ead, &Options::default())
}

pub fn from_xml_with(ead: &Element, options: &Options) -> Result<Vec<SourceRecord>, ReadError> {
    fn walk(e: &Element, state: &mut State, sink: Sink) -> Result<(), ReadError> {
        let _ = state.step(
            Step::Open(Element {
                ns: e.ns.clone(),
                name: e.name.clone(),
                attrs: e.attrs.clone(),
                children: Vec::new(),
            }),
            sink,
        )?;
        for node in &e.children {
            match node {
                Node::Element(child) => walk(child, state, sink)?,
                Node::Text(t) => {
                    let _ = state.step(Step::Text(t.clone()), sink)?;
                }
            }
        }
        let _ = state.step(Step::Close, sink)?;
        Ok(())
    }
    let mut out = Vec::new();
    let mut state = State::new(options);
    walk(ead, &mut state, &mut |r| {
        out.push(r);
        ControlFlow::Continue(())
    })?;
    if state.count == 0 {
        return Err(malformed("no archival description (archdesc)"));
    }
    Ok(out)
}

/// A unit being read.
struct Unit {
    id: String,
    label: Option<Text>,
    /// The attributes of its element.
    attrs: Vec<Attr>,
    /// Its own description, component elements left out.
    own: Vec<Element>,
    size: usize,
    withheld: Vec<String>,
    /// Why neither it nor what is under it may be shown.
    hidden: Option<String>,
    /// Conditions of access and of use, its own or those above. Each condition
    /// of access is judged once, whatever the number of units under it.
    access: Rc<[(Text, Access)]>,
    rights: Vec<Text>,
    holder: Option<Agent>,
    /// Components seen, to number those without an identifier.
    components: usize,
    /// Its key and conditions are fixed: components were read under them.
    settled: bool,
    handed: bool,
}

impl Unit {
    /// Nothing is said of it, not even where it stands above another.
    fn is_closed(&self) -> bool {
        self.hidden.is_some() || self.access.iter().any(|(_, a)| *a == Access::Closed)
    }
}

enum Frame {
    Unit,
    /// `ead`, `dsc`, and anything around a finding aid; true when marked
    /// internal.
    Around(bool),
}

struct State<'a> {
    options: &'a Options,
    summary: ReadSummary,
    frames: Vec<Frame>,
    units: Vec<Unit>,
    builder: Builder,
    /// The finding aid's own key, and why it is not public, from its header.
    aid: Option<String>,
    unpublished: Option<String>,
    ids: HashSet<u64>,
    count: usize,
}

fn is_internal(attrs: &[Attr]) -> bool {
    attrs
        .iter()
        .any(|a| a.name == "audience" && a.value == "internal")
}

fn is_component(name: &str) -> bool {
    match name.strip_prefix('c') {
        Some("") => true,
        Some(n) => n.len() == 2 && n.bytes().all(|b| b.is_ascii_digit()),
        None => false,
    }
}

impl<'a> State<'a> {
    fn new(options: &'a Options) -> Self {
        Self {
            options,
            summary: ReadSummary::default(),
            frames: Vec::new(),
            units: Vec::new(),
            builder: Builder::default(),
            aid: None,
            unpublished: None,
            ids: HashSet::new(),
            count: 0,
        }
    }

    fn step(&mut self, step: Step, sink: Sink) -> Result<ControlFlow<()>, ReadError> {
        if !self.builder.is_empty() {
            if let Some(done) = self.builder.push(step)? {
                self.take(done)?;
            }
            return Ok(ControlFlow::Continue(()));
        }
        match step {
            Step::Open(e) if self.is_unit(&e) => {
                self.count += 1;
                if self.count > MAX_UNITS {
                    return Err(ReadError::TooLarge("more than five million units"));
                }
                // A component's own description comes before what it holds: it
                // can go. That of the fonds may go on after them.
                let flow = if self.units.len() > 1 {
                    self.hand_over(sink)
                } else {
                    self.settle();
                    ControlFlow::Continue(())
                };
                if let Some(parent) = self.units.last_mut() {
                    parent.components += 1;
                }
                self.open(e.attrs);
                self.frames.push(Frame::Unit);
                return Ok(flow);
            }
            Step::Open(e) if self.is_content(&e) => {
                self.builder.push(Step::Open(e))?;
            }
            Step::Open(e) => {
                if e.name == "ead" {
                    self.aid = None;
                    self.unpublished = None;
                }
                self.frames.push(Frame::Around(is_internal(&e.attrs)));
            }
            Step::Text(_) => {}
            Step::Close => {
                if let Some(Frame::Unit) = self.frames.pop() {
                    let flow = self.hand_over(sink);
                    self.units.pop();
                    return Ok(flow);
                }
            }
        }
        Ok(ControlFlow::Continue(()))
    }

    fn is_unit(&self, e: &Element) -> bool {
        match self.units.is_empty() {
            true => e.name == "archdesc",
            false => is_component(&e.name),
        }
    }

    /// The header, and all that stands directly in a unit but `dsc`.
    fn is_content(&self, e: &Element) -> bool {
        match self.frames.last() {
            Some(Frame::Unit) => e.name != "dsc",
            Some(Frame::Around(_)) => {
                self.units.is_empty() && matches!(e.name.as_str(), "eadheader" | "control")
            }
            None => false,
        }
    }

    fn take(&mut self, mut e: Element) -> Result<(), ReadError> {
        let Some(unit) = self.units.last_mut() else {
            self.header(&e);
            return Ok(());
        };
        if unit.settled {
            // The units handed over were judged without these.
            let late = |e: &Element| access::judge(&prose(e), self.options.today) != Access::Open;
            if flat(std::slice::from_ref(&e)).any(|e| e.name == "accessrestrict" && late(e)) {
                return Err(malformed(
                    "a condition of access stands after the components it bears on",
                ));
            }
        }
        if unit.handed {
            let reason = format!("{} stands after the components of {}", e.name, unit.id);
            self.summary.failed.push((self.count, reason));
            return Ok(());
        }
        if e.attr("audience") == Some("internal") {
            unit.withheld.push(e.name);
            return Ok(());
        }
        prune(&mut e, &mut unit.withheld);
        unit.size += weight(&e);
        if unit.size > MAX_UNIT_BYTES {
            return Err(ReadError::TooLarge("one unit of more than 64 MB"));
        }
        unit.own.push(e);
        Ok(())
    }

    fn header(&mut self, e: &Element) {
        self.aid = ["eadid", "recordid"]
            .iter()
            .find_map(|n| e.first(n))
            .and_then(|id| {
                id.value()
                    .or_else(|| id.attr("identifier").map(str::to_owned))
            });
        let status = |name| e.first(name).and_then(|s| s.attr("value"));
        let publication = status("publicationstatus").filter(|s| *s == "inProcess");
        let maintenance =
            status("maintenancestatus").filter(|s| s.starts_with("deleted") || *s == "cancelled");
        self.unpublished = publication
            .or(maintenance)
            .map(|s| format!("the finding aid is marked {s}"));
    }

    fn open(&mut self, attrs: Vec<Attr>) {
        let parent = self.units.last();
        let internal =
            is_internal(&attrs) || self.frames.iter().any(|f| matches!(f, Frame::Around(true)));
        let above = match parent {
            Some(parent) => parent.hidden.clone(),
            None => self.unpublished.clone(),
        };
        self.units.push(Unit {
            id: String::new(),
            label: None,
            attrs,
            own: Vec::new(),
            size: 0,
            withheld: Vec::new(),
            hidden: above.or_else(|| internal.then(|| "marked internal".to_owned())),
            access: parent.map(|p| p.access.clone()).unwrap_or_default(),
            rights: parent.map(|p| p.rights.clone()).unwrap_or_default(),
            holder: parent.and_then(|p| p.holder.clone()),
            components: 0,
            settled: false,
            handed: false,
        });
    }

    /// Gives the current unit its key, its title and its conditions of access.
    fn settle(&mut self) {
        let Some((unit, above)) = self.units.split_last_mut() else {
            return;
        };
        if std::mem::replace(&mut unit.settled, true) {
            return;
        }
        let did = unit.own.iter().find(|e| e.name == "did");
        let number = did.and_then(|d| d.first("unitid")).and_then(Element::value);
        let key = unit
            .attrs
            .iter()
            .find(|a| a.name == "id" && !a.value.is_empty())
            .map(|a| a.value.clone());
        let mut id = match (above.first(), above.last()) {
            (Some(aid), Some(parent)) => match key.or(number.clone()) {
                Some(key) if key.starts_with(&aid.id) => key,
                // The keys of components are unique within their file only.
                Some(key) => format!("{}#{key}", aid.id),
                None => format!("{}/{}", parent.id, parent.components),
            },
            _ => self
                .aid
                .clone()
                .or(number.clone())
                .or(self.options.fallback_id.clone())
                .or(key)
                .unwrap_or_else(|| "ead".to_owned()),
        };
        if !self.ids.insert(hash(&id)) {
            // "Dossier 1" under several series: its place tells it apart.
            let place: Vec<String> = above.iter().map(|u| u.components.to_string()).collect();
            id = format!("{id}@{}", place.join("."));
            self.ids.insert(hash(&id));
        }
        unit.id = id;
        unit.label = did
            .and_then(|d| d.first("unittitle"))
            .map(|t| Text::with_lang(title_of(t), t.lang()))
            .filter(|t| !t.value.is_empty())
            .or(number.map(Text::new));
        if let Some(name) = did.and_then(|d| d.first("repository")).and_then(name_of) {
            unit.holder = Some(Agent {
                names: vec![name],
                kind: AgentKind::Group,
                ..Agent::default()
            });
        }
        // A condition of its own replaces the one above.
        let texts = |name: &str| -> Vec<Text> {
            flat(&unit.own)
                .filter(|e| e.name == name)
                .map(|e| Text::with_lang(prose(e), e.lang()))
                .filter(|t| !t.value.is_empty())
                .collect()
        };
        let (access, rights) = (texts("accessrestrict"), texts("userestrict"));
        if !access.is_empty() {
            let judged = |t: Text| {
                let verdict = access::judge(&t.value, self.options.today);
                (t, verdict)
            };
            unit.access = access.into_iter().map(judged).collect();
        }
        if !rights.is_empty() {
            unit.rights = rights;
        }
    }

    fn hand_over(&mut self, sink: Sink) -> ControlFlow<()> {
        self.settle();
        let Some((unit, above)) = self.units.split_last_mut() else {
            return ControlFlow::Continue(());
        };
        if std::mem::replace(&mut unit.handed, true) {
            return ControlFlow::Continue(());
        }
        let ancestors = above
            .iter()
            .map(|u| Link {
                // Its title may be why it is closed.
                label: u.label.clone().filter(|_| !u.is_closed()),
                record_id: Some(u.id.clone()),
                uri: None,
            })
            .collect();
        let record = describe(unit, ancestors);
        unit.own = Vec::new();
        self.summary.read += 1;
        sink(record)
    }
}

fn hash(id: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    id.hash(&mut hasher);
    hasher.finish()
}

fn weight(e: &Element) -> usize {
    let attrs: usize = e.attrs.iter().map(|a| a.name.len() + a.value.len()).sum();
    let children = e.children.iter().map(|n| match n {
        Node::Element(e) => weight(e),
        Node::Text(t) => t.len(),
    });
    e.name.len() + attrs + children.sum::<usize>()
}

/// Takes out what is marked internal, at any depth.
fn prune(e: &mut Element, withheld: &mut Vec<String>) {
    let parent = e.name.clone();
    e.children.retain_mut(|n| {
        let Node::Element(child) = n else { return true };
        if child.attr("audience") == Some("internal") {
            withheld.push(format!("{parent}/{}", child.name));
            return false;
        }
        prune(child, withheld);
        true
    });
}
