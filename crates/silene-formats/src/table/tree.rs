//! XML of no known format: the element that repeats is a row.

use super::{Layout, MAX_COLUMNS, Options, Row, RowSink, malformed};
use crate::{
    FileKind, ReadError, ReadSummary,
    xml::{Builder, Doctype, Element, Step, Walker},
};
use std::{
    collections::HashMap,
    io::{BufReader, Read, Seek},
};

const MAX_PATHS: usize = 10_000;

pub(super) fn inspect(
    input: &mut (impl Read + Seek),
    options: &Options,
) -> Result<Layout, ReadError> {
    let mut layout = Layout {
        path: options.path.clone(),
        ..Layout::new(FileKind::Xml)
    };
    if layout.path.is_some() {
        return Ok(layout);
    }
    // For each path: how often it stands, and whether it holds elements.
    let mut seen: HashMap<String, (usize, bool)> = HashMap::new();
    let mut open: Vec<String> = Vec::new();
    let mut walker = Walker::new(BufReader::new(input), Doctype::Skip);
    while let Some(step) = walker.step()? {
        match step {
            Step::Open(e) => {
                let path = match open.last() {
                    Some(above) => format!("{above}/{}", e.name),
                    None => e.name,
                };
                if let Some((_, holds)) = open.last().and_then(|above| seen.get_mut(above)) {
                    *holds = true;
                }
                if seen.len() < MAX_PATHS || seen.contains_key(&path) {
                    let (times, holds) = seen.entry(path.clone()).or_default();
                    *times += 1;
                    *holds |= !e.attrs.is_empty();
                }
                open.push(path);
            }
            Step::Close => {
                open.pop();
            }
            Step::Text(_) => {}
        }
    }
    let depth = |path: &str| path.matches('/').count();
    let mut rows: Vec<(String, usize)> = seen
        .into_iter()
        .filter(|(path, (_, holds))| *holds && depth(path) > 0)
        .map(|(path, (times, _))| (path, times))
        .collect();
    // The nearest to the top that repeats; if none does, the first there is.
    rows.sort_by_key(|(path, times)| (*times < 2, depth(path), usize::MAX - times));
    let (path, _) = rows
        .into_iter()
        .next()
        .ok_or_else(|| malformed("no element that holds a record"))?;
    layout.path = Some(path);
    Ok(layout)
}

pub(super) fn read(
    input: impl Read,
    layout: &Layout,
    sink: RowSink,
) -> Result<ReadSummary, ReadError> {
    let wanted = layout.path.as_deref().unwrap_or_default();
    let mut summary = ReadSummary::default();
    let mut walker = Walker::new(BufReader::new(input), Doctype::Skip);
    let mut builder = Builder::default();
    let mut open: Vec<String> = Vec::new();
    let mut position = 0;
    while let Some(step) = walker.step()? {
        if !builder.is_empty() {
            if let Some(done) = builder.push(step)? {
                position += 1;
                let mut row = Row::new();
                flatten("", &done, &mut row);
                if row.len() > MAX_COLUMNS {
                    let reason = "more than 4096 fields".to_owned();
                    summary.failed.push((position, reason));
                } else if !row.is_empty() {
                    summary.read += 1;
                    if sink(row).is_break() {
                        break;
                    }
                }
            }
            continue;
        }
        match step {
            Step::Open(e) => {
                let path = match open.last() {
                    Some(above) => format!("{above}/{}", e.name),
                    None => e.name.clone(),
                };
                if path == wanted {
                    builder.push(Step::Open(e))?;
                } else {
                    open.push(path);
                }
            }
            Step::Close => {
                open.pop();
            }
            Step::Text(_) => {}
        }
    }
    Ok(summary)
}

/// "titre", "auteur/nom", "auteur/@id".
fn flatten(path: &str, e: &Element, row: &mut Row) {
    let mut put = |name: String, value: String| {
        if value.trim().is_empty() {
            return;
        }
        match row.iter_mut().find(|(n, _)| *n == name) {
            Some((_, values)) => values.push(value),
            None => row.push((name, vec![value])),
        }
    };
    let under = |name: &str| match path.is_empty() {
        true => name.to_owned(),
        false => format!("{path}/{name}"),
    };
    for a in &e.attrs {
        put(under(&format!("@{}", a.name)), a.value.clone());
    }
    if e.elements().next().is_none() {
        put(
            if path.is_empty() {
                e.name.clone()
            } else {
                path.to_owned()
            },
            e.text(),
        );
        return;
    }
    for child in e.elements() {
        flatten(&under(&child.name), child, row);
    }
}
