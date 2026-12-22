//! The forms a record is given in. One table: the API, OAI-PMH, the record
//! page and the documentation all read it, so a format added here is
//! everywhere at once.

use crate::summary::{first_date, makers, media_url, title};
use silene_formats::{Site, xml::XmlWriter};
use silene_model::{IdentifierKind, NoteKind, RightScope, SubjectKind};
use silene_policy::Published;

/// How a format is offered to harvesters.
#[derive(Debug, Clone, Copy)]
pub struct OaiFormat {
    pub prefix: &'static str,
    pub schema: &'static str,
    pub namespace: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct Format {
    /// The extension in the address: `/v1/records/{id}.{name}`.
    pub name: &'static str,
    /// How it is called on the record page.
    pub label: &'static str,
    pub mime: &'static str,
    /// Which records have this form: LIDO is for objects, EAD for archives.
    pub applies: fn(&Published) -> bool,
    /// Called through [`Format::give`].
    pub write: fn(&Published, &Site) -> String,
    /// Only for a format written in XML.
    pub oai: Option<OaiFormat>,
}

impl Format {
    /// The record as others receive it.
    pub(crate) fn give(&self, item: &Published, site: &Site) -> String {
        (self.write)(&item.absolute(&site.base_url), site)
    }
}

pub fn default_formats() -> Vec<Format> {
    vec![
        Format {
            name: "json",
            label: "JSON",
            mime: "application/json",
            applies: |_| true,
            write: |item, _| format!("{}\n", crate::api::record_json(item)),
            oai: None,
        },
        Format {
            name: "dc",
            label: "Dublin Core",
            mime: "application/xml",
            applies: |_| true,
            write: dublin_core,
            oai: Some(OaiFormat {
                prefix: "oai_dc",
                schema: "http://www.openarchives.org/OAI/2.0/oai_dc.xsd",
                namespace: "http://www.openarchives.org/OAI/2.0/oai_dc/",
            }),
        },
    ]
}

/// The fifteen elements, unqualified. A maker the source is not sure of is a
/// contributor of nothing: they are left out rather than overstated.
fn dublin_core(item: &Published, site: &Site) -> String {
    let r = &item.record;
    let mut w = XmlWriter::document();
    w.open("oai_dc:dc")
        .attr(
            "xmlns:oai_dc",
            "http://www.openarchives.org/OAI/2.0/oai_dc/",
        )
        .attr("xmlns:dc", "http://purl.org/dc/elements/1.1/")
        .attr("xmlns:xsi", "http://www.w3.org/2001/XMLSchema-instance")
        .attr(
            "xsi:schemaLocation",
            "http://www.openarchives.org/OAI/2.0/oai_dc/ \
             http://www.openarchives.org/OAI/2.0/oai_dc.xsd",
        );
    let mut say = |name: &'static str, value: &str, lang: Option<&str>| {
        if !value.trim().is_empty() {
            w.open(name).attr_opt("xml:lang", lang).text(value).close();
        }
    };
    if r.titles.is_empty() {
        say("dc:title", &title(item), None);
    }
    for t in &r.titles {
        say("dc:title", &t.text.value, t.text.lang.as_deref());
    }
    for name in makers(item) {
        say("dc:creator", name, None);
    }
    for t in r.types.iter().flat_map(|c| &c.labels) {
        say("dc:type", &t.value, t.lang.as_deref());
    }
    if let Some(date) = first_date(item) {
        say("dc:date", &date.show(), None);
    }
    for s in &r.subjects {
        let label = match &s.kind {
            SubjectKind::Concept { concept } => concept.first_label(),
            SubjectKind::Agent { agent } => agent.first_name(),
            SubjectKind::Place { .. } | SubjectKind::Period { .. } | SubjectKind::Work { .. } => {
                None
            }
        };
        if let Some(label) = label {
            say("dc:subject", label, None);
        }
    }
    for n in &r.notes {
        let element = if n.kind == NoteKind::Extent {
            "dc:format"
        } else {
            "dc:description"
        };
        say(element, &n.text.value, n.text.lang.as_deref());
    }
    for c in r.materials.iter().chain(&r.techniques) {
        say("dc:format", c.first_label().unwrap_or_default(), None);
    }
    for l in &r.languages {
        say("dc:language", l, None);
    }
    say(
        "dc:identifier",
        &format!("{}/records/{}", site.base_url, item.id),
        None,
    );
    for i in r
        .identifiers
        .iter()
        .filter(|i| i.kind != IdentifierKind::Local)
    {
        say("dc:identifier", &i.value, None);
    }
    if let Some(url) = media_url(item) {
        say("dc:relation", &url, None);
    }
    for right in r.rights.iter().filter(|r| r.scope != RightScope::Metadata) {
        let text = right.statement.as_ref().map(|t| t.value.as_str());
        say(
            "dc:rights",
            text.or(right.uri.as_deref()).unwrap_or_default(),
            None,
        );
    }
    w.finish()
}
