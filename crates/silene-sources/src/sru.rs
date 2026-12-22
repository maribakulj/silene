//! SRU 1.1, 1.2 and 2.0: a search protocol, read to the end.
//!
//! SRU says nothing of what is public nor of what changed: a reading is always
//! full, and the operator answers for the database.

use crate::config::{Split, with_query};
use crate::connector::{Item, Outcome, Paging, Sink, Start};
use crate::failure::{Code, Failure};
use crate::http::Client;
use serde::{Deserialize, Serialize};
use silene_formats::xml::{self, Element, Node};
use url::Url;

/// The standard way to ask for everything.
pub const ALL_RECORDS: &str = "cql.allRecords = 1";
const PAGE: u64 = 100;
/// Past this many answers, a set is cut along the operator's index: servers
/// slow down or refuse far into a list.
const CUT_ABOVE: u64 = 5000;

/// What a server says of itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Explain {
    pub version: String,
    pub title: String,
    pub schemas: Vec<Schema>,
    pub indexes: Vec<String>,
    pub max_page: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schema {
    pub name: String,
    pub identifier: String,
}

/// One record of an answer, before a format reader looks at it.
pub struct Found<'a> {
    /// `recordIdentifier`, when the server gives one.
    pub id: Option<String>,
    pub data: &'a Element,
}

pub struct Sru<'a> {
    pub client: &'a Client,
    pub base: Url,
}

/// What to read: a query, and how to cut it.
pub struct Reading<'a> {
    pub query: &'a str,
    pub schema: Option<&'a str>,
    pub split: Option<&'a Split>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Span {
    from: i64,
    to: i64,
}

#[derive(Debug, Serialize, Deserialize)]
struct Checkpoint {
    /// What is left, the current part last.
    parts: Vec<Option<Span>>,
    position: u64,
    announced: u64,
}

/// The element a record holds, as XML or as text.
fn record_data(record: &Element) -> Option<Element> {
    let data = record.first("recordData")?;
    if let Some(e) = data.elements().next() {
        return Some(e.clone());
    }
    let text: String = data
        .children
        .iter()
        .filter_map(|n| match n {
            Node::Text(t) => Some(t.as_str()),
            Node::Element(_) => None,
        })
        .collect();
    xml::parse(text.trim().as_bytes()).ok()
}

pub fn explain_of(root: &Element) -> Option<Explain> {
    if root.name != "explainResponse" {
        return None;
    }
    let described = record_data(root.first("record")?).filter(|e| e.name == "explain")?;
    // An empty explain is what a server answers that describes nothing.
    let server = described.first("serverInfo")?;
    let info = |path: &[&str]| described.at(path).map(Element::text).unwrap_or_default();
    let version = root
        .first("version")
        .and_then(Element::value)
        .or_else(|| server.attr("version").map(str::to_owned));
    let settings = described.first("configInfo");
    Some(Explain {
        version: version.unwrap_or_default(),
        title: info(&["databaseInfo", "title"]),
        schemas: described
            .descendants("schema")
            .into_iter()
            .filter_map(|s| {
                Some(Schema {
                    name: s.attr("name")?.to_owned(),
                    identifier: s.attr("identifier").unwrap_or_default().to_owned(),
                })
            })
            .collect(),
        indexes: described
            .descendants("name")
            .into_iter()
            .filter_map(|n| Some(format!("{}.{}", n.attr("set")?, n.value()?)))
            .collect(),
        max_page: settings
            .into_iter()
            .flat_map(|c| c.elements())
            .filter(|s| s.attr("type") == Some("maximumRecords"))
            .find_map(|s| s.text().parse().ok()),
    })
}

/// The number and the words of a diagnostic, without the query it may quote.
fn diagnostic(element: &Element) -> (u32, String) {
    let uri = element.first("uri").map(Element::text).unwrap_or_default();
    let number = uri.rsplit('/').next().and_then(|n| n.parse().ok());
    let message = element.first("message").map(Element::text);
    (
        number.unwrap_or(0),
        message.unwrap_or_default().chars().take(200).collect(),
    )
}

impl Sru<'_> {
    /// Asks in 1.2, which 1.1 and 2.0 servers also understand or correct.
    pub fn explain(&self) -> Result<Explain, Failure> {
        let mut last = Failure::from(Code::NotUnderstood);
        for version in ["1.2", "1.1", ""] {
            let url = match version {
                // In 2.0 the bare address is the question.
                "" => self.base.clone(),
                v => with_query(&self.base, &[("operation", "explain"), ("version", v)]),
            };
            match self.client.get(&url).and_then(|a| a.xml()) {
                Ok(root) => match explain_of(&root) {
                    Some(found) => return Ok(found),
                    None => last = Failure::new(Code::NotUnderstood, "no explain"),
                },
                Err(f) if matches!(f.code, Code::NotUnderstood | Code::ProtocolError) => last = f,
                Err(f) => return Err(f),
            }
        }
        Err(last)
    }

    fn page(
        &self,
        about: &Explain,
        query: &str,
        schema: Option<&str>,
        from: u64,
    ) -> Result<Element, Failure> {
        let size = PAGE.min(about.max_page.unwrap_or(PAGE)).max(1).to_string();
        let from = from.to_string();
        let mut ask = vec![
            ("query", query),
            ("startRecord", &from),
            ("maximumRecords", &size),
        ];
        if about.version.starts_with('2') {
            ask.push(("recordXMLEscaping", "xml"));
        } else {
            ask.push(("operation", "searchRetrieve"));
            ask.push(("version", &about.version));
            ask.push(("recordPacking", "xml"));
        }
        ask.extend(schema.map(|s| ("recordSchema", s)));
        let root = self.client.get(&with_query(&self.base, &ask))?.xml()?;
        if root.name != "searchRetrieveResponse" {
            return Err(Failure::new(Code::NotUnderstood, "not an SRU answer"));
        }
        Ok(root)
    }

    /// Reads every record the query finds.
    pub fn read(
        &self,
        what: &Reading<'_>,
        start: &Start,
        mut convert: impl FnMut(&Found<'_>) -> Vec<Item>,
        sink: Sink<'_>,
    ) -> Result<Outcome, Failure> {
        let about = self.explain()?;
        let whole = what.split.map(|s| Span {
            from: s.from,
            to: s.to,
        });
        let mut at = start
            .resume
            .as_deref()
            .and_then(|c| serde_json::from_str(c).ok())
            .unwrap_or(Checkpoint {
                // Everything first: its count is what the parts must add up to.
                parts: vec![None],
                position: 1,
                announced: 0,
            });
        let mut paging = Paging::new();
        while let Some(part) = at.parts.last().copied() {
            let query = match (part, what.split) {
                (Some(span), Some(split)) => format!(
                    "({}) and {index} >= {} and {index} < {}",
                    what.query,
                    span.from,
                    span.to,
                    index = split.index
                ),
                _ => what.query.to_owned(),
            };
            paging.next(&format!("{query} {}", at.position))?;
            let root = self.page(&about, &query, what.schema, at.position)?;
            if let Some(d) = root.at(&["diagnostics", "diagnostic"]) {
                let (number, message) = diagnostic(d);
                // 60 and 61: too many answers, or too far in the list.
                let code = if matches!(number, 60 | 61) {
                    Code::LimitReached
                } else {
                    Code::ProtocolError
                };
                return Err(Failure::new(
                    code,
                    format!("SRU diagnostic {number}: {message}"),
                ));
            }
            let total: u64 = root
                .first("numberOfRecords")
                .and_then(|n| n.text().parse().ok())
                .ok_or_else(|| Failure::new(Code::NotUnderstood, "no numberOfRecords"))?;
            if part.is_none() {
                at.announced = total;
            }
            if at.position == 1 && total > CUT_ABOVE {
                let span = part.or(whole);
                if let Some(Span { from, to }) =
                    span.filter(|s| s.to - s.from > 1 || part.is_none())
                {
                    at.parts.pop();
                    let middle = from + (to - from) / 2;
                    let halves = [Span { from: middle, to }, Span { from, to: middle }];
                    at.parts
                        .extend(halves.into_iter().filter(|s| s.from < s.to).map(Some));
                    continue;
                }
            }
            let records: Vec<&Element> = root
                .first("records")
                .into_iter()
                .flat_map(|r| r.all("record"))
                .collect();
            let mut keys = Vec::new();
            for record in &records {
                let id = record.first("recordIdentifier").and_then(Element::value);
                let items = match record_data(record) {
                    Some(d) if d.name == "diagnostic" => vec![Item::Failed {
                        id,
                        reason: diagnostic(&d).1,
                    }],
                    Some(data) => convert(&Found { id, data: &data }),
                    None => vec![Item::Failed {
                        id,
                        reason: "a record without content".to_owned(),
                    }],
                };
                keys.extend(items.iter().filter_map(|i| match i {
                    Item::Record(r) => Some(r.record.id.clone()),
                    _ => None,
                }));
                for item in items {
                    sink(item)?;
                }
            }
            paging.got(keys)?;
            at.position += records.len() as u64;
            if records.is_empty() || at.position > total {
                at.parts.pop();
                at.position = 1;
            }
            sink(Item::Checkpoint(
                serde_json::to_string(&at).unwrap_or_default(),
            ))?;
        }
        Ok(Outcome {
            cursor: None,
            announced: Some(at.announced),
            was_full: start.since.is_some(),
        })
    }
}
