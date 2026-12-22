//! JSON interfaces: following their pages, and finding one's way in an
//! unknown one.

use crate::config::with_query;
use crate::connector::{Cursor, Item, Paging, Sink, Start};
use crate::failure::{Code, Failure};
use crate::http::{Answer, Client};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use silene_store::rfc3339;
use url::Url;

/// How an interface lists its records.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Api {
    /// The path to the list in an answer ("response.items"); empty when the
    /// answer is the list.
    pub records: String,
    /// The path to the identifier in a record.
    pub id: String,
    pub paging: PageStyle,
    /// The path to the number of records, or `header:` and a header's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "style", rename_all = "snake_case")]
pub enum PageStyle {
    /// Everything in one answer.
    #[default]
    Single,
    /// `page=1`, `page=2`… `first` is 0 or 1.
    Page {
        param: String,
        first: u64,
        #[serde(default)]
        size: Option<Size>,
    },
    /// `offset=0`, `offset=100`…
    Offset {
        param: String,
        #[serde(default)]
        size: Option<Size>,
    },
    /// The answer gives the address of the next page, at this path.
    Next { path: String },
    /// The `Link` header gives it.
    LinkHeader,
    /// The answer gives a token to send back.
    Token { path: String, param: String },
}

/// The parameter that sets the length of a page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Size {
    pub param: String,
    pub value: u64,
}

impl Size {
    pub fn new(param: &str, value: u64) -> Option<Self> {
        Some(Self {
            param: param.to_owned(),
            value,
        })
    }
}

/// The value at a dotted path. A key that holds dots is tried whole first, and
/// a list is entered by its first element.
pub fn at<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    if path.is_empty() {
        return Some(value);
    }
    match value {
        Value::Object(map) => {
            if let Some(found) = map.get(path) {
                return Some(found);
            }
            path.match_indices('.')
                .find_map(|(i, _)| at(map.get(&path[..i])?, &path[i + 1..]))
        }
        Value::Array(list) => at(list.first()?, path),
        _ => None,
    }
}

/// A scalar as text; `None` for what is empty or is not one.
pub fn scalar(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.trim().to_owned()).filter(|s| !s.is_empty()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

pub fn text_at(value: &Value, path: &str) -> Option<String> {
    at(value, path).and_then(scalar)
}

fn number(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str()?.trim().parse().ok())
}

impl Api {
    /// The rows of an answer. An object keyed by identifier counts as a list.
    fn rows<'a>(&self, answer: &'a Value) -> Option<Vec<&'a Value>> {
        match at(answer, &self.records)? {
            Value::Array(list) => Some(list.iter().collect()),
            Value::Object(map) if map.values().all(Value::is_object) => {
                Some(map.values().collect())
            }
            Value::Null => Some(Vec::new()),
            _ => None,
        }
    }

    fn total(&self, answer: &Answer, body: &Value) -> Option<u64> {
        let path = self.total.as_deref()?;
        match path.strip_prefix("header:") {
            Some(name) => answer.header(name).trim().parse().ok(),
            None => number(at(body, path)?),
        }
    }

    fn page(&self, base: &Url, position: &str) -> Url {
        let size = |size: &Option<Size>| {
            size.as_ref()
                .map(|s| (s.param.clone(), s.value.to_string()))
        };
        let mut pairs: Vec<(String, String)> = Vec::new();
        match &self.paging {
            PageStyle::Page { param, size: s, .. } | PageStyle::Offset { param, size: s } => {
                pairs.push((param.clone(), position.to_owned()));
                pairs.extend(size(s));
            }
            PageStyle::Token { param, .. } if !position.is_empty() => {
                pairs.push((param.clone(), position.to_owned()));
            }
            PageStyle::Next { .. } | PageStyle::LinkHeader if !position.is_empty() => {
                return base.join(position).unwrap_or_else(|_| base.clone());
            }
            _ => {}
        }
        set_query(base, &pairs)
    }

    fn is_short(&self, size: &Option<Size>, total: Option<u64>, rows: usize) -> bool {
        total.is_none() && size.as_ref().is_some_and(|s| (rows as u64) < s.value)
    }

    /// Whether nothing but the next page can tell that this one is the last.
    fn may_be_last(&self, total: Option<u64>, rows: usize) -> bool {
        match &self.paging {
            PageStyle::Page { size, .. } | PageStyle::Offset { size, .. } => {
                self.is_short(size, total, rows)
            }
            _ => false,
        }
    }

    /// Where the next page is, `None` at the end.
    fn after(
        &self,
        position: &str,
        answer: &Answer,
        body: &Value,
        rows: usize,
        read: u64,
        longest: usize,
    ) -> Option<String> {
        let total = self.total(answer, body);
        let ended = rows == 0 || total.is_some_and(|t| read >= t);
        // A server may cap the length asked for: without a total, the last page
        // is one that is shorter than another was.
        let short = |size: &Option<Size>| self.is_short(size, total, rows) && rows < longest;
        match &self.paging {
            PageStyle::Single => None,
            PageStyle::Page { size, .. } => (!ended && !short(size))
                .then(|| (position.parse::<u64>().unwrap_or(0) + 1).to_string()),
            PageStyle::Offset { size, .. } => (!ended && !short(size))
                .then(|| (position.parse::<u64>().unwrap_or(0) + rows as u64).to_string()),
            PageStyle::Next { path } => at(body, path)
                .and_then(|n| scalar(n).or_else(|| text_at(n, "href")))
                .and_then(|n| answer.url.join(&n).ok())
                .map(String::from),
            PageStyle::LinkHeader => {
                let next = link_next(answer.header("link"))?;
                answer.url.join(next).ok().map(String::from)
            }
            PageStyle::Token { path, .. } => text_at(body, path).filter(|_| rows > 0),
        }
    }

    /// Reads every page from `base`. `convert` makes items of one row.
    pub fn read(
        &self,
        client: &Client,
        base: &Url,
        start: &Start,
        mut convert: impl FnMut(&Value) -> Result<Vec<Item>, Failure>,
        sink: Sink<'_>,
    ) -> Result<Cursor, Failure> {
        let mut at_now: Position = match &start.resume {
            Some(saved) => serde_json::from_str(saved).unwrap_or_default(),
            None => Position::default(),
        };
        if at_now.page.is_empty() {
            at_now.page = match &self.paging {
                PageStyle::Page { first, .. } => first.to_string(),
                PageStyle::Offset { .. } => "0".to_owned(),
                _ => String::new(),
            };
        }
        let mut paging = Paging::new();
        loop {
            paging.next(&at_now.page)?;
            let page = client
                .get(&self.page(base, &at_now.page))
                .and_then(|answer| {
                    let body = answer.json()?;
                    let rows = self.rows(&body).ok_or_else(|| {
                        let detail = format!("no list at {:?}", self.records);
                        Failure::new(Code::NotUnderstood, detail)
                    })?;
                    paging.got(
                        rows.iter()
                            .map(|r| text_at(r, &self.id).unwrap_or_else(|| r.to_string())),
                    )?;
                    Ok((answer, body))
                });
            let (answer, body) = match page {
                Ok(page) => page,
                // Past the end, servers refuse, or give the last page again.
                Err(f) if at_now.may_be_over && is_refusal(f.code) => break,
                Err(f) => return Err(f),
            };
            let rows = self.rows(&body).unwrap_or_default();
            at_now.began = at_now.began.or_else(|| server_time(&answer));
            at_now.read += rows.len() as u64;
            let total = self.total(&answer, &body);
            if let Some(total) = total {
                sink(Item::Announced(total))?;
            }
            for row in &rows {
                for item in convert(row)? {
                    sink(item)?;
                }
            }
            let longest = at_now.longest;
            at_now.longest = longest.max(rows.len());
            at_now.may_be_over = self.may_be_last(total, rows.len());
            match self.after(
                &at_now.page,
                &answer,
                &body,
                rows.len(),
                at_now.read,
                longest,
            ) {
                Some(next) => at_now.page = next,
                None => break,
            }
            sink(Item::Checkpoint(
                serde_json::to_string(&at_now).unwrap_or_default(),
            ))?;
        }
        Ok(at_now.began)
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Position {
    page: String,
    read: u64,
    began: Option<String>,
    /// The length of the longest page so far.
    #[serde(default)]
    longest: usize,
    /// The page before may have been the last one.
    #[serde(default)]
    may_be_over: bool,
}

fn is_refusal(code: Code) -> bool {
    matches!(
        code,
        Code::NotFound | Code::ProtocolError | Code::NotUnderstood | Code::EndlessPaging
    )
}

/// The server's clock, a little early, for the next incremental reading.
pub(crate) fn server_time(answer: &Answer) -> Option<String> {
    let at = httpdate::parse_http_date(answer.header("date")).ok()?;
    let seconds = at.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    Some(rfc3339(i64::try_from(seconds).ok()? - 300))
}

fn link_next(header: &str) -> Option<&str> {
    // Cut at the addresses: they may hold commas.
    header.split('<').skip(1).find_map(|link| {
        let (address, rest) = link.split_once('>')?;
        rest.replace(['"', ' '], "")
            .contains("rel=next")
            .then_some(address)
    })
}

/// `url` with these parameters, in place of its own of the same names.
fn set_query(url: &Url, pairs: &[(String, String)]) -> Url {
    let kept: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(k, _)| !pairs.iter().any(|(p, _)| p == k))
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let mut out = url.clone();
    out.set_query(None);
    if kept.is_empty() && pairs.is_empty() {
        return out;
    }
    let all: Vec<(&str, &str)> = kept
        .iter()
        .chain(pairs)
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    with_query(&out, &all)
}

/// What Silene understood of an unknown interface, for a person to confirm.
#[derive(Debug, Clone, PartialEq)]
pub struct Proposal {
    pub api: Api,
    /// The records of the sample, to propose a mapping from.
    pub rows: Vec<Value>,
    /// The interface announces more records than the sample holds, and nothing
    /// shows how to ask for the rest.
    pub partial: bool,
}

const ID_NAMES: [&str; 14] = [
    "id",
    "identifier",
    "uuid",
    "guid",
    "objectid",
    "recordid",
    "itemid",
    "_id",
    "@id",
    "key",
    "ark",
    "inventorynumber",
    "number",
    "slug",
];
const NEXT_PATHS: [&str; 16] = [
    "next",
    "links.next",
    "_links.next",
    "paging.next",
    "pagination.next",
    "pagination.next_url",
    "pagination.next_page_url",
    "info.next",
    "meta.next",
    "meta.next_page_url",
    "next_page_url",
    "nextPage",
    "nextLink",
    "@odata.nextLink",
    "view.next",
    "hydra:view.hydra:next",
];
/// Where the token is, and the parameter that sends it back.
const TOKENS: [(&str, &str); 6] = [
    ("nextCursor", "cursor"),
    ("next_cursor", "cursor"),
    ("meta.next_cursor", "cursor"),
    ("nextPageToken", "pageToken"),
    ("next_page_token", "page_token"),
    ("resumptionToken", "resumptionToken"),
];
const PAGE_PARAMS: [&str; 6] = [
    "page",
    "p",
    "pageNumber",
    "page_number",
    "pagenum",
    "pageNum",
];
const OFFSET_PARAMS: [&str; 8] = [
    "offset",
    "start",
    "from",
    "skip",
    "startIndex",
    "startAt",
    "startat",
    "first",
];
const SIZE_PARAMS: [&str; 12] = [
    "limit",
    "per_page",
    "perPage",
    "pageSize",
    "page_size",
    "pagesize",
    "size",
    "rows",
    "count",
    "hitsPerPage",
    "take",
    "max",
];

fn folded(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '@' | '_'))
        .collect::<String>()
        .to_lowercase()
}

/// Every list of objects of an answer, by its path.
fn lists<'a>(value: &'a Value, path: &str, depth: usize, out: &mut Vec<(String, &'a Vec<Value>)>) {
    match value {
        Value::Array(list) if !list.is_empty() && list.iter().all(Value::is_object) => {
            out.push((path.to_owned(), list));
        }
        Value::Object(map) if depth < 5 => {
            for (key, inner) in map {
                let path = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                lists(inner, &path, depth + 1, out);
            }
        }
        _ => {}
    }
}

/// The path of a field that names each row and is never the same twice.
fn find_id(rows: &[Value]) -> Option<String> {
    let mut paths: Vec<String> = Vec::new();
    for (key, value) in rows.first()?.as_object()? {
        match value {
            Value::Object(inner) => paths.extend(inner.keys().map(|k| format!("{key}.{k}"))),
            _ => paths.push(key.clone()),
        }
    }
    let unique = |path: &str| {
        let ids: Vec<_> = rows.iter().filter_map(|r| text_at(r, path)).collect();
        let distinct: std::collections::HashSet<_> = ids.iter().collect();
        ids.len() == rows.len() && distinct.len() == ids.len()
    };
    let rank = |path: &str| {
        let name = folded(path.rsplit('.').next().unwrap_or(path));
        let nested = usize::from(path.contains('.')) * 40;
        let place = ID_NAMES
            .iter()
            .position(|n| folded(n) == name || folded(n) == name.replace('_', ""))
            .or_else(|| name.ends_with("id").then_some(20));
        place.map(|p| p + nested)
    };
    paths
        .into_iter()
        .filter_map(|p| Some((rank(&p)?, p)))
        .filter(|(_, p)| unique(p))
        .min()
        .map(|(_, p)| p)
}

fn find_total(body: &Value, rows: usize) -> Option<(String, u64)> {
    fn walk(value: &Value, path: &str, depth: usize, out: &mut Vec<(String, u64)>) {
        let Some(map) = value.as_object().filter(|_| depth < 4) else {
            return;
        };
        for (key, inner) in map {
            let here = if path.is_empty() {
                key.clone()
            } else {
                format!("{path}.{key}")
            };
            let name = folded(key).replace('_', "");
            let counts = [
                "total", "count", "numfound", "hits", "nhits", "found", "size",
            ];
            let is_total = name.starts_with("total") && !name.contains("page")
                || counts.contains(&name.as_str());
            match number(inner) {
                Some(n) if is_total => out.push((here, n)),
                _ => walk(inner, &here, depth + 1, out),
            }
        }
    }
    let mut found = Vec::new();
    walk(body, "", 0, &mut found);
    found.retain(|(_, n)| *n >= rows as u64);
    found.into_iter().max_by_key(|(_, n)| *n)
}

/// Reads the shape of one answer: the list of records, their identifier, and
/// how to turn the page. `None` when there is no list of records in it.
pub fn propose_api(answer: &Answer) -> Option<Proposal> {
    let body = answer.json().ok()?;
    let mut found = Vec::new();
    lists(&body, "", 0, &mut found);
    // Records are the list whose rows say the most: more than facets, menus or
    // links, which hold a label and a number.
    let (records, rows) = found
        .into_iter()
        .filter_map(|(path, list)| {
            let width = list
                .iter()
                .map(|r| r.as_object().map_or(0, |o| o.len()))
                .max()?;
            let has_id = find_id(list).is_some();
            (width >= 3 || has_id).then_some((usize::from(has_id), width, path, list))
        })
        .max_by_key(|(has_id, width, path, list)| {
            (
                *has_id,
                width * list.len().min(20),
                std::cmp::Reverse(path.len()),
            )
        })
        .map(|(_, _, path, list)| (path, list.clone()))?;
    let id = find_id(&rows)?;
    let total = find_total(&body, rows.len());
    let asked: Vec<(String, String)> = answer
        .url
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let param = |names: &[&str]| {
        asked
            .iter()
            .find(|(k, _)| names.iter().any(|n| n.eq_ignore_ascii_case(k)))
            .cloned()
    };
    let size = param(&SIZE_PARAMS).and_then(|(param, v)| {
        Some(Size {
            param,
            value: v.parse().ok()?,
        })
    });
    let next = NEXT_PATHS.iter().find(|p| {
        at(&body, p)
            .and_then(|n| scalar(n).or_else(|| text_at(n, "href")))
            .is_some_and(|n| n.contains('/') || n.starts_with('?'))
    });
    let paging = if let Some(path) = next {
        PageStyle::Next {
            path: (*path).to_owned(),
        }
    } else if link_next(answer.header("link")).is_some() {
        PageStyle::LinkHeader
    } else if let Some((path, param)) = TOKENS.iter().find(|(p, _)| text_at(&body, p).is_some()) {
        PageStyle::Token {
            path: (*path).to_owned(),
            param: (*param).to_owned(),
        }
    } else if let Some((param, value)) = param(&PAGE_PARAMS) {
        PageStyle::Page {
            param,
            first: u64::from(value != "0"),
            size,
        }
    } else if let Some((param, _)) = param(&OFFSET_PARAMS) {
        PageStyle::Offset { param, size }
    } else if let Some(name) = ["page", "currentPage", "current_page"]
        .iter()
        .find(|p| at(&body, p).and_then(number).is_some())
    {
        PageStyle::Page {
            param: "page".to_owned(),
            first: at(&body, name).and_then(number).unwrap_or(1).min(1),
            size,
        }
    } else if at(&body, "offset").and_then(number).is_some() {
        PageStyle::Offset {
            param: "offset".to_owned(),
            size,
        }
    } else {
        PageStyle::Single
    };
    let partial =
        paging == PageStyle::Single && total.as_ref().is_some_and(|(_, t)| *t > rows.len() as u64);
    Some(Proposal {
        api: Api {
            records,
            id,
            paging,
            total: total.map(|(path, _)| path),
        },
        rows,
        partial,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn answer(url: &str, body: Value, link: Option<&str>) -> Answer {
        Answer {
            url: Url::parse(url).unwrap(),
            status: 200,
            headers: link
                .map(|l| ("link".to_owned(), l.to_owned()))
                .into_iter()
                .collect(),
            body: body.to_string().into_bytes(),
        }
    }

    fn rows(n: usize) -> Value {
        (0..n)
            .map(|i| json!({"objectID": i + 1, "title": "Vase", "date": "1900", "tags": []}))
            .collect()
    }

    #[test]
    fn the_next_page_may_have_commas_in_its_address() {
        for (header, next) in [
            (
                "<https://a.example/i?f=a,b&page=1>; rel=\"prev\", <https://a.example/i?f=a,b&page=3>; rel=\"next\"",
                Some("https://a.example/i?f=a,b&page=3"),
            ),
            (
                "<https://a.example/2>; title=\"b, c\"; rel=next",
                Some("https://a.example/2"),
            ),
            ("<https://a.example/1>; rel=\"first\"", None),
            ("", None),
        ] {
            assert_eq!(link_next(header), next, "{header}");
        }
    }

    #[test]
    fn finds_the_list_the_identifier_and_the_pages() {
        // Shapes of public museum APIs, with made-up records.
        let page = |param: &str, first, size| PageStyle::Page {
            param: param.into(),
            first,
            size,
        };
        let cases = [
            (
                "https://a.example/objects?page=1&size=2",
                json!({"info": {"totalrecords": 9, "page": 1}, "records": rows(2),
                       "facets": [{"label": "x", "count": 100, "kind": "y"}]}),
                None,
                (
                    "records",
                    page("page", 1, Size::new("size", 2)),
                    Some("info.totalrecords"),
                    false,
                ),
            ),
            (
                "https://a.example/objects",
                json!({"info": {"totalrecords": 9, "next": "https://a.example/objects?page=2"},
                       "records": rows(2)}),
                None,
                (
                    "records",
                    PageStyle::Next {
                        path: "info.next".into(),
                    },
                    Some("info.totalrecords"),
                    false,
                ),
            ),
            (
                "https://a.example/api",
                rows(3),
                Some(
                    "<https://a.example/api?page=2>; rel=\"next\", <https://a.example/api>; rel=\"first\"",
                ),
                ("", PageStyle::LinkHeader, None, false),
            ),
            (
                "https://a.example/search?q=&start=0&rows=2",
                json!({"response": {"numFound": 5, "docs": rows(2)}}),
                None,
                (
                    "response.docs",
                    PageStyle::Offset {
                        param: "start".into(),
                        size: Size::new("rows", 2),
                    },
                    Some("response.numFound"),
                    false,
                ),
            ),
            (
                "https://a.example/list",
                json!({"total": 5, "data": rows(2)}),
                None,
                ("data", PageStyle::Single, Some("total"), true),
            ),
            (
                "https://a.example/list",
                json!({"items": rows(2), "nextCursor": "abc"}),
                None,
                (
                    "items",
                    PageStyle::Token {
                        path: "nextCursor".into(),
                        param: "cursor".into(),
                    },
                    None,
                    false,
                ),
            ),
        ];
        for (url, body, link, (records, paging, total, partial)) in cases {
            let got = propose_api(&answer(url, body, link)).unwrap();
            assert_eq!(got.api.records, records, "{url}");
            assert_eq!(got.api.id, "objectID");
            assert_eq!(got.api.paging, paging, "{url}");
            assert_eq!(got.api.total.as_deref(), total, "{url}");
            assert_eq!(got.partial, partial, "{url}");
        }
        for not in [
            json!({"error": "no"}),
            json!([1, 2]),
            json!([{"a": 1, "b": 2}]),
        ] {
            assert_eq!(propose_api(&answer("https://a.example/", not, None)), None);
        }
    }
}
