//! DSpace 7 and later, through its public REST interface. Older versions are
//! read through OAI-PMH.

use super::{Access, media, root};
use crate::config::{Connection, under, with_query};
use crate::connector::{Collection, Connector, Cursor, Sink, Start};
use crate::failure::Failure;
use crate::fields::Fields;
use crate::http::Client;
use crate::json::{Api, PageStyle, Size, text_at};
use serde_json::Value;
use silene_formats::{dc, lang};
use silene_model::{Concept, MediaKind, Record, SourceRecord, Text, Visibility};
use url::Url;

pub struct Dspace {
    client: Client,
    /// The address of the server, which ends with "/server" as a rule.
    server: Url,
    scope: Option<String>,
}

impl Dspace {
    pub fn new(connection: &Connection, access: &Access<'_>) -> Result<Self, Failure> {
        let typed = connection.url()?;
        let mut server = root(&typed, &["/api", "/oai", "/home", "/handle", "/items"]);
        if server.path().trim_end_matches('/').is_empty() && !typed.path().starts_with("/api") {
            server = under(&server, "server");
        }
        Ok(Self {
            client: access.client(connection)?,
            server,
            scope: connection.options.sets.first().cloned(),
        })
    }

    fn convert(&self, row: &Value, site: &str) -> SourceRecord {
        let item = crate::json::at(row, "_embedded.indexableObject").unwrap_or(row);
        let fields = Fields::of(item);
        let is = |key| fields.get(key) == Some(&Value::Bool(true));
        let shown = is("inArchive") && is("discoverable") && !is("withdrawn");
        let id = fields.text("uuid").unwrap_or_default();
        let record = Record {
            id: id.clone(),
            modified: fields.text("lastModified"),
            ..Record::default()
        };
        let visibility = if shown {
            Visibility::Public
        } else {
            Visibility::Hidden("private or withdrawn item".to_owned())
        };
        let mut out = SourceRecord::new(record, visibility);
        fields.skip(&["id", "name", "handle", "type", "uniqueType", "_links"]);
        if !site.is_empty() {
            let page = format!("{}/items/{id}", site.trim_end_matches('/'));
            out.record.media.push(media(page, MediaKind::Page));
        }
        if let Some(kind) = fields.text("entityType") {
            out.record.types.push(Concept::label(kind));
        }
        if let Some(embedded) = fields.get("_embedded") {
            let name = text_at(embedded, "owningCollection.name");
            out.record.collections.extend(name.map(Concept::label));
            let image = text_at(embedded, "thumbnail._links.content.href");
            out.record
                .media
                .extend(image.map(|u| media(u, MediaKind::Thumbnail)));
        }
        let metadata = fields.get("metadata").and_then(Value::as_object);
        let mut terms: Vec<_> = metadata.into_iter().flatten().collect();
        terms.sort_by_key(|(term, _)| term.as_str() == "dc.date");
        for (term, values) in terms {
            for value in values.as_array().into_iter().flatten() {
                statement(&mut out, term, value);
            }
        }
        fields.finish(&mut out, "");
        out
    }
}

fn statement(out: &mut SourceRecord, term: &str, value: &Value) {
    let Some(text) = text_at(value, "value") else {
        return;
    };
    let text = Text {
        value: text,
        // "en_US", or "*" for any.
        lang: text_at(value, "language").and_then(|l| lang::bcp47(&l.replace('_', "-"))),
    };
    let local = term
        .strip_prefix("dc.")
        .or_else(|| term.strip_prefix("dcterms."));
    if local.is_some_and(|l| dc::add(out, l, text.clone(), None)) {
        return;
    }
    if ["dspace.", "relation.", "cris.", "relationship."]
        .iter()
        .any(|p| term.starts_with(p))
    {
        out.not_read(term, "for the working of the repository");
    } else {
        out.record
            .extra
            .entry(term.to_owned())
            .or_default()
            .push(text);
    }
}

impl Connector for Dspace {
    fn collections(&self) -> Result<Vec<Collection>, Failure> {
        let url = under(&self.server, "api/core/communities/search/top?size=100");
        let page = self.client.get(&url)?.json()?;
        let one = |community: &Value| {
            Some(Collection {
                key: text_at(community, "uuid")?,
                label: text_at(community, "name")?,
                // -1 when the repository does not count them.
                count: text_at(community, "archivedItemsCount").and_then(|n| n.parse().ok()),
            })
        };
        let list = crate::json::at(&page, "_embedded.communities").and_then(Value::as_array);
        Ok(list.into_iter().flatten().filter_map(one).collect())
    }

    fn institution(&self) -> Result<Option<String>, Failure> {
        let about = self.client.get(&under(&self.server, "api"))?.json()?;
        Ok(text_at(&about, "dspaceName"))
    }

    fn read(&self, start: &Start, sink: Sink<'_>) -> Result<Cursor, Failure> {
        let about = self.client.get(&under(&self.server, "api"))?.json()?;
        let site = text_at(&about, "dspaceUI").unwrap_or_default();
        let api = Api {
            records: "_embedded.searchResult._embedded.objects".to_owned(),
            id: "_embedded.indexableObject.uuid".to_owned(),
            paging: PageStyle::Page {
                param: "page".to_owned(),
                first: 0,
                size: Size::new("size", 50),
            },
            total: Some("_embedded.searchResult.page.totalElements".to_owned()),
        };
        let changed = start
            .since
            .as_ref()
            .map(|since| format!("lastModified:[{since} TO *]"));
        let mut pairs = vec![
            ("dsoType", "item"),
            ("sort", "dc.date.accessioned,ASC"),
            ("embed", "thumbnail"),
            ("embed", "owningCollection"),
        ];
        pairs.extend(self.scope.as_deref().map(|s| ("scope", s)));
        pairs.extend(changed.as_deref().map(|c| ("query", c)));
        let url = with_query(&under(&self.server, "api/discover/search/objects"), &pairs);
        api.read(
            &self.client,
            &url,
            start,
            |row| Ok(vec![self.convert(row, &site).into()]),
            sink,
        )
    }
}
