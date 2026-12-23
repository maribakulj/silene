//! Indexes: Elasticsearch, OpenSearch and Solr, read whole.
//!
//! Their fields are the institution's own. [`crate::direct`] asks them at each
//! visit instead.

use crate::config::{Connection, Credential, Kind, under, with_query};
use crate::connector::{Collection, Connector, Cursor, Item, Paging, Plan, Sink, Start};
use crate::failure::{Code, Failure};
use crate::http::Client;
use crate::json::{at, text_at};
use crate::profiles::Access;
use crate::rows::{Mapper, News};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use silene_formats::mapping::Mapping;
use silene_formats::table::{Row, row};
use url::Url;

const PAGE: usize = 500;
/// How long the engine keeps its place in the list between two pages.
const KEEP: &str = "5m";

pub struct Index {
    client: Client,
    root: Url,
    kind: Kind,
    name: Option<String>,
    query: Option<String>,
    mapper: Mapper,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Position {
    /// Elasticsearch's scroll, or Solr's cursor mark.
    mark: String,
}

/// The name of an index is part of an address: nothing else may be in it.
fn is_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['_', '.', '-'])
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || "-_.".contains(c))
}

impl Index {
    pub fn new(
        connection: &Connection,
        mapping: Option<&Mapping>,
        access: &Access<'_>,
    ) -> Result<Self, Failure> {
        let root = connection.url()?;
        let name = connection.options.sets.first().cloned();
        if name.as_deref().is_some_and(|n| !is_name(n)) {
            return Err(Failure::new(Code::BadConfiguration, "index"));
        }
        let client = access.client(connection)?;
        let client = match connection.secret(access.secrets)? {
            None => client,
            Some(Credential::Password { user, password }) => {
                client.with_basic(&root, &user, &password)?
            }
            Some(Credential::Key { key, .. }) => {
                client.with_header(&root, "authorization", format!("ApiKey {key}"))?
            }
        };
        Ok(Self {
            client,
            root,
            kind: connection.kind,
            name,
            query: connection.options.query.clone(),
            mapper: Mapper::new(mapping),
        })
    }

    /// The index to read: the one chosen, or the only one.
    fn chosen(&self) -> Result<String, Failure> {
        if let Some(name) = &self.name {
            return Ok(name.clone());
        }
        let mut all = self.collections()?;
        match (all.pop(), all.len()) {
            (None, _) => Err(Failure::new(Code::NothingFound, "no index")),
            (Some(only), 0) => Ok(only.key),
            (Some(_), n) => Err(Failure::new(
                Code::ChooseCollection,
                format!("{} indexes", n + 1),
            )),
        }
    }

    /// What asks this index, and its address.
    pub(crate) fn reach(self) -> Result<(Client, Url), Failure> {
        let index = under(&self.root, &self.chosen()?);
        Ok((self.client, index))
    }

    fn read_elastic(&self, start: &Start, sink: Sink<'_>) -> Result<Cursor, Failure> {
        let index = self.chosen()?;
        let first = under(&self.root, &format!("{index}/_search?scroll={KEEP}"));
        let next = under(&self.root, "_search/scroll");
        let query = match &self.query {
            Some(words) => json!({"query_string": {"query": words}}),
            None => json!({"match_all": {}}),
        };
        let mut mark = position(start).mark;
        let mut paging = Paging::new();
        // A scroll keeps the same name from page to page.
        for page in 0_u64.. {
            paging.next(&page.to_string())?;
            let body = if mark.is_empty() {
                let ask = json!({
                    "size": PAGE,
                    "sort": ["_doc"],
                    "query": query,
                    "track_total_hits": true,
                });
                self.client.post_json(&first, &ask)?.json()?
            } else {
                let ask = json!({"scroll": KEEP, "scroll_id": mark});
                match self.client.post_json(&next, &ask) {
                    // It forgot its place while Silene was away: again from
                    // the start.
                    Err(f) if f.code == Code::NotFound && start.resume.is_some() => {
                        mark.clear();
                        continue;
                    }
                    answer => answer?.json()?,
                }
            };
            if at(&body, "timed_out") == Some(&Value::Bool(true))
                || at(&body, "_shards.failed").and_then(Value::as_u64) > Some(0)
            {
                return Err(Failure::new(Code::Incomplete, "a part of the index failed"));
            }
            let total = at(&body, "hits.total");
            let total = total.and_then(|t| t.as_u64().or_else(|| t.get("value")?.as_u64()));
            if let Some(total) = total {
                sink(Item::Announced(total))?;
            }
            let hits = at(&body, "hits.hits").and_then(Value::as_array);
            let hits = hits.ok_or_else(|| Failure::new(Code::NotUnderstood, "no hits"))?;
            if hits.is_empty() {
                return Ok(None);
            }
            paging.got(hits.iter().filter_map(|h| text_at(h, "_id")))?;
            for hit in hits {
                let id = text_at(hit, "_id").unwrap_or_default();
                let fields = hit.get("_source").map(row).unwrap_or_default();
                sink(self.mapper.keyed(fields, &id).into())?;
            }
            mark = text_at(&body, "_scroll_id").unwrap_or_default();
            if mark.is_empty() {
                return Err(Failure::new(Code::NotUnderstood, "no scroll"));
            }
            sink(checkpoint(&mark))?;
        }
        Ok(None)
    }

    fn read_solr(&self, start: &Start, sink: Sink<'_>) -> Result<Cursor, Failure> {
        let core = under(&self.root, &self.chosen()?);
        let about = under(&core, "schema/uniquekey?wt=json");
        let key = text_at(&self.client.get(&about)?.json()?, "uniqueKey")
            .ok_or_else(|| Failure::new(Code::NotUnderstood, "no unique key"))?;
        let sort = format!("{key} asc");
        let size = PAGE.to_string();
        let mut mark = Some(position(start).mark)
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| "*".to_owned());
        let mut paging = Paging::new();
        loop {
            paging.next(&mark)?;
            let url = with_query(
                &under(&core, "select"),
                &[
                    ("q", self.query.as_deref().unwrap_or("*:*")),
                    ("sort", &sort),
                    ("rows", &size),
                    ("wt", "json"),
                    ("cursorMark", &mark),
                ],
            );
            let body = self.client.get(&url)?.json()?;
            if at(&body, "responseHeader.partialResults") == Some(&Value::Bool(true)) {
                return Err(Failure::new(Code::Incomplete, "a part of the index failed"));
            }
            if let Some(total) = at(&body, "response.numFound").and_then(Value::as_u64) {
                sink(Item::Announced(total))?;
            }
            let docs = at(&body, "response.docs").and_then(Value::as_array);
            let docs = docs.ok_or_else(|| Failure::new(Code::NotUnderstood, "no docs"))?;
            paging.got(docs.iter().filter_map(|d| text_at(d, &key)))?;
            for doc in docs {
                let id = doc.get(&key).and_then(crate::json::scalar);
                let mut fields: Row = row(doc);
                // Solr's own.
                fields.retain(|(name, _)| name != "_version_" && name != "_root_");
                sink(self.mapper.keyed(fields, &id.unwrap_or_default()).into())?;
            }
            let next = text_at(&body, "nextCursorMark").unwrap_or_default();
            if next == mark || next.is_empty() {
                return Ok(None);
            }
            sink(checkpoint(&next))?;
            mark = next;
        }
    }
}

fn position(start: &Start) -> Position {
    let saved = start.resume.as_deref();
    saved
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default()
}

fn checkpoint(mark: &str) -> Item {
    let mark = mark.to_owned();
    Item::Checkpoint(serde_json::to_string(&Position { mark }).unwrap_or_default())
}

impl Connector for Index {
    /// An index does not say what was deleted from it.
    fn plan(&self, _: Option<&str>) -> Result<Plan, Failure> {
        Ok(Plan::Full)
    }

    fn collections(&self) -> Result<Vec<Collection>, Failure> {
        let one = |name: &str, count: Option<String>| Collection {
            key: name.to_owned(),
            label: name.to_owned(),
            count: count.and_then(|n| n.parse().ok()),
        };
        let mut found: Vec<Collection> = if self.kind == Kind::Solr {
            let url = under(&self.root, "admin/cores?action=STATUS&wt=json");
            let body = self.client.get(&url)?.json()?;
            let cores = at(&body, "status").and_then(Value::as_object);
            let cores = cores.into_iter().flatten();
            cores
                .map(|(name, core)| one(name, text_at(core, "index.numDocs")))
                .collect()
        } else {
            let url = under(&self.root, "_cat/indices?format=json&h=index,docs.count");
            let body = self.client.get(&url)?.json()?;
            let list = body.as_array().into_iter().flatten();
            // The path "docs.count" is one name here.
            list.filter_map(|i| {
                let count = i.get("docs.count").and_then(crate::json::scalar);
                Some(one(&text_at(i, "index")?, count))
            })
            .collect()
        };
        found.retain(|c| is_name(&c.key));
        found.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(found)
    }

    fn unmapped(&self) -> Vec<Row> {
        self.mapper.unmapped()
    }

    fn news(&self) -> News {
        self.mapper.news()
    }

    fn read(&self, start: &Start, sink: Sink<'_>) -> Result<Cursor, Failure> {
        match self.kind {
            Kind::Solr => self.read_solr(start, sink),
            _ => self.read_elastic(start, sink),
        }
    }
}
