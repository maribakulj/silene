//! The forms a record is given in. One table: the API, OAI-PMH, the downloads,
//! the record page and the documentation all read it, so a format added here
//! is everywhere at once.

use crate::Settings;
use silene_formats::{Site, crm, dc, ead, iiif, lido, linked_art, spreadsheet};
use silene_model::Kind;
use silene_policy::Published;
use silene_store::Tree;
use std::io;

/// How a format is offered to harvesters.
#[derive(Debug, Clone, Copy)]
pub struct OaiFormat {
    pub prefix: &'static str,
    pub schema: &'static str,
    pub namespace: &'static str,
}

/// The records of a download, one by one, as others receive them.
pub type Items<'a> = &'a mut dyn Iterator<Item = Published>;
/// A record and all that stands below it, each with its depth.
pub type Units<'a> = &'a mut dyn Iterator<Item = (usize, Published)>;

/// How a format gives many records in one file: `/v1/export/{name}`.
#[derive(Debug, Clone, Copy)]
pub struct Export {
    pub name: &'static str,
    pub mime: &'static str,
    pub write: fn(Items, &Site, &mut dyn io::Write) -> io::Result<()>,
}

#[derive(Debug, Clone, Copy)]
pub enum Writer {
    /// A record by itself.
    One(fn(&Published, &Site) -> String),
    /// A document for each record that stands under no other, with all that is
    /// below it: too long to be held.
    Tree(fn(Units, &Site, &mut dyn io::Write) -> io::Result<()>),
}

#[derive(Debug, Clone, Copy)]
pub struct Format {
    /// The extension in the address: `/v1/records/{id}.{name}`.
    pub name: &'static str,
    /// How it is called on the record page.
    pub label: &'static str,
    pub mime: &'static str,
    /// The kinds of records that have this form; all when empty.
    pub kinds: &'static [Kind],
    /// What else a record needs to have it.
    pub applies: fn(&Published) -> bool,
    pub writer: Writer,
    /// It holds addresses of agents, places or records around this one.
    pub linked: bool,
    /// Only for a format written in XML, that every record of its kinds has.
    pub oai: Option<OaiFormat>,
    pub exports: &'static [Export],
}

impl Format {
    /// Whether `item`, as [`outgoing`] gives it, has this form.
    pub(crate) fn fits(&self, item: &Published) -> bool {
        (self.kinds.is_empty() || self.kinds.contains(&item.record.kind))
            && (matches!(self.writer, Writer::One(_)) || is_top(item))
            && (self.applies)(item)
    }

    /// Where a record is given in this form.
    pub(crate) fn path(&self, id: &str) -> String {
        if self.name == MANIFEST {
            return format!("/records/{id}/manifest");
        }
        format!("/v1/records/{id}.{}", self.name)
    }
}

/// Whether a record names nothing published above it.
fn is_top(item: &Published) -> bool {
    use silene_model::Relation::PartOf;
    let parts = item.record.relations.iter().filter_map(|r| match r {
        PartOf { link } => Some(link),
        _ => None,
    });
    let levels = item.record.archival.iter().flat_map(|a| &a.ancestors);
    parts
        .chain(levels)
        .filter_map(|l| l.record_id.as_deref())
        .all(|id| id == item.record.id)
}

/// Writes the document of a tree; a store that fails cuts it short, with an
/// error.
pub(crate) fn write_tree(
    write: fn(Units, &Site, &mut dyn io::Write) -> io::Result<()>,
    tree: Tree,
    settings: &Settings,
    out: &mut dyn io::Write,
) -> io::Result<()> {
    checked(
        tree.map(|unit| {
            let (depth, item) = unit?;
            Ok((depth, item.absolute(&settings.site.base_url)))
        }),
        |units| write(units, &settings.site, out),
    )
}

/// Gives what `items` hold to `work` up to the first error, which is then the
/// answer.
pub(crate) fn checked<T>(
    mut items: impl Iterator<Item = silene_store::Result<T>>,
    work: impl FnOnce(&mut dyn Iterator<Item = T>) -> io::Result<()>,
) -> io::Result<()> {
    let mut failed = None;
    let mut good = std::iter::from_fn(|| match items.next()? {
        Ok(item) => Some(item),
        Err(error) => {
            failed = Some(error);
            None
        }
    });
    let done = work(&mut good);
    match failed {
        Some(error) => Err(io::Error::other(error)),
        None => done,
    }
}

pub(crate) const CSV: &str = "csv";
pub(crate) const MANIFEST: &str = "manifest.json";
pub(crate) const LINKED_ART: &str = "jsonld";

pub fn default_formats() -> Vec<Format> {
    let every = Format {
        name: "json",
        label: "JSON",
        mime: "application/json",
        kinds: &[],
        applies: |_| true,
        linked: false,
        writer: Writer::One(|item, _| format!("{}\n", crate::api::record_json(item))),
        oai: None,
        exports: &[
            Export {
                name: "jsonl",
                mime: "application/jsonl",
                write: |items, _, out| {
                    for item in items {
                        writeln!(out, "{}", crate::api::record_value(&item))?;
                    }
                    Ok(())
                },
            },
            Export {
                name: CSV,
                mime: "text/csv; charset=utf-8",
                write: |items, site, out| spreadsheet::write(items, site, b',', out),
            },
        ],
    };
    vec![
        every,
        Format {
            name: "dc.xml",
            label: "Dublin Core",
            mime: "application/xml",
            linked: false,
            writer: Writer::One(dc::write),
            oai: Some(OaiFormat {
                prefix: "oai_dc",
                schema: "http://www.openarchives.org/OAI/2.0/oai_dc.xsd",
                namespace: "http://www.openarchives.org/OAI/2.0/oai_dc/",
            }),
            exports: &[],
            ..every
        },
        Format {
            name: "lido.xml",
            label: "LIDO",
            mime: "application/xml",
            kinds: &[
                Kind::HumanMadeObject,
                Kind::NaturalObject,
                Kind::Object,
                Kind::Image,
                Kind::Audiovisual,
            ],
            linked: false,
            writer: Writer::One(lido::write),
            oai: Some(OaiFormat {
                prefix: "lido",
                schema: "http://www.lido-schema.org/schema/v1.1/lido-v1.1.xsd",
                namespace: "http://www.lido-schema.org",
            }),
            exports: &[Export {
                name: "lido.xml",
                mime: "application/xml",
                write: write_lido,
            }],
            ..every
        },
        Format {
            name: "ead.xml",
            label: "EAD",
            mime: "application/xml",
            kinds: &[Kind::ArchivalUnit],
            linked: true,
            writer: Writer::Tree(|units, site, out| ead::write(units, site, out)),
            oai: Some(OaiFormat {
                prefix: "ead",
                schema: "http://www.loc.gov/ead/ead.xsd",
                namespace: "urn:isbn:1-931666-22-9",
            }),
            exports: &[],
            ..every
        },
        Format {
            name: LINKED_ART,
            label: "Linked Art",
            mime: linked_art::MEDIA_TYPE,
            linked: true,
            writer: Writer::One(|item, site| linked_art::object(item, site).to_string()),
            exports: &[],
            ..every
        },
        Format {
            name: "ttl",
            label: "CIDOC CRM (Turtle)",
            mime: "text/turtle; charset=utf-8",
            linked: true,
            writer: Writer::One(crm::turtle),
            exports: &[],
            ..every
        },
        Format {
            name: "nt",
            label: "CIDOC CRM (N-Triples)",
            mime: "application/n-triples",
            linked: true,
            writer: Writer::One(crm::ntriples),
            exports: &[Export {
                name: "nt",
                mime: "application/n-triples",
                write: |items, site, mut out| crm::write_ntriples(items, site, &mut out),
            }],
            ..every
        },
        Format {
            name: MANIFEST,
            label: "IIIF",
            mime: "application/ld+json;profile=\"http://iiif.io/api/presentation/3/context.json\"",
            applies: iiif::has_pictures,
            linked: false,
            writer: Writer::One(iiif::manifest),
            exports: &[],
            ..every
        },
    ]
}

fn write_lido(items: Items, site: &Site, out: &mut dyn io::Write) -> io::Result<()> {
    let around = lido::wrap([]);
    let end = around.rfind("</").unwrap_or(around.len());
    out.write_all(&around.as_bytes()[..end])?;
    for item in items {
        out.write_all(lido::write(&item, site).as_bytes())?;
    }
    out.write_all(&around.as_bytes()[end..])
}
