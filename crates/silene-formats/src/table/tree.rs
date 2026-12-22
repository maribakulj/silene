//! XML of no known format: the element that repeats is a row.

use super::{Fields, Layout, MAX_COLUMNS, Options, RowSink, malformed};
use crate::{
    FileKind, ReadError, ReadSummary,
    xml::{Builder, Doctype, Element, Node, Step, Walker},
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
                let mut fields = Fields::default();
                flatten("", &done, &mut fields);
                let row = fields.row;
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
fn flatten(path: &str, e: &Element, row: &mut Fields) {
    let under = |name: &str| match path.is_empty() {
        true => name.to_owned(),
        false => format!("{path}/{name}"),
    };
    for a in &e.attrs {
        row.put(&under(&format!("@{}", a.name)), a.value.clone());
    }
    let own = if path.is_empty() { &e.name } else { path };
    let texts = e.children.iter().filter_map(|n| match n {
        Node::Text(t) => Some(t.trim()).filter(|t| !t.is_empty()),
        Node::Element(_) => None,
    });
    let texts: Vec<&str> = texts.collect();
    // Words on both sides of an element: it is a part of their sentence.
    if e.elements().next().is_none() || texts.len() > 1 {
        row.put(own, e.text());
        return;
    }
    if let [text] = texts[..] {
        row.put(own, text.to_owned());
    }
    for child in e.elements() {
        flatten(&under(&child.name), child, row);
    }
}
