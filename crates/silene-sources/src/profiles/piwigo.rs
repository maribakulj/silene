//! Piwigo, through its web service, as a visitor without an account: only the
//! photos of its public albums.

use super::{Access, media, root};
use crate::config::{Connection, under, with_query};
use crate::connector::{Collection, Connector, Cursor, Item, Plan, Sink, Start};
use crate::failure::{Code, Failure};
use crate::fields::{Fields, plain};
use crate::http::{Answer, Client};
use crate::json::{Api, PageStyle, Size, text_at};
use serde_json::Value;
use silene_formats::dc;
use silene_model::{
    Agent, Concept, DateSpan, EventKind, Kind, MediaKind, Note, NoteKind, Participation, Place,
    Record, Role, SourceRecord, Text, Title, Visibility,
};
use url::Url;

pub struct Piwigo {
    client: Client,
    root: Url,
    album: Option<String>,
}

/// The `result` of an answer, or the refusal it holds.
pub(crate) fn result(answer: &Answer) -> Result<Value, Failure> {
    let mut body = answer.json()?;
    match body.get("stat").and_then(Value::as_str) {
        Some("ok") => Ok(body.get_mut("result").map(Value::take).unwrap_or_default()),
        Some("fail") => {
            let code = match body.get("err").and_then(Value::as_u64) {
                Some(401 | 403) => Code::AccessDenied,
                Some(404) => Code::NotFound,
                _ => Code::ProtocolError,
            };
            Err(Failure::new(code, "Piwigo"))
        }
        _ => Err(Failure::new(Code::NotUnderstood, "not a Piwigo answer")),
    }
}

impl Piwigo {
    pub fn new(connection: &Connection, access: &Access<'_>) -> Result<Self, Failure> {
        Ok(Self {
            client: access.client(connection)?,
            root: root(
                &connection.url()?,
                &["/ws.php", "/index", "/picture", "/admin.php"],
            ),
            album: connection.options.sets.first().cloned(),
        })
    }

    fn method(&self, name: &str, pairs: &[(&str, &str)]) -> Url {
        let base = with_query(
            &under(&self.root, "ws.php"),
            &[("format", "json"), ("method", name)],
        );
        with_query(&base, pairs)
    }

    /// The list does not give the author, the tags nor the albums' names.
    fn photo(&self, id: &str) -> Result<Option<SourceRecord>, Failure> {
        let url = self.method("pwg.images.getInfo", &[("image_id", id)]);
        let answer = self.client.ask(&url)?;
        let photo = match result(&answer) {
            // Withdrawn since it was listed.
            Err(f) if f.code == Code::NotFound => return Ok(None),
            photo => photo?,
        };
        Ok(Some(convert(&photo)))
    }
}

fn convert(photo: &Value) -> SourceRecord {
    let fields = Fields::of(photo);
    let mut record = Record {
        id: fields.text("id").unwrap_or_default(),
        kind: Kind::Image,
        modified: fields.text("lastmodified").map(|d| d.replace(' ', "T")),
        ..Record::default()
    };
    // Piwigo makes a name from the file's when there is none.
    if let Some(name) = fields.text("name") {
        record.titles.push(Title {
            text: Text::new(plain(&name)),
            ..Title::default()
        });
    }
    if let Some(comment) = fields.text("comment") {
        record.notes.push(Note {
            kind: NoteKind::Description,
            text: Text::new(plain(&comment)),
            label: None,
        });
    }
    if let Some(author) = fields.text("author") {
        let taken = record.event_mut(EventKind::Capture);
        taken.participations.push(Participation {
            agent: Agent::named(author),
            role: Role::Photographer,
            ..Participation::default()
        });
    }
    // "0000-00-00" and midnight are how it writes what it does not know.
    let taken = fields.text("date_creation");
    if let Some(day) = taken.filter(|d| !d.starts_with("0000")) {
        let day = day.strip_suffix(" 00:00:00").unwrap_or(&day);
        let day = day.split(' ').next().unwrap_or(day);
        record.event_mut(EventKind::Capture).date = Some(DateSpan::parse(day));
    }
    let number = |key| fields.text(key).and_then(|v| v.parse::<f64>().ok());
    if let (Some(latitude), Some(longitude)) = (number("latitude"), number("longitude")) {
        let taken = record.event_mut(EventKind::Capture);
        taken.places.push(Place {
            coordinates: Some((latitude, longitude)),
            ..Place::default()
        });
    }
    for album in fields.list("categories") {
        let name = text_at(album, "name").map(|n| plain(&n));
        let name = name.map(Concept::label);
        let known = name
            .as_ref()
            .is_some_and(|n| record.collections.contains(n));
        record.collections.extend(name.filter(|_| !known));
    }
    if let Some(page) = fields.text("page_url") {
        record.media.push(media(page, MediaKind::Page));
    }
    if let Some(sizes) = fields.get("derivatives") {
        for (size, kind) in [
            ("xlarge", MediaKind::Image),
            ("thumb", MediaKind::Thumbnail),
        ] {
            if let Some(url) = text_at(sizes, &format!("{size}.url")) {
                let mut one = media(url, kind);
                let side = |s| {
                    text_at(sizes, &format!("{size}.{s}"))
                        .and_then(|v| v.parse().ok())
                        .filter(|n| *n > 0)
                };
                (one.width, one.height) = (side("width"), side("height"));
                record.media.push(one);
            }
        }
    }
    let mut out = SourceRecord::new(record, Visibility::Public);
    for tag in fields.list("tags") {
        if let Some(name) = text_at(tag, "name") {
            dc::add(&mut out, "subject", Text::new(name), None);
        }
    }
    // The original, its file and what visitors did with it are not offered.
    fields.skip(&[
        "file",
        "date_available",
        "hit",
        "filesize",
        "width",
        "height",
        "coi",
        "representative_ext",
        "date_metadata_update",
        "rating_score",
        "level",
        "md5sum",
        "added_by",
        "rotation",
        "element_url",
        "download_url",
        "name_raw",
        "comment_raw",
        "rates",
        "comments_paging",
        "comments_post",
        "is_favorite",
        "add_to_caddie",
    ]);
    if fields.get("comments").is_some() {
        out.not_read("comments", "written by visitors");
    }
    fields.finish(&mut out, "");
    out
}

impl Connector for Piwigo {
    fn collections(&self) -> Result<Vec<Collection>, Failure> {
        let url = self.method("pwg.categories.getList", &[("recursive", "true")]);
        let albums = result(&self.client.ask(&url)?)?;
        let one = |album: &Value| {
            Some(Collection {
                key: text_at(album, "id")?,
                label: text_at(album, "name")?,
                count: text_at(album, "total_nb_images").and_then(|n| n.parse().ok()),
            })
        };
        let albums = albums.get("categories").and_then(Value::as_array);
        Ok(albums.into_iter().flatten().filter_map(one).collect())
    }

    fn plan(&self, _: Option<&str>) -> Result<Plan, Failure> {
        Ok(Plan::Full)
    }

    fn read(&self, start: &Start, sink: Sink<'_>) -> Result<Cursor, Failure> {
        // Refusals come with an HTTP error and a body that says more.
        result(&self.client.ask(&self.method("pwg.getVersion", &[]))?)?;
        let api = Api {
            records: "result.images".to_owned(),
            id: "id".to_owned(),
            paging: PageStyle::Page {
                param: "page".to_owned(),
                first: 0,
                size: Size::new("per_page", 100),
            },
            total: Some("result.paging.total_count".to_owned()),
        };
        let mut pairs = vec![("recursive", "true"), ("order", "id")];
        pairs.extend(self.album.as_deref().map(|a| ("cat_id", a)));
        let url = self.method("pwg.categories.getImages", &pairs);
        api.read(
            &self.client,
            &url,
            start,
            |row| {
                let Some(id) = text_at(row, "id") else {
                    return Ok(Vec::new());
                };
                Ok(vec![match self.photo(&id)? {
                    Some(found) => found.into(),
                    None => Item::Gone(id),
                }])
            },
            sink,
        )?;
        // Nothing tells which photos changed.
        Ok(None)
    }
}
