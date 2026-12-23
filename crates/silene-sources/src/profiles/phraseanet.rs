//! Phraseanet, through its interface and the token of a user of its own. What
//! that user sees is for its colleagues: the person says whether it may be
//! shown. The columns are the names of its caption's fields.

use super::{Access, media, root};
use crate::config::{Connection, Credential, under, with_query};
use crate::connector::{Connector, Cursor, Item, Plan, Sink, Start};
use crate::failure::{Code, Failure};
use crate::http::Client;
use crate::json::{Api, PageStyle, Size, at, text_at};
use crate::rows::{Mapper, News};
use serde_json::Value;
use silene_formats::mapping::Mapping;
use silene_formats::table::Row;
use silene_model::{MediaKind, SourceRecord};
use url::Url;

/// Without it, the answer leaves the caption out.
const EXTENDED: &str = "application/vnd.phraseanet.record-extended+json";

pub struct Phraseanet {
    client: Client,
    root: Url,
    collection: Option<String>,
    query: Option<String>,
    mapper: Mapper,
}

impl Phraseanet {
    pub fn new(
        connection: &Connection,
        mapping: Option<&Mapping>,
        access: &Access<'_>,
    ) -> Result<Self, Failure> {
        let root = root(&connection.url()?, &["/api", "/login", "/prod"]);
        let Some(Credential::Key { key, .. }) = connection.secret(access.secrets)? else {
            return Err(Failure::new(Code::MissingSecret, "Phraseanet"));
        };
        let client = access
            .client(connection)?
            .with_header(&root, "authorization", format!("OAuth {key}"))?
            .accepting(EXTENDED);
        Ok(Self {
            client,
            root,
            collection: connection.options.sets.first().cloned(),
            query: connection.options.query.clone(),
            mapper: Mapper::new(mapping),
        })
    }

    fn convert(&self, found: &Value) -> Option<SourceRecord> {
        let id = format!(
            "{}_{}",
            text_at(found, "databox_id")?,
            text_at(found, "record_id")?
        );
        let mut row: Row = Vec::new();
        let mut add = |name: String, value: String| match row.iter_mut().find(|(n, _)| *n == name) {
            Some((_, values)) => values.push(value),
            None => row.push((name, vec![value])),
        };
        let caption = found.get("caption").and_then(Value::as_array);
        for field in caption.into_iter().flatten() {
            if let (Some(name), Some(value)) = (text_at(field, "name"), text_at(field, "value")) {
                add(name, value);
            }
        }
        let mut out = self.mapper.numbered(row, &id);
        out.record.modified = out.record.modified.or(text_at(found, "updated_on"));
        // A link its own site gives to share the picture, while it is on.
        let active = at(found, "thumbnail.permalink.is_activated") == Some(&Value::Bool(true));
        let link = text_at(found, "thumbnail.permalink.url").filter(|_| active);
        let thumbnail = link.map(|url| media(url, MediaKind::Thumbnail));
        out.record.media.extend(thumbnail);
        Some(out)
    }
}

impl Connector for Phraseanet {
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
        let api = Api {
            records: "response.results".to_owned(),
            id: "record_id".to_owned(),
            paging: PageStyle::Offset {
                param: "offset_start".to_owned(),
                size: Size::new("per_page", 100),
            },
            total: Some("response.total_results".to_owned()),
        };
        let mut pairs = vec![
            ("query", self.query.as_deref().unwrap_or("")),
            ("sort", "created_on"),
            ("ord", "asc"),
        ];
        pairs.extend(self.collection.as_deref().map(|c| ("bases[]", c)));
        let url = with_query(&under(&self.root, "api/v1/records/search/"), &pairs);
        let convert = |row: &Value| Ok(self.convert(row).map(Item::from).into_iter().collect());
        api.read(&self.client, &url, start, convert, sink)?;
        Ok(None)
    }
}
