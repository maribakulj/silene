//! ResourceSpace, through its signed interface and a user of its own.
//!
//! What that user may open is for its colleagues, not for the public: only
//! resources marked open and active are read, and the person still says
//! whether they may be shown.

use super::{Access, media, root};
use crate::config::{Connection, Credential, under};
use crate::connector::{Connector, Cursor, Item, Paging, Plan, Sink, Start};
use crate::failure::{Code, Failure};
use crate::http::{Client, check_secure};
use crate::json::text_at;
use crate::rows::{Mapper, News};
use serde_json::Value;
use sha2::{Digest, Sha256};
use silene_formats::mapping::Mapping;
use silene_formats::table::Row;
use silene_model::{MediaKind, SourceRecord, Visibility};
use url::Url;
use url::form_urlencoded::byte_serialize;

const PAGE: usize = 100;

pub struct ResourceSpace {
    client: Client,
    root: Url,
    user: String,
    key: String,
    query: String,
    mapper: Mapper,
}

impl ResourceSpace {
    pub fn new(
        connection: &Connection,
        mapping: Option<&Mapping>,
        access: &Access<'_>,
    ) -> Result<Self, Failure> {
        let root = root(&connection.url()?, &["/api", "/pages/", "/login.php"]);
        // The signature proves the key without giving it, but can be used
        // again by who reads it on the way.
        check_secure(&root)?;
        let Some(Credential::Key {
            user: Some(user),
            key,
        }) = connection.secret(access.secrets)?
        else {
            return Err(Failure::new(Code::MissingSecret, "ResourceSpace"));
        };
        let set = connection.options.sets.first();
        let query = match (set, &connection.options.query) {
            (Some(collection), _) => format!("!collection{collection}"),
            (None, Some(query)) => query.clone(),
            (None, None) => String::new(),
        };
        Ok(Self {
            client: access.client(connection)?,
            root,
            user,
            key,
            query,
            mapper: Mapper::new(mapping),
        })
    }

    fn call(&self, function: &str, params: &[&str]) -> Result<Value, Failure> {
        let escape = |s: &str| byte_serialize(s.as_bytes()).collect::<String>();
        let mut query = format!("user={}&function={function}", escape(&self.user));
        for (n, value) in params.iter().enumerate() {
            query.push_str(&format!("&param{}={}", n + 1, escape(value)));
        }
        let sign = Sha256::digest(format!("{}{query}", self.key));
        let sign: String = sign.iter().map(|b| format!("{b:02x}")).collect();
        let mut url = under(&self.root, "api/");
        url.set_query(Some(&format!("{query}&sign={sign}")));
        let body = self.client.get(&url)?.json()?;
        // A refusal is a sentence, or nothing.
        match body {
            Value::String(_) | Value::Bool(false) | Value::Null => {
                Err(Failure::new(Code::AccessDenied, "ResourceSpace"))
            }
            body => Ok(body),
        }
    }

    fn convert(&self, resource: &Value) -> Result<Option<SourceRecord>, Failure> {
        let Some(id) = text_at(resource, "ref") else {
            return Ok(None);
        };
        let open = |key| text_at(resource, key).as_deref() == Some("0");
        if !open("access") || !open("archive") {
            let mut out = SourceRecord::default();
            out.record.id = id;
            out.visibility = Visibility::Hidden("restricted or not active".to_owned());
            return Ok(Some(out));
        }
        let fields = self.call("get_resource_field_data", &[&id])?;
        let mut row: Row = Vec::new();
        for field in fields.as_array().into_iter().flatten() {
            let name = text_at(field, "name").or_else(|| text_at(field, "title"));
            if let (Some(name), Some(value)) = (name, text_at(field, "value")) {
                row.push((name, vec![value]));
            }
        }
        let mut out = self.mapper.numbered(row, &id);
        for (key, kind) in [
            ("url_pre", MediaKind::Image),
            ("url_thm", MediaKind::Thumbnail),
        ] {
            let address = text_at(resource, key).filter(|u| u.starts_with("http"));
            out.record.media.extend(address.map(|u| media(u, kind)));
        }
        Ok(Some(out))
    }
}

impl Connector for ResourceSpace {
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
        let resumed = start.resume.as_deref();
        let mut from: usize = resumed.and_then(|r| r.parse().ok()).unwrap_or(0);
        let mut paging = Paging::new();
        loop {
            paging.next(&from.to_string())?;
            let rows = format!("{from},{PAGE}");
            // search, types, order, archive state, rows, sort, offset, sizes.
            let ask = [
                &self.query,
                "",
                "resourceid",
                "0",
                &rows,
                "asc",
                "",
                "pre,thm",
            ];
            let body = self.call("search_get_previews", &ask)?;
            let list = body.get("data").unwrap_or(&body).as_array();
            let list = list.ok_or_else(|| Failure::new(Code::NotUnderstood, "no list"))?;
            if let Some(total) = text_at(&body, "total").and_then(|t| t.parse().ok()) {
                sink(Item::Announced(total))?;
            }
            // Past the asked page, older versions fill the list with zeros.
            let list: Vec<_> = list.iter().filter(|r| r.is_object()).collect();
            paging.got(list.iter().filter_map(|r| text_at(r, "ref")))?;
            for resource in &list {
                if let Some(record) = self.convert(resource)? {
                    sink(record.into())?;
                }
            }
            if list.len() < PAGE {
                return Ok(None);
            }
            from += list.len();
            sink(Item::Checkpoint(from.to_string()))?;
        }
    }
}
