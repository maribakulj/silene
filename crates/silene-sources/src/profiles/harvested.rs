//! Software read through its OAI-PMH server.

use crate::config::{Connection, Kind, under};
use crate::connector::{Connector, Item, Outcome, Sink, Start};
use crate::failure::{Code, Failure};
use crate::formats::{Vocabulary, records};
use crate::http::Client;
use crate::oai::{Harvested, Oai, Set};
use silene_model::{Concept, Media, MediaKind, SourceRecord, Text, Visibility};
use std::collections::HashMap;
use url::Url;

/// How a software serves OAI-PMH.
#[derive(Debug, Clone, Copy)]
pub struct Server {
    /// Where it answers, under the address of the installation.
    pub path: &'static str,
    /// What to prefer over the richest format it announces.
    pub prefers: &'static [&'static str],
    /// Its server gives only what the public catalogue shows.
    pub public: bool,
    /// The public page of a record, `{}` standing for the end of its OAI
    /// identifier, after the last `:`.
    pub page: Option<&'static str>,
    /// Its sets are collections a visitor knows.
    pub sets_are_collections: bool,
}

const PLAIN: Server = Server {
    path: "",
    prefers: &[],
    public: false,
    page: None,
    sets_are_collections: false,
};

pub fn server(kind: Kind) -> Option<Server> {
    Some(match kind {
        Kind::OaiPmh => PLAIN,
        Kind::Koha => Server {
            path: "cgi-bin/koha/oai.pl",
            // Without the items, which its "marc21" adds.
            prefers: &["marcxml"],
            public: true,
            page: Some("cgi-bin/koha/opac-detail.pl?biblionumber={}"),
            ..PLAIN
        },
        // An outgoing connector of PMB gives what the librarian put in its
        // sets: only they know whether it is what the catalogue shows.
        Kind::Pmb => Server {
            path: "ws/connector_out.php",
            ..PLAIN
        },
        Kind::Atom => Server {
            path: ";oai",
            // It announces EAD and has it only for the descriptions somebody
            // generated: one empty page for each of the others.
            prefers: &["oai_dc"],
            public: true,
            sets_are_collections: true,
            ..PLAIN
        },
        Kind::Archivesspace => Server {
            path: "oai",
            prefers: &["oai_ead"],
            public: true,
            page: Some("{}"),
            ..PLAIN
        },
        Kind::MuseumDigital => Server {
            path: "oai/",
            public: true,
            page: Some("object/{}"),
            ..PLAIN
        },
        Kind::Dspace => Server {
            path: "server/oai/request",
            public: true,
            ..PLAIN
        },
        Kind::OmekaClassic => Server {
            path: "oai-pmh-repository/request",
            public: true,
            ..PLAIN
        },
        _ => return None,
    })
}

pub struct Harvest {
    client: Client,
    /// The installation, for the pages of its records.
    site: Url,
    endpoint: Url,
    server: Server,
    kind: Kind,
    format: Option<String>,
    set: Option<String>,
}

impl Harvest {
    pub fn new(connection: &Connection, server: Server, client: Client) -> Result<Self, Failure> {
        let typed = connection.url()?;
        let end = server.path.trim_end_matches('/');
        let mut endpoint = typed.clone();
        let mut site = typed.clone();
        if end.is_empty() {
            // The address is the endpoint's own.
        } else if let Some(root) = typed.path().trim_end_matches('/').strip_suffix(end) {
            site.set_path(root);
            site.set_query(None);
        } else if typed.query().is_none() {
            endpoint = under(&typed, server.path);
        }
        Ok(Self {
            client,
            site,
            endpoint,
            server,
            kind: connection.kind,
            format: connection.options.format.clone(),
            set: connection.options.set.clone(),
        })
    }

    fn oai(&self) -> Oai<'_> {
        Oai {
            client: &self.client,
            base: self.endpoint.clone(),
        }
    }

    /// The format to ask for.
    fn prefix(&self, oai: &Oai<'_>) -> Result<(String, Vocabulary), Failure> {
        let known: Vec<(String, Vocabulary)> = oai
            .formats()?
            .into_iter()
            .filter_map(|f| Vocabulary::of(&f.namespace, &f.prefix).map(|v| (f.prefix, v)))
            .collect();
        let named = |name: &str| known.iter().find(|(p, _)| p == name).cloned();
        let chosen = match &self.format {
            Some(name) => named(name),
            None => {
                let preferred = self.server.prefers.iter().find_map(|p| named(p));
                preferred.or_else(|| known.iter().min_by_key(|(_, v)| *v).cloned())
            }
        };
        chosen.ok_or_else(|| Failure::new(Code::NoKnownFormat, "OAI-PMH"))
    }

    fn page(&self, id: &str) -> Option<String> {
        let last = id.rsplit(':').next()?;
        let path = self.server.page?.replace("{}", last);
        Some(under(&self.site, &path).into())
    }

    fn convert(&self, harvested: &Harvested<'_>, sets: &HashMap<String, String>) -> Vec<Item> {
        let id = &harvested.id;
        let mut found = match records(harvested.metadata, Some(id)) {
            Ok(found) => found,
            Err(reason) => {
                return vec![Item::Failed {
                    id: Some(id.clone()),
                    reason,
                }];
            }
        };
        for source in &mut found {
            self.complete(source, harvested, sets);
        }
        found
            .into_iter()
            .map(|r| Item::Record(Box::new(r)))
            .collect()
    }

    fn complete(
        &self,
        source: &mut SourceRecord,
        harvested: &Harvested<'_>,
        sets: &HashMap<String, String>,
    ) {
        if self.server.public && source.visibility == Visibility::Unknown {
            source.visibility = Visibility::Public;
        }
        let record = &mut source.record;
        let whole = record.id == harvested.id;
        if whole && !record.media.iter().any(|m| m.kind == MediaKind::Page) {
            record.media.extend(self.page(&harvested.id).map(|url| Media {
                url,
                kind: MediaKind::Page,
                ..Media::default()
            }));
        }
        record.modified = record.modified.take().or(harvested.datestamp.clone());
        for name in harvested.sets.iter().filter_map(|s| sets.get(s)) {
            let known = record.collections.iter().any(|c| {
                c.labels.iter().any(|l| l.value.eq_ignore_ascii_case(name))
            });
            if !known {
                record.collections.push(Concept {
                    labels: vec![Text::new(name)],
                    ids: Vec::new(),
                });
            }
        }
    }
}

/// Past this many, sets are subjects or journals, not collections.
const MAX_SETS: usize = 5000;

impl Connector for Harvest {
    fn read(&self, start: &Start, sink: Sink<'_>) -> Result<Outcome, Failure> {
        if self.kind == Kind::Koha {
            super::koha::check(&self.client, &self.site)?;
        }
        let oai = self.oai();
        let (prefix, vocabulary) = self.prefix(&oai)?;
        let sets: HashMap<String, String> = if self.server.sets_are_collections {
            let list = oai.sets(MAX_SETS)?;
            list.into_iter().map(|Set { spec, name }| (spec, name)).collect()
        } else {
            HashMap::new()
        };
        // A finding aid is many records and its deletion names only one of
        // them: only a full reading sees the others go.
        let whole = vocabulary == Vocabulary::Ead && start.since.is_some();
        let from = Start {
            since: start.since.clone().filter(|_| !whole),
            resume: start.resume.clone(),
        };
        let outcome = oai.harvest(
            &prefix,
            self.set.as_deref(),
            &from,
            |h| self.convert(h, &sets),
            sink,
        )?;
        Ok(Outcome {
            was_full: whole,
            ..outcome
        })
    }
}
