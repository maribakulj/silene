//! Software read through its OAI-PMH server.

use super::{Access, koha};
use crate::config::{Connection, Kind, under, with_query};
use crate::connector::{Collection, Connector, Cursor, Item, Plan, Sink, Start};
use crate::failure::{Code, Failure};
use crate::formats::{Vocabulary, records};
use crate::http::Client;
use crate::json::{Api, PageStyle, Size, text_at};
use crate::oai::{Harvested, OVERLAP_SECONDS, Oai, Set};
use silene_model::{Concept, Domain, Media, MediaKind, Point, SourceRecord, Text, Visibility};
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
    /// For how long, in seconds, it may go on giving the copy it made of a
    /// record that has changed since.
    pub copies_for: i64,
}

const PLAIN: Server = Server {
    path: "",
    prefers: &[],
    public: false,
    page: None,
    sets_are_collections: false,
    copies_for: 0,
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
            // "Durée du cache", a day where the setting is empty.
            copies_for: 24 * 3600,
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

fn known_formats(oai: &Oai<'_>) -> Result<Vec<(String, Vocabulary)>, Failure> {
    let all = oai.formats()?.into_iter();
    Ok(all
        .filter_map(|f| Vocabulary::of(&f.namespace, &f.prefix).map(|v| (f.prefix, v)))
        .collect())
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
    check_pages: bool,
    today: Option<Point>,
}

impl Harvest {
    pub fn new(
        connection: &Connection,
        server: Server,
        access: &Access<'_>,
    ) -> Result<Self, Failure> {
        let client = access.signed_client(connection)?;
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
            set: connection.options.sets.first().cloned(),
            check_pages: connection.options.check_pages,
            today: access.today,
        })
    }

    fn oai(&self) -> Oai<'_> {
        Oai {
            client: &self.client,
            base: self.endpoint.clone(),
            // A change is asked for again until no older copy can hide it.
            overlap: OVERLAP_SECONDS + self.server.copies_for,
        }
    }

    pub fn other_formats(&self) -> Result<Vec<String>, Failure> {
        let oai = self.oai();
        let (_, chosen) = self.prefix(&oai)?;
        let mut known = known_formats(&oai)?;
        known.retain(|(_, v)| *v != chosen);
        known.sort_by_key(|(_, v)| *v);
        known.dedup_by_key(|(_, v)| *v);
        Ok(known.into_iter().map(|(prefix, _)| prefix).collect())
    }

    /// The format to ask for.
    fn prefix(&self, oai: &Oai<'_>) -> Result<(String, Vocabulary), Failure> {
        let known = known_formats(oai)?;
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

    /// museum-digital: its OAI-PMH server has no sets, and one instance holds
    /// hundreds of museums. Its search ("institution:1") lists the objects of
    /// one, and OAI-PMH gives each.
    fn searched(
        &self,
        oai: &Oai<'_>,
        prefix: &str,
        search: &str,
        start: &Start,
        sink: Sink<'_>,
    ) -> Result<Cursor, Failure> {
        let api = Api {
            records: String::new(),
            id: "objekt_id".to_owned(),
            paging: PageStyle::Offset {
                param: "startwert".to_owned(),
                size: Size::new("limit", 100),
            },
            total: Some("total".to_owned()),
        };
        let url = with_query(&under(&self.site, "json/objects"), &[("s", search)]);
        let since = start.since.as_deref().and_then(|s| s.get(..10));
        api.read(
            &self.client,
            &url,
            start,
            |row| {
                let Some(id) = text_at(row, "objekt_id") else {
                    return Ok(Vec::new());
                };
                let changed = text_at(row, "objekt_erfasst_am");
                if let (Some(changed), Some(since)) = (&changed, since)
                    && changed.as_str() < since
                {
                    return Ok(Vec::new());
                }
                let Some(record) = oai.record(&id, prefix)? else {
                    return Ok(vec![Item::Gone(id)]);
                };
                let Some(metadata) = record.first("metadata").and_then(|m| m.elements().next())
                else {
                    return Ok(vec![Item::Gone(id)]);
                };
                let harvested = Harvested {
                    id,
                    datestamp: record
                        .at(&["header", "datestamp"])
                        .and_then(silene_formats::xml::Element::value),
                    sets: Vec::new(),
                    metadata,
                };
                self.convert(&harvested, &HashMap::new(), false)
            },
            sink,
        )
    }

    fn page(&self, id: &str) -> Option<String> {
        let last = id.rsplit(':').next()?;
        let path = self.server.page?.replace("{}", last);
        Some(under(&self.site, &path).into())
    }

    fn convert(
        &self,
        harvested: &Harvested<'_>,
        sets: &HashMap<String, String>,
        look: bool,
    ) -> Result<Vec<Item>, Failure> {
        let id = &harvested.id;
        let mut found = match records(harvested.metadata, Some(id), self.today) {
            Ok(found) => found,
            Err(reason) => {
                return Ok(vec![Item::Failed {
                    id: Some(id.clone()),
                    reason,
                }]);
            }
        };
        let hidden = look && !koha::is_shown(&self.client, &self.site, id)?;
        for source in &mut found {
            self.complete(source, harvested, sets);
            if hidden {
                source.visibility = Visibility::Hidden("no public page".to_owned());
            }
        }
        Ok(found.into_iter().map(Item::from).collect())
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
        if self.kind == Kind::Atom {
            // Its Dublin Core does not say that it describes archives.
            record.domain = Domain::Archive;
            record.kind = silene_model::Kind::ArchivalUnit;
        }
        let whole = record.id == harvested.id;
        if whole && !record.media.iter().any(|m| m.kind == MediaKind::Page) {
            record
                .media
                .extend(self.page(&harvested.id).map(|url| Media {
                    url,
                    kind: MediaKind::Page,
                    ..Media::default()
                }));
        }
        record.modified = record.modified.take().or(harvested.datestamp.clone());
        for name in harvested.sets.iter().filter_map(|s| sets.get(s)) {
            let known = record
                .collections
                .iter()
                .any(|c| c.labels.iter().any(|l| l.value.eq_ignore_ascii_case(name)));
            if !known {
                record.collections.push(Concept {
                    labels: vec![Text::new(name)],
                    ids: Vec::new(),
                    ..Concept::default()
                });
            }
        }
    }
}

/// Past this many, sets are subjects or journals, not collections.
const MAX_SETS: usize = 5000;
/// What a person can choose from.
const MAX_CHOICES: usize = 500;

impl Connector for Harvest {
    fn collections(&self) -> Result<Vec<Collection>, Failure> {
        if self.kind == Kind::MuseumDigital {
            return Ok(Vec::new());
        }
        match self.oai().sets(MAX_CHOICES) {
            Ok(sets) => Ok(sets
                .into_iter()
                .map(|Set { spec, name }| Collection {
                    label: if name.is_empty() { spec.clone() } else { name },
                    key: spec,
                    count: None,
                })
                .collect()),
            // "This repository has no sets."
            Err(f) if f.code == Code::ProtocolError => Ok(Vec::new()),
            Err(f) => Err(f),
        }
    }

    fn institution(&self) -> Result<Option<String>, Failure> {
        let name = self.oai().identify()?.name;
        Ok(Some(name).filter(|n| !n.is_empty()))
    }

    fn plan(&self, since: Option<&str>) -> Result<Plan, Failure> {
        if since.is_none() {
            return Ok(Plan::Full);
        }
        // A finding aid is many records and its deletion names only one of
        // them: only a full reading sees the others go.
        let (_, vocabulary) = self.prefix(&self.oai())?;
        Ok(match vocabulary {
            Vocabulary::Ead => Plan::Full,
            _ => Plan::Changes,
        })
    }

    fn read(&self, start: &Start, sink: Sink<'_>) -> Result<Cursor, Failure> {
        let mut look = false;
        if self.kind == Kind::Koha {
            match koha::check(&self.client, &self.site) {
                Err(f) if f.code == Code::UnsafeVersion && self.check_pages => look = true,
                checked => checked?,
            }
        }
        let oai = self.oai();
        let (prefix, _) = self.prefix(&oai)?;
        if let (Kind::MuseumDigital, Some(search)) = (self.kind, &self.set) {
            return self.searched(&oai, &prefix, search, start, sink);
        }
        let sets: HashMap<String, String> = if self.server.sets_are_collections {
            let list = oai.sets(MAX_SETS)?;
            list.into_iter()
                .map(|Set { spec, name }| (spec, name))
                .collect()
        } else {
            HashMap::new()
        };
        oai.harvest(
            &prefix,
            self.set.as_deref(),
            start,
            |h| self.convert(h, &sets, look),
            sink,
        )
    }
}
