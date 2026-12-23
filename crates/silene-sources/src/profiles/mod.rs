//! One reading for each software: what its public interface shows, and what it
//! says of what may be seen.

pub mod collectionspace;
pub mod collectiveaccess;
pub mod dspace;
pub mod harvested;
pub mod koha;
pub mod omeka;
pub mod phraseanet;
pub mod piwigo;
pub mod resourcespace;

use crate::config::{Connection, Credential, Kind, Secrets};
use crate::connector::{Connector, Cursor, Item, Plan, Sink, Start};
use crate::failure::{Code, Failure};
use crate::files::Files;
use crate::formats::records;
use crate::http::{Cancel, Client, Network};
use crate::json::{Api, text_at};
use crate::rows::{Mapper, News};
use crate::search::Index;
use crate::sru::{Found, Reading, Sru};
use silene_formats::mapping::Mapping;
use silene_formats::table::{Row, row};
use silene_model::{Identifier, IdentifierKind, Media, MediaKind, Note, NoteKind, Point, Text};
use std::path::{Path, PathBuf};
use url::Url;

/// What a connection is opened with.
pub struct Access<'a> {
    pub network: &'a Network,
    pub secrets: &'a dyn Secrets,
    pub cancel: &'a Cancel,
    /// To know which archives are communicable by now.
    pub today: Option<Point>,
    /// The only folders of this machine to read from. `None`: any, on the
    /// computer of the person who chooses.
    pub folders: Option<&'a [PathBuf]>,
    /// The folder of Silene itself: a file is only there once it is whole.
    pub own: Option<&'a Path>,
}

impl Access<'_> {
    pub fn client(&self, connection: &Connection) -> Result<Client, Failure> {
        connection.client(self.network, self.cancel)
    }

    /// With the account of the connection, if it has one, as any web server
    /// takes it.
    pub(crate) fn signed_client(&self, connection: &Connection) -> Result<Client, Failure> {
        let client = self.client(connection)?;
        match connection.secret(self.secrets)? {
            None => Ok(client),
            Some(Credential::Password { user, password }) => {
                client.with_basic(&connection.url()?, &user, &password)
            }
            Some(Credential::Key { key, .. }) => {
                let bearer = format!("Bearer {key}");
                client.with_header(&connection.url()?, "authorization", bearer)
            }
        }
    }
}

/// Several sets of one source, one after the other. A record in two of them
/// comes twice, the same.
struct Several(Vec<Box<dyn Connector>>);

impl Connector for Several {
    fn plan(&self, since: Option<&str>) -> Result<Plan, Failure> {
        self.0.first().map_or(Ok(Plan::Full), |c| c.plan(since))
    }

    fn read(&self, start: &Start, sink: Sink<'_>) -> Result<Cursor, Failure> {
        let resumed = start.resume.as_deref().and_then(|r| r.split_once(' '));
        let (from, mut resume) = match resumed {
            Some((n, point)) => (n.parse().unwrap_or(0), Some(point.to_owned())),
            None => (0, None),
        };
        let mut cursor = None;
        for (n, one) in self.0.iter().enumerate().skip(from) {
            let start = Start {
                since: start.since.clone(),
                resume: resume.take().filter(|r| !r.is_empty()),
            };
            let end = one.read(&start, &mut |item| match item {
                Item::Checkpoint(point) => sink(Item::Checkpoint(format!("{n} {point}"))),
                // The sets overlap: their sizes do not add up.
                Item::Announced(_) => Ok(()),
                other => sink(other),
            })?;
            // The first one began before the others.
            cursor = cursor.or(end);
            sink(Item::Checkpoint(format!("{} ", n + 1)))?;
        }
        // A resumed reading does not know when its first set was read.
        Ok(cursor.filter(|_| from == 0))
    }
}

/// The server to harvest. For a software with its own interface, naming a
/// format means OAI-PMH.
fn harvested(connection: &Connection) -> Option<harvested::Server> {
    let own = matches!(connection.kind, Kind::Dspace | Kind::OmekaClassic);
    harvested::server(connection.kind).filter(|_| !own || connection.options.format.is_some())
}

/// Whether Silene chooses the format, on a first page that costs one request:
/// not where each record has a request of its own.
pub fn chooses_format(connection: &Connection) -> bool {
    let options = &connection.options;
    harvested(connection).is_some()
        && options.format.is_none()
        && !options.check_pages
        && connection.kind != Kind::MuseumDigital
}

/// What else an OAI-PMH server offers, the richest first, when nobody named
/// a format: one of each vocabulary, without the one Silene would choose.
pub fn other_formats(connection: &Connection, access: &Access<'_>) -> Result<Vec<String>, Failure> {
    match harvested(connection) {
        Some(server) if connection.options.format.is_none() => {
            harvested::Harvest::new(connection, server, access)?.other_formats()
        }
        _ => Ok(Vec::new()),
    }
}

/// The reader of a connection. Nothing is asked of the source yet.
pub fn open(
    connection: &Connection,
    mapping: Option<&Mapping>,
    access: &Access<'_>,
) -> Result<Box<dyn Connector>, Failure> {
    let options = &connection.options;
    if options.sets.len() > 1 {
        let one = |set: &String| {
            let mut connection = connection.clone();
            connection.options.sets = vec![set.clone()];
            open(&connection, mapping, access)
        };
        let all: Result<_, _> = options.sets.iter().map(one).collect();
        return Ok(Box::new(Several(all?)));
    }
    if let Some(server) = harvested(connection) {
        return Ok(Box::new(harvested::Harvest::new(
            connection, server, access,
        )?));
    }
    Ok(match connection.kind {
        Kind::OmekaS => Box::new(omeka::OmekaS::new(connection, access)?),
        Kind::OmekaClassic => Box::new(omeka::OmekaClassic::new(connection, access)?),
        Kind::Dspace => Box::new(dspace::Dspace::new(connection, access)?),
        Kind::Piwigo => Box::new(piwigo::Piwigo::new(connection, access)?),
        Kind::Collectionspace => {
            Box::new(collectionspace::CollectionSpace::new(connection, access)?)
        }
        Kind::Collectiveaccess => {
            Box::new(collectiveaccess::CollectiveAccess::new(connection, access)?)
        }
        Kind::Sru => Box::new(SruSource {
            client: access.signed_client(connection)?,
            connection: connection.clone(),
            today: access.today,
        }),
        Kind::Resourcespace => Box::new(resourcespace::ResourceSpace::new(
            connection, mapping, access,
        )?),
        Kind::Phraseanet => Box::new(phraseanet::Phraseanet::new(connection, mapping, access)?),
        Kind::Elasticsearch | Kind::Opensearch | Kind::Solr => {
            Box::new(Index::new(connection, mapping, access)?)
        }
        Kind::JsonApi => Box::new(JsonSource::new(connection, mapping, access)?),
        Kind::File | Kind::Folder => Box::new(Files::new(connection, mapping, access)?),
        // Harvested: they never come here.
        Kind::Koha
        | Kind::Pmb
        | Kind::Atom
        | Kind::Archivesspace
        | Kind::MuseumDigital
        | Kind::OaiPmh => return Err(Code::BadConfiguration.into()),
    })
}

/// The installation: `typed` cut before the first of these marks, where the
/// address of a page or of the interface itself was given.
pub(crate) fn root(typed: &Url, marks: &[&str]) -> Url {
    let mut url = typed.clone();
    url.set_query(None);
    url.set_fragment(None);
    let path = url.path().to_owned();
    if let Some(at) = marks.iter().filter_map(|m| path.find(m)).min() {
        url.set_path(&path[..at]);
    }
    url
}

pub(crate) fn media(url: impl Into<String>, kind: MediaKind) -> Media {
    Media {
        url: url.into(),
        kind,
        ..Media::default()
    }
}

pub(crate) fn number(value: String, kind: IdentifierKind) -> Identifier {
    Identifier {
        value,
        kind,
        source: None,
    }
}

pub(crate) fn note(kind: NoteKind, text: String) -> Note {
    Note {
        kind,
        text: Text::new(text),
        label: None,
    }
}

/// An interface no profile knows, as [`crate::json::propose_api`] read it.
struct JsonSource {
    client: Client,
    address: Url,
    api: Api,
    mapper: Mapper,
}

impl JsonSource {
    fn new(
        connection: &Connection,
        mapping: Option<&Mapping>,
        access: &Access<'_>,
    ) -> Result<Self, Failure> {
        let api = connection.options.api.clone();
        let api = api.ok_or_else(|| Failure::new(Code::BadConfiguration, "api"))?;
        let address = connection.url()?;
        Ok(Self {
            client: access.signed_client(connection)?,
            address,
            api,
            mapper: Mapper::new(mapping),
        })
    }
}

impl Connector for JsonSource {
    fn plan(&self, _: Option<&str>) -> Result<Plan, Failure> {
        Ok(Plan::Full)
    }

    fn unmapped(&self) -> Vec<Row> {
        self.mapper.unmapped()
    }

    fn news(&self) -> News {
        self.mapper.news()
    }

    fn read(&self, start: &Start, sink: Sink<'_>) -> Result<Cursor, Failure> {
        let convert = |value: &serde_json::Value| {
            let id = text_at(value, &self.api.id).unwrap_or_default();
            Ok(vec![self.mapper.keyed(row(value), &id).into()])
        };
        self.api
            .read(&self.client, &self.address, start, convert, sink)?;
        Ok(None)
    }
}

struct SruSource {
    client: Client,
    connection: Connection,
    today: Option<Point>,
}

impl Connector for SruSource {
    fn institution(&self) -> Result<Option<String>, Failure> {
        let mut base = self.connection.url()?;
        base.set_query(None);
        let client = &self.client;
        let title = Sru { client, base }.explain()?.title;
        Ok(Some(title).filter(|t| !t.is_empty()))
    }

    fn plan(&self, _: Option<&str>) -> Result<Plan, Failure> {
        Ok(Plan::Full)
    }

    fn read(&self, start: &Start, sink: Sink<'_>) -> Result<Cursor, Failure> {
        use crate::formats::Vocabulary;
        let options = &self.connection.options;
        let mut base = self.connection.url()?;
        base.set_query(None);
        let sru = Sru {
            client: &self.client,
            base,
        };
        let about = sru.explain()?;
        let schema = match &options.format {
            Some(name) => Some(name.clone()),
            None => about
                .schemas
                .iter()
                .filter_map(|s| Vocabulary::of(&s.identifier, &s.name).map(|v| (v, &s.name)))
                .min()
                .map(|(_, name)| name.clone()),
        };
        if schema.is_none() && !about.schemas.is_empty() {
            return Err(Failure::new(Code::NoKnownFormat, "SRU"));
        }
        let reading = Reading {
            query: options.query.as_deref().unwrap_or(crate::sru::ALL_RECORDS),
            schema: schema.as_deref(),
            split: options.split.as_ref(),
        };
        let convert = |found: &Found<'_>| {
            Ok(match records(found.data, found.id.as_deref(), self.today) {
                Ok(list) => list.into_iter().map(Item::from).collect(),
                Err(reason) => vec![Item::Failed {
                    id: found.id.clone(),
                    reason,
                }],
            })
        };
        sru.read(&about, &reading, start, convert, sink)
    }
}
