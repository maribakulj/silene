//! Omeka S and Omeka Classic, through their public REST interfaces.
//!
//! Without a key, both only give what their sites show. Silene asks for none.

use super::{Access, media, root};
use crate::config::{Connection, under, with_query};
use crate::connector::{Collection, Connector, Cursor, Sink, Start};
use crate::failure::Failure;
use crate::fields::{Fields, plain};
use crate::http::Client;
use crate::json::{Api, PageStyle, Size, scalar, text_at};
use serde_json::Value;
use silene_formats::{dc, lang};
use silene_model::{
    Concept, Link, MediaKind, Record, Relation, SensitiveKind, SourceRecord, Text, Visibility,
};
use std::collections::HashMap;
use url::Url;

/// The names of collections, by identifier.
type Names = HashMap<String, String>;

fn collection(names: &Names, id: &str) -> Option<Concept> {
    names.get(id).map(Concept::label)
}

/// `date` says nothing of its kind, and is read as the publication's when
/// there is a publisher: it comes last.
fn dates_last<T>(mut terms: Vec<(String, T)>) -> Vec<(String, T)> {
    terms.sort_by_key(|(term, _)| term == "date");
    terms
}

/// Dublin Core when it is, else a field of the institution's own.
fn add(out: &mut SourceRecord, term: &str, own: &str, value: Text, uri: Option<&str>) {
    if term.is_empty() || !dc::add(out, term, value.clone(), uri) {
        let text = match (value.value.is_empty(), uri) {
            (true, Some(uri)) => Text::new(uri),
            _ => value,
        };
        out.record
            .extra
            .entry(own.to_owned())
            .or_default()
            .push(text);
    }
}

pub struct OmekaS {
    client: Client,
    root: Url,
    set: Option<String>,
}

impl OmekaS {
    pub fn new(connection: &Connection, access: &Access<'_>) -> Result<Self, Failure> {
        Ok(Self {
            client: access.client(connection)?,
            root: root(&connection.url()?, &["/api", "/s/", "/admin"]),
            set: connection.options.sets.first().cloned(),
        })
    }

    fn list(path: &str) -> Api {
        Api {
            records: String::new(),
            id: "o:id".to_owned(),
            paging: PageStyle::Page {
                param: "page".to_owned(),
                first: 1,
                size: Size::new("per_page", if path == "items" { 50 } else { 100 }),
            },
            total: Some("header:omeka-s-total-results".to_owned()),
        }
    }

    /// Every row of a short list.
    fn all(&self, path: &str) -> Result<Vec<Value>, Failure> {
        let mut rows = Vec::new();
        let url = under(&self.root, &format!("api/{path}"));
        Self::list(path).read(
            &self.client,
            &url,
            &Start::default(),
            |row| {
                rows.push(row.clone());
                Ok(Vec::new())
            },
            &mut |_| Ok(()),
        )?;
        Ok(rows)
    }

    /// An item set's title: `o:title` may come from a value kept private.
    fn set_names(&self) -> Result<Names, Failure> {
        let rows = self.all("item_sets")?;
        Ok(rows
            .iter()
            .filter(|r| r.get("o:is_public") == Some(&Value::Bool(true)))
            .filter_map(|r| {
                let titles = r.get("dcterms:title")?.as_array()?;
                let title = titles.iter().find(|t| is_shown(t))?;
                Some((text_at(r, "o:id")?, text_at(title, "@value")?))
            })
            .collect())
    }

    fn convert(&self, row: &Value, sets: &Names, sites: &Names) -> SourceRecord {
        let fields = Fields::of(row);
        let id = fields.text("o:id").unwrap_or_default();
        let visibility = match fields.get("o:is_public") {
            Some(Value::Bool(true)) => Visibility::Public,
            Some(_) => Visibility::Hidden("private item".to_owned()),
            None => Visibility::Unknown,
        };
        let record = Record {
            id: id.clone(),
            modified: fields.get("o:modified").and_then(|v| text_at(v, "@value")),
            ..Record::default()
        };
        let mut out = SourceRecord::new(record, visibility);
        fields.skip(&[
            "@context",
            "@id",
            "@type",
            "o:owner",
            "o:resource_class",
            "o:resource_template",
            "o:thumbnail",
            "o:title",
            "o:created",
            "o:primary_media",
            "@reverse",
        ]);
        for set in fields.list("o:item_set") {
            let name = text_at(set, "o:id").and_then(|i| collection(sets, &i));
            out.record.collections.extend(name);
        }
        let site = fields.list("o:site").into_iter().find_map(|s| {
            let slug = sites.get(&text_at(s, "o:id")?)?;
            Some(under(&self.root, &format!("s/{slug}/item/{id}")))
        });
        out.record
            .media
            .extend(site.map(|url| media(url, MediaKind::Page)));
        if let Some(sizes) = fields.get("thumbnail_display_urls") {
            for (size, kind) in [
                ("large", MediaKind::Image),
                ("medium", MediaKind::Thumbnail),
            ] {
                let url = text_at(sizes, size);
                out.record.media.extend(url.map(|u| media(u, kind)));
            }
        }
        let files = fields.list("o:media").len();
        if files > 1 {
            out.not_read("o:media", "only the first image of the item is taken");
        }
        let mut terms = Vec::new();
        for (term, values) in fields.left() {
            match values.as_array().filter(|_| term.contains(':')) {
                Some(values) => {
                    let name = term.strip_prefix("dcterms:").unwrap_or("");
                    terms.push((name.to_owned(), (term, values)));
                }
                None => out.not_read(term, "added by a module Silene does not know"),
            }
        }
        for (name, (term, values)) in dates_last(terms) {
            for value in values {
                self.value(&mut out, &name, term, value, sets);
            }
        }
        out
    }

    fn value(&self, out: &mut SourceRecord, name: &str, term: &str, value: &Value, sets: &Names) {
        if !is_shown(value) {
            out.withhold(SensitiveKind::Other, term);
            return;
        }
        if value.get("@annotation").is_some() {
            out.not_read(format!("{term}/@annotation"), "a note on the value");
        }
        let kind = text_at(value, "type").unwrap_or_default();
        let lang = text_at(value, "@language").and_then(|l| lang::bcp47(&l));
        if kind.starts_with("resource") {
            // `display_title` may be a title kept private: an item is named by
            // its own record, a set by the title it shows.
            let id = text_at(value, "value_resource_id").unwrap_or_default();
            let link = match text_at(value, "value_resource_name").as_deref() {
                Some("items") => Link {
                    record_id: Some(id),
                    ..Link::default()
                },
                Some("item_sets") if sets.contains_key(&id) => Link {
                    label: sets.get(&id).map(Text::new),
                    ..Link::default()
                },
                _ => {
                    out.not_read(term, "a link to what shows no title of its own");
                    return;
                }
            };
            let label = || text_at(value, "property_label").map(Text::new);
            out.record.relations.push(match name {
                "isPartOf" => Relation::PartOf { link },
                "hasPart" => Relation::HasPart { link },
                _ => Relation::Related {
                    link,
                    label: label(),
                },
            });
            return;
        }
        let uri = text_at(value, "@id");
        let text = text_at(value, "@value").or_else(|| text_at(value, "o:label"));
        let text = Text {
            value: text.as_deref().map(plain).unwrap_or_default(),
            lang,
        };
        add(out, name, term, text, uri.as_deref());
    }
}

/// A value may be private in a public item.
fn is_shown(value: &Value) -> bool {
    value.get("is_public") != Some(&Value::Bool(false))
}

impl Connector for OmekaS {
    fn collections(&self) -> Result<Vec<Collection>, Failure> {
        let names = self.set_names()?;
        let one = |(key, label)| Collection {
            key,
            label,
            count: None,
        };
        Ok(names.into_iter().map(one).collect())
    }

    fn read(&self, start: &Start, sink: Sink<'_>) -> Result<Cursor, Failure> {
        let sets = self.set_names()?;
        let sites: Names = self
            .all("sites")?
            .iter()
            .filter_map(|s| Some((text_at(s, "o:id")?, text_at(s, "o:slug")?)))
            .collect();
        let mut pairs = vec![("sort_by", "id"), ("sort_order", "asc")];
        pairs.extend(self.set.as_deref().map(|s| ("item_set_id", s)));
        pairs.extend(start.since.as_deref().map(|s| ("modified_after", s)));
        let url = with_query(&under(&self.root, "api/items"), &pairs);
        Self::list("items").read(
            &self.client,
            &url,
            start,
            |row| Ok(vec![self.convert(row, &sets, &sites).into()]),
            sink,
        )
    }
}

pub struct OmekaClassic {
    client: Client,
    root: Url,
    set: Option<String>,
}

impl OmekaClassic {
    pub fn new(connection: &Connection, access: &Access<'_>) -> Result<Self, Failure> {
        Ok(Self {
            client: access.client(connection)?,
            root: root(
                &connection.url()?,
                &["/api", "/items", "/collections", "/exhibits", "/admin"],
            ),
            set: connection.options.sets.first().cloned(),
        })
    }

    fn list() -> Api {
        Api {
            records: String::new(),
            id: "id".to_owned(),
            paging: PageStyle::Page {
                param: "page".to_owned(),
                first: 1,
                // The site sets its own maximum, 50 unless changed.
                size: Size::new("per_page", 50),
            },
            total: Some("header:omeka-total-results".to_owned()),
        }
    }

    fn collection_names(&self) -> Result<Names, Failure> {
        let mut names = Names::new();
        Self::list().read(
            &self.client,
            &under(&self.root, "api/collections"),
            &Start::default(),
            |row| {
                if row.get("public") != Some(&Value::Bool(true)) {
                    return Ok(Vec::new());
                }
                let title = elements(row).into_iter().find(|(name, ..)| name == "title");
                if let (Some(id), Some((_, _, text))) = (text_at(row, "id"), title) {
                    names.insert(id, text.value);
                }
                Ok(Vec::new())
            },
            &mut |_| Ok(()),
        )?;
        Ok(names)
    }

    fn files(&self, item: &str, out: &mut SourceRecord) -> Result<(), Failure> {
        let url = with_query(&under(&self.root, "api/files"), &[("item", item)]);
        let answer = self.client.get(&url)?.json()?;
        for file in answer.as_array().into_iter().flatten() {
            let is_image = text_at(file, "mime_type").is_some_and(|m| m.starts_with("image/"));
            let kinds: &[_] = if is_image {
                &[
                    ("file_urls.fullsize", MediaKind::Image),
                    ("file_urls.thumbnail", MediaKind::Thumbnail),
                ]
            } else {
                &[("file_urls.original", MediaKind::Document)]
            };
            for (path, kind) in kinds {
                if let Some(url) = text_at(file, path) {
                    let mut one = media(url, *kind);
                    if *kind != MediaKind::Thumbnail {
                        one.mime = text_at(file, "mime_type").filter(|_| !is_image);
                        let title = elements(file).into_iter().find(|(n, ..)| n == "title");
                        one.label = title.map(|(_, _, t)| t);
                    }
                    out.record.media.push(one);
                }
            }
        }
        Ok(())
    }

    fn convert(&self, row: &Value, names: &Names) -> Result<SourceRecord, Failure> {
        let fields = Fields::of(row);
        let id = fields.text("id").unwrap_or_default();
        let visibility = match fields.get("public") {
            Some(Value::Bool(true)) => Visibility::Public,
            Some(_) => Visibility::Hidden("private item".to_owned()),
            None => Visibility::Unknown,
        };
        let record = Record {
            id: id.clone(),
            modified: fields.text("modified"),
            ..Record::default()
        };
        let mut out = SourceRecord::new(record, visibility);
        fields.skip(&["url", "featured", "added", "owner", "element_texts"]);
        out.record.media.push(media(
            under(&self.root, &format!("items/show/{id}")),
            MediaKind::Page,
        ));
        if let Some(kind) = fields.get("item_type").and_then(|t| text_at(t, "name")) {
            out.record.types.push(Concept::label(kind));
        }
        let within = fields.get("collection").and_then(|c| text_at(c, "id"));
        out.record
            .collections
            .extend(within.and_then(|c| collection(names, &c)));
        for tag in fields.list("tags") {
            if let Some(name) = text_at(tag, "name") {
                dc::add(&mut out, "subject", Text::new(name), None);
            }
        }
        for (term, (own, text)) in dates_last(
            elements(row)
                .into_iter()
                .map(|(term, own, text)| (term, (own, text)))
                .collect(),
        ) {
            add(&mut out, &term, &own, text, None);
        }
        let files = fields.get("files").and_then(|f| f.get("count"));
        if files.and_then(Value::as_u64).is_some_and(|n| n > 0) {
            self.files(&id, &mut out)?;
        }
        if fields.get("extended_resources").is_some() {
            out.not_read("extended_resources", "added by plugins");
        }
        fields.finish(&mut out, "");
        Ok(out)
    }
}

/// The Dublin Core term (empty for the institution's own elements), the
/// element's name and the text.
fn elements(row: &Value) -> Vec<(String, String, Text)> {
    let texts = row.get("element_texts").and_then(Value::as_array);
    texts
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let name = text_at(e, "element.name")?;
            let set = text_at(e, "element_set.name")?;
            let text = e.get("text").and_then(scalar)?;
            let text = match e.get("html") {
                Some(Value::Bool(true)) => plain(&text),
                _ => text,
            };
            let term = match (set.as_str(), name.as_str()) {
                ("Dublin Core", "Alternative Title") => "alternative".to_owned(),
                // "Is Part Of" is isPartOf: the reader ignores the case.
                ("Dublin Core", name) => name.replace(' ', "").to_lowercase(),
                _ => String::new(),
            };
            Some((term, name, Text::new(text)))
        })
        .collect()
}

impl Connector for OmekaClassic {
    fn collections(&self) -> Result<Vec<Collection>, Failure> {
        let names = self.collection_names()?;
        let one = |(key, label)| Collection {
            key,
            label,
            count: None,
        };
        Ok(names.into_iter().map(one).collect())
    }

    fn read(&self, start: &Start, sink: Sink<'_>) -> Result<Cursor, Failure> {
        let names = self.collection_names()?;
        let mut pairs = Vec::new();
        pairs.extend(self.set.as_deref().map(|s| ("collection", s)));
        pairs.extend(start.since.as_deref().map(|s| ("modified_since", s)));
        let url = with_query(&under(&self.root, "api/items"), &pairs);
        Self::list().read(
            &self.client,
            &url,
            start,
            |row| Ok(vec![self.convert(row, &names)?.into()]),
            sink,
        )
    }
}
