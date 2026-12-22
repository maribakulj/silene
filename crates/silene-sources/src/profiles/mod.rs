//! One reading for each software: what its public interface shows, and what it
//! says of what may be seen.

pub mod collectionspace;
pub mod collectiveaccess;
pub mod dspace;
pub mod harvested;
pub mod koha;
pub mod omeka;
pub mod piwigo;

use crate::config::{Connection, Kind, Secrets};
use crate::connector::{Connector, Cursor, Item, Plan, Sink, Start};
use crate::failure::{Code, Failure};
use crate::files::Files;
use crate::formats::records;
use crate::http::{Cancel, Client, Network};
use crate::sru::{Found, Reading, Sru};
use silene_model::{Identifier, IdentifierKind, Media, MediaKind, Note, NoteKind, Point, Text};
use url::Url;

/// What a connection is opened with.
pub struct Access<'a> {
    pub network: &'a Network,
    pub secrets: &'a dyn Secrets,
    pub cancel: &'a Cancel,
    /// To know which archives are communicable by now.
    pub today: Option<Point>,
}

impl Access<'_> {
    pub fn client(&self, connection: &Connection) -> Result<Client, Failure> {
        connection.client(self.network, self.cancel)
    }
}

/// The reader of a connection. Nothing is asked of the source yet.
pub fn open(connection: &Connection, access: &Access<'_>) -> Result<Box<dyn Connector>, Failure> {
    let options = &connection.options;
    // For a software with its own interface, naming a format means OAI-PMH.
    let harvested = harvested::server(connection.kind).filter(|_| {
        !matches!(connection.kind, Kind::Dspace | Kind::OmekaClassic) || options.format.is_some()
    });
    if let Some(server) = harvested {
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
            client: access.client(connection)?,
            connection: connection.clone(),
            today: access.today,
        }),
        Kind::File | Kind::Folder => Box::new(Files::new(connection, access)?),
        kind => return Err(Failure::new(Code::BadConfiguration, format!("{kind:?}"))),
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

struct SruSource {
    client: Client,
    connection: Connection,
    today: Option<Point>,
}

impl Connector for SruSource {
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
