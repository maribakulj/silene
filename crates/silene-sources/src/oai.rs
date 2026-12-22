//! OAI-PMH 2.0, as the servers in service speak it.
//!
//! Records are keyed by the identifier of their OAI header, which is what a
//! deletion names. A server's own idea of its address (`baseURL`) is often
//! wrong and is never followed.

use crate::config::with_query;
use crate::connector::{Cursor, Item, Paging, Sink, Start};
use crate::failure::{Code, Failure};
use crate::http::{Answer, Client};
use serde::{Deserialize, Serialize};
use silene_formats::xml::{self, Element};
use silene_store::{parse_rfc3339, rfc3339};
use url::Url;

/// An incremental reading starts a little before the last one, for records
/// written while it ran and for clocks that disagree.
pub const OVERLAP_SECONDS: i64 = 300;
const DAY: i64 = 86_400;
const MAX_ROOT_BYTES: usize = 16 * 1024;

/// What `Identify` says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Identity {
    pub name: String,
    pub day_granularity: bool,
    /// It lists deletions, for a time at least.
    pub lists_deletions: bool,
    /// The address the answer gives for the request: a clue to the software.
    pub request: String,
    /// Names found in the optional descriptions: a clue too.
    pub toolkit: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Format {
    pub prefix: String,
    pub namespace: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Set {
    pub spec: String,
    pub name: String,
}

/// One harvested record, before a format reader looks at it.
pub struct Harvested<'a> {
    pub id: String,
    pub datestamp: Option<String>,
    pub sets: Vec<String>,
    pub metadata: &'a Element,
}

pub struct Oai<'a> {
    pub client: &'a Client,
    /// It may hold a query of its own, as PMB's does.
    pub base: Url,
    /// How far before the last reading the next one starts.
    pub overlap: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Checkpoint {
    token: String,
    /// The server's clock when the reading began.
    began: Option<String>,
}

/// An error the protocol defines, with its code.
fn protocol_error(root: &Element) -> Option<(String, String)> {
    let error = root.first("error")?;
    let code = error.attr("code").unwrap_or("error").to_owned();
    Some((code, error.text().chars().take(200).collect()))
}

impl Oai<'_> {
    fn ask(&self, pairs: &[(&str, &str)]) -> Result<Page, Failure> {
        let answer = self.client.ask(&with_query(&self.base, pairs))?;
        // Some servers send protocol errors with an HTTP error status.
        if answer.status >= 400 {
            let page = Page::parse(&answer)
                .ok()
                .filter(|p| p.root.name == "OAI-PMH");
            return page.ok_or_else(|| answer.ok().err().unwrap_or(Code::ProtocolError.into()));
        }
        let page = Page::parse(&answer)?;
        if page.root.name != "OAI-PMH" {
            return Err(Failure::new(Code::NotUnderstood, "not an OAI-PMH answer"));
        }
        Ok(page)
    }

    fn ask_ok(&self, pairs: &[(&str, &str)]) -> Result<Element, Failure> {
        let page = self.ask(pairs)?;
        match protocol_error(&page.root) {
            Some((code, text)) => Err(Failure::new(Code::ProtocolError, format!("{code}: {text}"))),
            None => Ok(page.root),
        }
    }

    pub fn identify(&self) -> Result<Identity, Failure> {
        let root = self.ask_ok(&[("verb", "Identify")])?;
        identity(&root).ok_or_else(|| Failure::new(Code::NotUnderstood, "no Identify"))
    }

    pub fn formats(&self) -> Result<Vec<Format>, Failure> {
        let root = self.ask_ok(&[("verb", "ListMetadataFormats")])?;
        let list = root.first("ListMetadataFormats");
        Ok(list
            .into_iter()
            .flat_map(|l| l.all("metadataFormat"))
            .filter_map(|f| {
                Some(Format {
                    prefix: f.first("metadataPrefix")?.value()?,
                    // Koha writes the schema's address after the namespace.
                    namespace: f
                        .first("metadataNamespace")
                        .map(Element::text)
                        .and_then(|t| t.split_whitespace().next().map(str::to_owned))
                        .unwrap_or_default(),
                })
            })
            .collect())
    }

    /// The first sets, at most `limit`: some repositories have thousands.
    pub fn sets(&self, limit: usize) -> Result<Vec<Set>, Failure> {
        let mut sets = Vec::new();
        let mut paging = Paging::new();
        let mut token = String::new();
        loop {
            paging.next(&token)?;
            let mut ask = vec![("verb", "ListSets")];
            if !token.is_empty() {
                ask.push(("resumptionToken", &token));
            }
            let page = self.ask(&ask)?;
            match protocol_error(&page.root) {
                Some((code, _)) if code == "noSetHierarchy" => return Ok(sets),
                Some((code, text)) => {
                    return Err(Failure::new(Code::ProtocolError, format!("{code}: {text}")));
                }
                None => {}
            }
            let Some(list) = page.root.first("ListSets") else {
                return Ok(sets);
            };
            for set in list.all("set") {
                if let Some(spec) = set.first("setSpec").and_then(Element::value) {
                    let name = set.first("setName").map(Element::text).unwrap_or_default();
                    sets.push(Set { name, spec });
                }
            }
            match list.first("resumptionToken").and_then(Element::value) {
                Some(next) if sets.len() < limit => token = next,
                _ => break,
            }
        }
        sets.truncate(limit);
        Ok(sets)
    }

    /// The record as served now; `None` when it is deleted or unknown.
    pub fn record(&self, id: &str, prefix: &str) -> Result<Option<Element>, Failure> {
        let page = self.ask(&[
            ("verb", "GetRecord"),
            ("identifier", id),
            ("metadataPrefix", prefix),
        ])?;
        match protocol_error(&page.root) {
            Some((code, _)) if code == "idDoesNotExist" => return Ok(None),
            Some((code, text)) => {
                return Err(Failure::new(Code::ProtocolError, format!("{code}: {text}")));
            }
            None => {}
        }
        let record = page.root.at(&["GetRecord", "record"]).cloned();
        Ok(record.filter(|r| r.first("metadata").is_some() && !is_deleted(r)))
    }

    /// Reads the list in `prefix`. `convert` makes items of one record.
    pub fn harvest(
        &self,
        prefix: &str,
        set: Option<&str>,
        start: &Start,
        mut convert: impl FnMut(&Harvested<'_>) -> Result<Vec<Item>, Failure>,
        sink: Sink<'_>,
    ) -> Result<Cursor, Failure> {
        let from = match &start.since {
            Some(since) => Some(self.from(since)?),
            None => None,
        };
        let mut at: Checkpoint = start
            .resume
            .as_deref()
            .and_then(|c| serde_json::from_str(c).ok())
            .unwrap_or_default();
        let mut paging = Paging::new();
        let mut restarted = false;
        loop {
            paging.next(&at.token)?;
            let mut ask = vec![("verb", "ListRecords")];
            if at.token.is_empty() {
                ask.push(("metadataPrefix", prefix));
                ask.extend(set.map(|s| ("set", s)));
                ask.extend(from.as_deref().map(|f| ("from", f)));
            } else {
                ask.push(("resumptionToken", &at.token));
            }
            let page = self.ask(&ask)?;
            match protocol_error(&page.root) {
                Some((code, _)) if code == "noRecordsMatch" => {
                    at.began = at.began.or(page.date());
                    break;
                }
                // The token expired: the list starts again, once. What was
                // read is read again, and replaces itself.
                Some((code, _)) if code == "badResumptionToken" && !restarted => {
                    restarted = true;
                    paging = Paging::new();
                    at = Checkpoint::default();
                    continue;
                }
                Some((code, text)) => {
                    return Err(Failure::new(Code::ProtocolError, format!("{code}: {text}")));
                }
                None => {}
            }
            at.began = at.began.or(page.date());
            let Some(list) = page.root.first("ListRecords") else {
                return Err(Failure::new(Code::NotUnderstood, "no ListRecords"));
            };
            let token = list.first("resumptionToken");
            let total = token
                .and_then(|t| t.attr("completeListSize"))
                .and_then(|n| n.trim().parse().ok());
            if let Some(total) = total {
                sink(Item::Announced(total))?;
            }
            let errors = list.all("error").map(Element::text);
            paging.got(list.all("record").filter_map(header_id).chain(errors))?;
            for record in list.all("record") {
                for item in items(record, &mut convert)? {
                    sink(item)?;
                }
            }
            // AtoM, for a description without the format asked for.
            for error in list.all("error") {
                let reason: String = error.text().chars().take(200).collect();
                let id = reason.split_whitespace().rfind(|w| w.starts_with("oai:"));
                let id = id.map(|w| w.trim_end_matches('.').to_owned());
                sink(Item::Failed { id, reason })?;
            }
            for (id, reason) in page.unreadable {
                sink(Item::Failed { id, reason })?;
            }
            match token.and_then(Element::value) {
                Some(next) => at.token = next,
                None => break,
            }
            sink(Item::Checkpoint(
                serde_json::to_string(&at).unwrap_or_default(),
            ))?;
        }
        Ok(at.began)
    }

    /// The `from` of an incremental reading, at the server's granularity.
    fn from(&self, since: &str) -> Result<String, Failure> {
        let seconds = instant(since)
            .ok_or_else(|| Failure::new(Code::BadConfiguration, "the cursor is not a date"))?;
        Ok(if self.identify()?.day_granularity {
            rfc3339(seconds - DAY.max(self.overlap))[..10].to_owned()
        } else {
            rfc3339(seconds - self.overlap)
        })
    }
}

/// `responseDate` as servers write it: with an offset, fractions or no zone.
pub fn instant(text: &str) -> Option<i64> {
    let text = text.trim();
    let day = text.get(..10)?;
    let rest = text.get(10..).unwrap_or("").trim_start_matches(['T', ' ']);
    let time = rest.get(..8).unwrap_or("00:00:00");
    let base = parse_rfc3339(&format!("{day}T{time}Z"))?;
    let zone = rest.get(8..).unwrap_or("");
    let offset = zone.rfind(['+', '-']).and_then(|at| {
        // "+01:00", "+0100" or "+01".
        let digits = zone.get(at + 1..)?;
        let (hours, minutes) = match digits.split_once(':') {
            Some(parts) => parts,
            None if digits.len() == 4 => digits.split_at_checked(2)?,
            None => (digits, "0"),
        };
        let seconds = hours.parse::<i64>().ok()? * 3600 + minutes.parse::<i64>().ok()? * 60;
        Some(if zone[at..].starts_with('-') {
            -seconds
        } else {
            seconds
        })
    });
    Some(base - offset.unwrap_or(0))
}

pub fn identity(root: &Element) -> Option<Identity> {
    let info = root.first("Identify")?;
    let text = |name| info.first(name).map(Element::text).unwrap_or_default();
    Some(Identity {
        name: text("repositoryName"),
        day_granularity: text("granularity") == "YYYY-MM-DD",
        lists_deletions: matches!(text("deletedRecord").as_str(), "persistent" | "transient"),
        request: root.first("request").map(Element::text).unwrap_or_default(),
        toolkit: info
            .descendants("toolkit")
            .iter()
            .map(|t| t.text())
            .collect::<Vec<_>>()
            .join(" "),
    })
}

fn is_deleted(record: &Element) -> bool {
    record
        .first("header")
        .and_then(|h| h.attr("status"))
        .is_some_and(|s| s.trim() == "deleted")
}

fn header_id(record: &Element) -> Option<String> {
    record.at(&["header", "identifier"])?.value()
}

fn items(
    record: &Element,
    convert: &mut impl FnMut(&Harvested<'_>) -> Result<Vec<Item>, Failure>,
) -> Result<Vec<Item>, Failure> {
    let Some(id) = header_id(record) else {
        let reason = "a record without an identifier".to_owned();
        return Ok(vec![Item::Failed { id: None, reason }]);
    };
    if is_deleted(record) {
        return Ok(vec![Item::Gone(id)]);
    }
    let Some(metadata) = record.first("metadata").and_then(|m| m.elements().next()) else {
        return Ok(vec![Item::Failed {
            id: Some(id),
            reason: "a record without content".to_owned(),
        }]);
    };
    let header = |name| {
        let values = record.first("header").into_iter();
        values
            .flat_map(move |h| h.all(name))
            .filter_map(Element::value)
    };
    convert(&Harvested {
        id,
        datestamp: header("datestamp").next(),
        sets: header("setSpec").collect(),
        metadata,
    })
}

/// A page, and the records of it that were not XML.
struct Page {
    root: Element,
    unreadable: Unreadable,
}

impl Page {
    fn date(&self) -> Option<String> {
        let date = self.root.first("responseDate").and_then(Element::value);
        date.filter(|d| instant(d).is_some())
    }

    /// Catalogues hold control characters and stray ampersands, and one such
    /// record must not hide all the others.
    fn parse(answer: &Answer) -> Result<Self, Failure> {
        let first = answer.xml();
        if first.is_ok() || answer.is_html() || !answer.body.windows(7).any(|w| w == b"OAI-PMH") {
            return first.map(|root| Self {
                root,
                unreadable: Vec::new(),
            });
        }
        let text = clean(&answer.text());
        if let Ok(root) = xml::parse(text.as_bytes()) {
            return Ok(Self {
                root,
                unreadable: Vec::new(),
            });
        }
        without_broken(&text)
            .and_then(|(text, unreadable)| {
                let root = xml::parse(text.as_bytes()).ok()?;
                Some(Self { root, unreadable })
            })
            .ok_or_else(|| first.err().unwrap_or(Code::NotUnderstood.into()))
    }
}

/// Drops what XML forbids and escapes the ampersands that name nothing.
fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let stray = |c: char| match c {
        '&' | '\u{FFFE}' | '\u{FFFF}' => true,
        '\t' | '\n' | '\r' => false,
        c => c < ' ',
    };
    // Never further than the next one: an answer may hold millions.
    while let Some(at) = rest.find(stray) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let entity = rest
            .strip_prefix('&')
            .and_then(|r| {
                let end = r.find(|c: char| !c.is_ascii_alphanumeric() && c != '#')?;
                r[end..].starts_with(';').then_some(&r[..end])
            })
            .filter(|n| n.len() <= 8);
        let known = entity.and_then(|name| match name {
            "amp" | "lt" | "gt" | "quot" | "apos" => Some(format!("&{name};")),
            "nbsp" => Some("\u{a0}".to_owned()),
            _ => {
                let digits = name.strip_prefix('#')?;
                let code = match digits.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                    None => digits.parse().ok()?,
                };
                let c = char::from_u32(code)?;
                let allowed = c >= ' ' || matches!(c, '\t' | '\n' | '\r');
                Some(if allowed {
                    format!("&{name};")
                } else {
                    String::new()
                })
            }
        });
        match known {
            Some(kept) => {
                out.push_str(&kept);
                rest = &rest[entity.map_or(0, str::len) + 2..];
            }
            None => {
                let c = rest.chars().next().unwrap_or(' ');
                if c == '&' {
                    out.push_str("&amp;");
                }
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Records that were not XML: the identifier, if it could be seen, and why.
type Unreadable = Vec<(Option<String>, String)>;

/// The page without the records that are not well-formed.
fn without_broken(text: &str) -> Option<(String, Unreadable)> {
    // The records are cut in the text, so the tag must be the page's own.
    let open = ["<record>", "<oai:record>"]
        .into_iter()
        .find(|t| text.contains(t))?;
    let close = open.replace('<', "</");
    let root_open = {
        let at = text.find("OAI-PMH")?;
        let start = text[..at].rfind('<')?;
        let end = start + text[start..].find('>')?;
        &text[start..=end]
    };
    // It is read again with each record.
    if root_open.len() > MAX_ROOT_BYTES {
        return None;
    }
    let root_name = root_open[1..].split([' ', '\n', '\t', '\r', '>']).next()?;
    let mut kept = String::new();
    let mut broken = Vec::new();
    let mut pieces = text.split(open);
    kept.push_str(pieces.next()?);
    for piece in pieces {
        let (record, after) = match piece.split_once(close.as_str()) {
            Some((r, a)) => (r, a),
            None => (piece, ""),
        };
        let alone = format!("{root_open}{open}{record}{close}</{root_name}>");
        match xml::parse(alone.as_bytes()) {
            Ok(_) => {
                kept.push_str(open);
                kept.push_str(record);
                kept.push_str(&close);
            }
            Err(error) => {
                let id = record
                    .split_once("identifier>")
                    .and_then(|(_, r)| r.split_once('<'))
                    .and_then(|(id, _)| {
                        xml::parse(format!("<i>{id}</i>").as_bytes()).ok()?.value()
                    });
                broken.push((id, error.to_string()));
            }
        }
        kept.push_str(after);
    }
    Some((kept, broken))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_as_servers_write_them() {
        let expected = parse_rfc3339("2026-12-22T09:22:14Z");
        for text in [
            "2026-12-22T09:22:14Z",
            "2026-12-22T10:22:14+01:00",
            "2026-12-22T04:22:14-05",
            "2026-12-22T10:22:14+0100",
            "2026-12-22T04:52:14-0430",
            "2026-12-22 09:22:14",
            "2026-12-22T09:22:14.123Z",
        ] {
            assert_eq!(instant(text), expected, "{text}");
        }
        assert_eq!(instant("2026-12-22"), parse_rfc3339("2026-12-22T00:00:00Z"));
        assert_eq!(instant("yesterday"), None);
    }

    #[test]
    fn one_broken_record_does_not_hide_the_others() {
        let page = "<OAI-PMH xmlns=\"urn:x\"><ListRecords>\
            <record><header><identifier>a</identifier></header><metadata><t>R&D &nbsp;\u{1} &#x2; 1 &lt; 2 &copy;</t></metadata></record>\
            <record><header><identifier>b&amp;b</identifier></header><metadata><t>1 < 2</t></metadata></record>\
            <record><header><identifier>c</identifier></header><metadata><t>c</t></metadata></record>\
            <resumptionToken>next</resumptionToken></ListRecords></OAI-PMH>";
        let answer = Answer {
            url: Url::parse("https://a.example/oai").unwrap(),
            status: 200,
            headers: Default::default(),
            body: page.into(),
        };
        let page = Page::parse(&answer).unwrap();
        let list = page.root.first("ListRecords").unwrap();
        let ids: Vec<_> = list.all("record").filter_map(header_id).collect();
        assert_eq!(ids, ["a", "c"]);
        let first = list
            .all("record")
            .next()
            .unwrap()
            .first("metadata")
            .unwrap();
        assert_eq!(first.text(), "R&D 1 < 2 &copy;");
        assert_eq!(page.unreadable.len(), 1);
        assert_eq!(page.unreadable[0].0.as_deref(), Some("b&b"));
        assert_eq!(list.first("resumptionToken").unwrap().text(), "next");
    }

    #[test]
    fn very_many_stray_characters_are_cleaned_soon() {
        let begun = std::time::Instant::now();
        for (stray, kept) in [
            ("&", "&amp;"),
            ("\u{1}", ""),
            ("\u{FFFE}", ""),
            ("&a;", "&amp;a;"),
        ] {
            assert!(clean(&stray.repeat(1_000_000)) == kept.repeat(1_000_000));
        }
        let long = " ".repeat(MAX_ROOT_BYTES);
        let page = format!("<OAI-PMH{long}>{}", "<record>".repeat(100_000));
        assert!(without_broken(&page).is_none());
        // Going through the rest again for each would take hours.
        assert!(begun.elapsed().as_secs() < 30, "{:?}", begun.elapsed());
    }
}
