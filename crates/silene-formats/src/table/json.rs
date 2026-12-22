//! JSON: an array of objects, wherever it stands, or one object a line.

use super::{Allowance, Layout, MAX_COLUMNS, Options, Row, RowSink, malformed, skip_bom, text};
use crate::{FileKind, ReadError, ReadSummary};
use serde::de::{DeserializeSeed, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_json::Value;
use std::{
    collections::HashMap,
    fmt,
    io::{BufReader, Read, Seek},
    ops::ControlFlow,
};

const MAX_PATHS: usize = 10_000;

fn failed(e: serde_json::Error) -> ReadError {
    match e.is_io() {
        true => ReadError::Io(e.into()),
        false => malformed(e),
    }
}

pub(super) fn inspect(
    input: &mut (impl Read + Seek),
    options: &Options,
) -> Result<Layout, ReadError> {
    let encoding = text::encoding_for(input, options)?;
    let mut layout = Layout {
        encoding: Some(encoding.name().to_owned()),
        path: options.path.clone(),
        ..Layout::new(FileKind::Json)
    };
    if layout.path.is_some() {
        return Ok(layout);
    }
    let allowance = Allowance::new();
    let mut input = BufReader::new(allowance.over(text::Decoded::new(input, encoding)));
    skip_bom(&mut input)?;
    let mut census = Census {
        counts: HashMap::new(),
        allowance: &allowance,
    };
    let mut documents = serde_json::Deserializer::from_reader(input);
    Walk {
        path: String::new(),
        census: &mut census,
    }
    .deserialize(&mut documents)
    .map_err(failed)?;
    // More than one document: one object a line.
    let mut more = documents.into_iter::<IgnoredAny>();
    if more.next().is_none_or(|next| next.is_err()) {
        let found = census.counts.into_iter().max_by(|(a, n), (b, m)| {
            // The most objects, and the nearest to the top among equals.
            n.cmp(m).then(b.len().cmp(&a.len())).then(b.cmp(a))
        });
        layout.path = found.map(|(path, _)| path);
    }
    Ok(layout)
}

/// How many objects stand in each array that is not within another.
struct Census<'a> {
    counts: HashMap<String, usize>,
    allowance: &'a Allowance,
}

struct Walk<'a, 'b> {
    path: String,
    census: &'a mut Census<'b>,
}

impl<'de> DeserializeSeed<'de> for Walk<'_, '_> {
    type Value = ();
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        d.deserialize_any(self)
    }
}

/// Whether a value is an object, its content passed over.
struct IsObject;

impl<'de> DeserializeSeed<'de> for IsObject {
    type Value = bool;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<bool, D::Error> {
        d.deserialize_any(self)
    }
}

macro_rules! scalars {
    ($value:expr) => {
        fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
            Ok($value)
        }
        fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
            Ok($value)
        }
        fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
            Ok($value)
        }
        fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
            Ok($value)
        }
        fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
            Ok($value)
        }
        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok($value)
        }
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("JSON")
        }
    };
}

impl<'de> Visitor<'de> for IsObject {
    type Value = bool;
    scalars!(false);

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<bool, A::Error> {
        while items.next_element::<IgnoredAny>()?.is_some() {}
        Ok(false)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut entries: A) -> Result<bool, A::Error> {
        while entries.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
        Ok(true)
    }
}

impl<'de> Visitor<'de> for Walk<'_, '_> {
    type Value = ();
    scalars!(());

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<(), A::Error> {
        let mut objects = 0;
        while let Some(is_object) = items.next_element_seed(IsObject)? {
            objects += usize::from(is_object);
            self.census.allowance.renew();
        }
        if objects > 0 && self.census.counts.len() < MAX_PATHS {
            *self.census.counts.entry(self.path).or_default() += objects;
        }
        Ok(())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut entries: A) -> Result<(), A::Error> {
        while let Some(key) = entries.next_key::<String>()? {
            let path = match self.path.is_empty() {
                true => key,
                false => format!("{}/{key}", self.path),
            };
            entries.next_value_seed(Walk {
                path,
                census: &mut *self.census,
            })?;
        }
        Ok(())
    }
}

pub(super) fn read(
    input: impl Read,
    layout: &Layout,
    sink: RowSink,
) -> Result<ReadSummary, ReadError> {
    let label = layout.encoding.as_deref().unwrap_or("UTF-8");
    let encoding = encoding_rs::Encoding::for_label(label.as_bytes())
        .ok_or_else(|| malformed(format!("unknown encoding {label}")))?;
    let allowance = Allowance::new();
    let mut input = BufReader::new(allowance.over(text::Decoded::new(input, encoding)));
    skip_bom(&mut input)?;
    let mut give = Give {
        summary: ReadSummary::default(),
        position: 0,
        sink,
        allowance: &allowance,
        flow: ControlFlow::Continue(()),
    };
    let mut documents = serde_json::Deserializer::from_reader(input);
    let Some(path) = &layout.path else {
        for value in documents.into_iter::<Value>() {
            if give.value(value.map_err(failed)?).is_break() {
                break;
            }
        }
        return Ok(give.summary);
    };
    let path: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let reached = Descend {
        path: &path,
        give: &mut give,
    }
    .deserialize(&mut documents);
    match (reached, give.flow) {
        // Stopping in the middle of a document leaves it unfinished.
        (Ok(()), _) | (Err(_), ControlFlow::Break(())) => Ok(give.summary),
        (Err(e), _) => Err(failed(e)),
    }
}

struct Give<'a, 'b> {
    summary: ReadSummary,
    position: usize,
    sink: RowSink<'b>,
    allowance: &'a Allowance,
    flow: ControlFlow<()>,
}

impl Give<'_, '_> {
    fn value(&mut self, value: Value) -> ControlFlow<()> {
        self.allowance.renew();
        self.position += 1;
        if !value.is_object() {
            let reason = "not an object".to_owned();
            self.summary.failed.push((self.position, reason));
            return ControlFlow::Continue(());
        }
        let row = row(&value);
        if row.len() > MAX_COLUMNS {
            let reason = "more than 4096 fields".to_owned();
            self.summary.failed.push((self.position, reason));
        } else if !row.is_empty() {
            self.summary.read += 1;
            self.flow = (self.sink)(row);
        }
        self.flow
    }
}

/// The row of a JSON object: "a/b" for a field within a field, the items of a
/// list under one name.
pub fn row(value: &Value) -> Row {
    let mut row = Row::new();
    flatten("", value, &mut row);
    row
}

fn flatten(path: &str, value: &Value, row: &mut Row) {
    let text = match value {
        Value::Null => return,
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        Value::Array(items) => {
            for item in items {
                flatten(path, item, row);
            }
            return;
        }
        Value::Object(fields) => {
            for (key, value) in fields {
                match path.is_empty() {
                    true => flatten(key, value, row),
                    false => flatten(&format!("{path}/{key}"), value, row),
                }
            }
            return;
        }
    };
    if text.trim().is_empty() {
        return;
    }
    match row.iter_mut().find(|(name, _)| name == path) {
        Some((_, values)) => values.push(text),
        None => row.push((path.to_owned(), vec![text])),
    }
}

/// Goes down to the array at `path` and gives its items.
struct Descend<'a, 'b, 'c> {
    path: &'a [&'a str],
    give: &'a mut Give<'b, 'c>,
}

impl<'de> DeserializeSeed<'de> for Descend<'_, '_, '_> {
    type Value = ();
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        d.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Descend<'_, '_, '_> {
    type Value = ();
    scalars!(());

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<(), A::Error> {
        if !self.path.is_empty() {
            while items.next_element::<IgnoredAny>()?.is_some() {}
            return Ok(());
        }
        while let Some(item) = items.next_element::<Value>()? {
            if self.give.value(item).is_break() {
                return Err(serde::de::Error::custom("stopped"));
            }
        }
        Ok(())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut entries: A) -> Result<(), A::Error> {
        while let Some(key) = entries.next_key::<String>()? {
            match self.path.split_first() {
                Some((next, rest)) if *next == key => entries.next_value_seed(Descend {
                    path: rest,
                    give: &mut *self.give,
                })?,
                _ => {
                    entries.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(())
    }
}
