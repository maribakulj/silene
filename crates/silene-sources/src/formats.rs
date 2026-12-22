//! From an element inside an OAI-PMH or SRU answer to records: which reader
//! reads it, and what the record is called in its source.

use silene_formats::xml::{Attr, Element, Node};
use silene_formats::{ReadError, dc, ead, lido, marc};
use silene_model::{Identifier, IdentifierKind, Link, Point, Relation, SourceRecord, SubjectKind};

/// A vocabulary Silene reads, the richest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Vocabulary {
    Lido,
    Marc,
    Ead,
    Mods,
    DcTerms,
    Dc,
}

impl Vocabulary {
    /// From the namespace a server announces, and from the name it gives the
    /// format when the namespace says nothing.
    pub fn of(namespace: &str, prefix: &str) -> Option<Self> {
        let ns = namespace.to_ascii_lowercase();
        let name = prefix.to_ascii_lowercase();
        let any = |marks: &[&str]| marks.iter().any(|m| ns.contains(m) || name.contains(m));
        Some(if any(&["lido"]) {
            Self::Lido
        } else if any(&["marc21/slim", "marcxml", "unimarc", "marcxchange", "marc21"]) {
            Self::Marc
        } else if any(&["1-931666-22-9", "loc.gov/ead", "archivists.org/ns/ead"])
            || name.split('_').any(|w| w.starts_with("ead"))
        {
            Self::Ead
        } else if any(&["loc.gov/mods"]) {
            Self::Mods
        } else if any(&["purl.org/dc/terms", "qualifieddc", "qdc", "dcterms"]) {
            Self::DcTerms
        } else if any(&[
            "oai_dc",
            "purl.org/dc/elements",
            "dublincore",
            "dublin-core",
        ]) || name == "dc"
        {
            Self::Dc
        } else {
            return None;
        })
    }
}

/// The records of `data`, under the names the source gives them.
/// `today` tells which archives are communicable by now.
///
/// `id` is what the source calls the whole answer (the OAI header's
/// identifier, SRU's `recordIdentifier`): deletions name it, so it is the
/// record's identifier whatever the format holds.
pub fn records(
    data: &Element,
    id: Option<&str>,
    today: Option<Point>,
) -> Result<Vec<SourceRecord>, String> {
    let read = |r: Result<SourceRecord, ReadError>| r.map(|r| vec![r]).map_err(|e| e.to_string());
    let mut found = if let Some(one) = within(data, |e| e.name == "lido") {
        read(lido::from_xml(one))?
    } else if data.name == "record" && data.first("leader").is_some() {
        read(marc::from_xml(data, &marc::Options::default()))?
    } else if let Some(notice) = within(data, |e| e.name == "notice" && e.first("f").is_some()) {
        let options = marc::Options {
            flavour: Some(marc::Flavour::Unimarc),
            encoding: None,
        };
        read(marc::from_xml(&pmb(notice), &options))?
    } else if let Some(one) = within(data, |e| e.name == "ead") {
        let options = ead::Options {
            today,
            fallback_id: id.map(str::to_owned),
        };
        ead::from_xml_with(one, &options).map_err(|e| e.to_string())?
    } else {
        read(dc::from_xml(data))?
    };
    match id {
        Some(id) => rename(&mut found, id),
        None if found.iter().any(|r| r.record.id.is_empty()) => {
            return Err("a record without an identifier".to_owned());
        }
        None => {}
    }
    Ok(found)
}

/// PMB's own writing of UNIMARC, as MARCXML: `<f c="200" ind="1 "><s c="a">`.
fn pmb(notice: &Element) -> Element {
    let element = |name: &str, attrs: Vec<(&str, &str)>, children| Element {
        ns: "".into(),
        name: name.to_owned(),
        attrs: attrs
            .into_iter()
            .map(|(name, value)| Attr {
                ns: "".into(),
                name: name.to_owned(),
                value: value.to_owned(),
            })
            .collect(),
        children,
    };
    let mut leader = [' '; 24];
    for (name, place) in [("rs", 5), ("dt", 6), ("bl", 7), ("hl", 8), ("el", 17)] {
        let code = notice.first(name).and_then(Element::value);
        leader[place] = code.and_then(|c| c.chars().next()).unwrap_or(' ');
    }
    let leader = Node::Text(leader.iter().collect());
    let mut children = vec![Node::Element(element("leader", vec![], vec![leader]))];
    for field in notice.all("f") {
        let tag = field.attr("c").unwrap_or_default();
        let parts: Vec<_> = field
            .all("s")
            .map(|s| {
                let code = s.attr("c").unwrap_or_default();
                Node::Element(element(
                    "subfield",
                    vec![("code", code)],
                    s.children.clone(),
                ))
            })
            .collect();
        children.push(Node::Element(if parts.is_empty() {
            let text = field.children.clone();
            element("controlfield", vec![("tag", tag)], text)
        } else {
            let both = field.attr("ind").unwrap_or_default();
            let (first, second) = (both.get(..1), both.get(1..2));
            let (first, second) = (first.unwrap_or(" "), second.unwrap_or(" "));
            let attrs = vec![("tag", tag), ("ind1", first), ("ind2", second)];
            element("datafield", attrs, parts)
        }));
    }
    element("record", vec![], children)
}

/// The element itself, or its only child: wrappers like `lidoWrap`.
fn within(data: &Element, is: impl Fn(&Element) -> bool) -> Option<&Element> {
    std::iter::once(data).chain(data.elements()).find(|e| is(e))
}

/// Gives the main record the source's identifier, and every other name the
/// same change, so that links between records still lead somewhere.
fn rename(records: &mut [SourceRecord], id: &str) {
    // The fonds comes after its parts.
    let Some(main) = records.last() else { return };
    let own = main.record.id.clone();
    let several = records.len() > 1;
    let inside: Vec<String> = records.iter().map(|r| r.record.id.clone()).collect();
    // "KOHA-OAI:12" holds record 12, so record 34 is "KOHA-OAI:34".
    let around = id
        .strip_suffix(own.as_str())
        .filter(|p| !own.is_empty() && p.ends_with([':', '/']))
        .map(str::to_owned);
    let renamed = |name: &str| {
        if name == own {
            id.to_owned()
        } else if several && inside.iter().any(|i| i == name) {
            // The parts of a finding aid are named within it only.
            format!("{id}#{name}")
        } else if let Some(prefix) = &around {
            format!("{prefix}{name}")
        } else {
            name.to_owned()
        }
    };
    for source in records {
        let record = &mut source.record;
        let old = std::mem::take(&mut record.id);
        record.id = renamed(&old);
        if !old.is_empty() && !record.identifiers.iter().any(|i| i.value == old) {
            record.identifiers.push(Identifier {
                value: old,
                kind: IdentifierKind::Local,
                source: None,
            });
        }
        let relink = |link: &mut Link| {
            if let Some(name) = &mut link.record_id {
                *name = renamed(name);
            }
        };
        for relation in &mut record.relations {
            match relation {
                Relation::PartOf { link }
                | Relation::HasPart { link }
                | Relation::Reproduces { link }
                | Relation::ShownIn { link }
                | Relation::Shows { link }
                | Relation::Related { link, .. } => relink(link),
            }
        }
        for subject in &mut record.subjects {
            if let SubjectKind::Work { link } = &mut subject.kind {
                relink(link);
            }
        }
        for link in record.archival.iter_mut().flat_map(|a| &mut a.ancestors) {
            relink(link);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notice_of_pmb() {
        let xml = include_bytes!("../tests/fixtures/recorded/pmb-8.1.1.8-notice.xml");
        let notice = silene_formats::xml::parse(&xml[..]).unwrap();
        let read = records(&notice, Some("oai:q:1"), None).unwrap().remove(0);
        let record = read.record;
        assert_eq!(record.title().unwrap().value, "Silene visible 1");
        assert_eq!(record.languages, ["fr"]);
        assert!(!read.unread.is_empty());
        let said = serde_json::to_string(&record).unwrap();
        assert!(
            said.contains("Martin, Anne") && !said.contains("id:1"),
            "{said}"
        );
    }
}
