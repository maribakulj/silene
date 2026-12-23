//! Tables: CSV, Excel and OpenDocument sheets, JSON, and XML of no known
//! format. Each gives rows of named values, for [`crate::mapping`].
//!
//! [`inspect`] chooses how to read a file and says what it chose;
//! [`read`] then does it, row by row.

mod json;
mod sheet;
mod text;
mod tree;

pub use json::row;
pub(crate) use text::{Decoded, decode_prefix, encoding_for, looks_tabular};

use crate::{FileKind, ReadError, ReadSummary};
use serde::{Deserialize, Serialize};
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    io::{BufRead, Read, Seek, SeekFrom},
    ops::ControlFlow,
    rc::Rc,
};

/// The values of one row, by column, or by path in JSON and XML.
pub type Row = Vec<(String, Vec<String>)>;

/// A row under construction, whose columns are found at once: a hostile
/// object may have a million.
#[derive(Default)]
struct Fields {
    row: Row,
    places: HashMap<String, usize>,
}

impl Fields {
    fn put(&mut self, name: &str, value: String) {
        if value.trim().is_empty() {
            return;
        }
        match self.places.get(name) {
            Some(place) => self.row[*place].1.push(value),
            None => {
                self.places.insert(name.to_owned(), self.row.len());
                self.row.push((name.to_owned(), vec![value]));
            }
        }
    }
}

/// Receives each row. `Break` stops the reading.
pub type RowSink<'a> = &'a mut dyn FnMut(Row) -> ControlFlow<()>;

const MAX_COLUMNS: usize = 4096;
/// One row, object or cell.
const MAX_ROW_BYTES: usize = 32 * 1024 * 1024;
const SAMPLE: usize = 200;
/// How far down the names of the columns are looked for.
const HEADER_WITHIN: usize = 30;

/// What the operator imposes; the rest is chosen.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub sheet: Option<String>,
    /// The row of the column names, from 0.
    pub header_row: Option<usize>,
    pub delimiter: Option<char>,
    pub encoding: Option<String>,
    /// Where the records stand in a JSON or XML document.
    pub path: Option<String>,
}

/// How a file is read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    pub kind: FileKind,
    #[serde(default)]
    pub sheet: Option<String>,
    /// All the sheets of the workbook.
    #[serde(default)]
    pub sheets: Vec<String>,
    /// The row of the column names, from 0: those above are a title. Empty
    /// lines of a text file do not count.
    #[serde(default)]
    pub header_row: usize,
    #[serde(default)]
    pub delimiter: Option<char>,
    #[serde(default)]
    pub encoding: Option<String>,
    /// "data/items" in JSON (empty for the document itself, absent for one
    /// object a line), "objets/objet" in XML.
    #[serde(default)]
    pub path: Option<String>,
    pub columns: Vec<String>,
    /// The first rows.
    #[serde(default)]
    pub sample: Vec<Row>,
}

impl Layout {
    fn new(kind: FileKind) -> Self {
        Self {
            kind,
            sheet: None,
            sheets: Vec::new(),
            header_row: 0,
            delimiter: None,
            encoding: None,
            path: None,
            columns: Vec::new(),
            sample: Vec::new(),
        }
    }
}

fn malformed(reason: impl ToString) -> ReadError {
    ReadError::Malformed {
        format: "a table",
        reason: reason.to_string(),
    }
}

/// Chooses how to read `input`, from its start, and reads its first rows.
/// A JSON, XML or text file is passed over once, in bounded memory.
pub fn inspect(
    mut input: impl Read + Seek,
    kind: FileKind,
    options: &Options,
) -> Result<Layout, ReadError> {
    input.seek(SeekFrom::Start(0))?;
    let mut layout = match kind {
        FileKind::Csv => text::inspect(&mut input, options)?,
        FileKind::Xlsx | FileKind::Xls | FileKind::Ods => {
            sheet::inspect(&mut input, kind, options)?
        }
        FileKind::Json => json::inspect(&mut input, options)?,
        FileKind::Xml => tree::inspect(&mut input, options)?,
        _ => return Err(malformed("not a kind of table")),
    };
    let mut sample = Vec::new();
    read(&mut input, &layout, &mut |row| {
        sample.push(row);
        match sample.len() < SAMPLE {
            true => ControlFlow::Continue(()),
            false => ControlFlow::Break(()),
        }
    })?;
    if layout.columns.is_empty() {
        let mut seen = HashSet::new();
        for (name, _) in sample.iter().flatten() {
            if seen.insert(name) {
                layout.columns.push(name.clone());
            }
        }
    }
    layout.sample = sample;
    Ok(layout)
}

/// Reads the rows of `input`, from its start, as `layout` says. A row without
/// any value is passed over; the summary numbers those that cannot be read.
pub fn read(
    mut input: impl Read + Seek,
    layout: &Layout,
    sink: RowSink,
) -> Result<ReadSummary, ReadError> {
    input.seek(SeekFrom::Start(0))?;
    match layout.kind {
        FileKind::Csv => text::read(input, layout, sink),
        FileKind::Xlsx | FileKind::Xls | FileKind::Ods => sheet::read(input, layout, sink),
        FileKind::Json => json::read(input, layout, sink),
        FileKind::Xml => tree::read(input, layout, sink),
        _ => Err(malformed("not a kind of table")),
    }
}

/// The row of the column names among the first ones: the first that fills
/// about as many cells as the widest, most of them different and none a bare
/// number.
fn header_among(rows: &[Vec<String>]) -> usize {
    let filled = |row: &[String]| row.iter().filter(|c| !c.trim().is_empty()).count();
    let widest = rows.iter().map(|r| filled(r)).max().unwrap_or(0);
    rows.iter()
        .take(HEADER_WITHIN)
        .position(|row| {
            let cells: Vec<&str> = row
                .iter()
                .map(|c| c.trim())
                .filter(|c| !c.is_empty())
                .collect();
            let distinct: HashSet<&&str> = cells.iter().collect();
            !cells.is_empty()
                && cells.len() * 10 >= widest * 6
                && distinct.len() * 2 >= cells.len()
                && cells.iter().all(|c| c.parse::<f64>().is_err())
        })
        .unwrap_or(0)
}

/// The names of the columns, each once, those without a name numbered.
fn columns_of(header: &[String]) -> Result<Vec<String>, ReadError> {
    if header.len() > MAX_COLUMNS {
        return Err(ReadError::TooLarge("more than 4096 columns"));
    }
    let mut taken = HashSet::new();
    let mut out = Vec::with_capacity(header.len());
    for (i, name) in header.iter().enumerate() {
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        let base = match name.is_empty() {
            true => format!("column {}", i + 1),
            false => name,
        };
        let mut unique = base.clone();
        let mut n = 2;
        while !taken.insert(unique.clone()) {
            unique = format!("{base} ({n})");
            n += 1;
        }
        out.push(unique);
    }
    Ok(out)
}

/// `None` for a row without values.
fn row_of(columns: &[String], cells: impl IntoIterator<Item = (usize, String)>) -> Option<Row> {
    let mut row = Row::new();
    for (at, value) in cells {
        if value.trim().is_empty() {
            continue;
        }
        let name = columns
            .get(at)
            .cloned()
            .unwrap_or_else(|| format!("column {}", at + 1));
        row.push((name, vec![value]));
    }
    (!row.is_empty()).then_some(row)
}

/// Stops a reader that would hand over too much between two rows: a quote or
/// a bracket never closed makes one row of a whole file.
#[derive(Clone)]
pub(crate) struct Allowance(Rc<Cell<usize>>);

impl Allowance {
    pub(crate) fn new() -> Self {
        Self(Rc::new(Cell::new(MAX_ROW_BYTES)))
    }

    pub(crate) fn renew(&self) {
        self.0.set(MAX_ROW_BYTES);
    }

    pub(crate) fn over<R>(&self, inner: R) -> Bounded<R> {
        Bounded {
            inner,
            left: self.clone(),
        }
    }
}

pub(crate) struct Bounded<R> {
    inner: R,
    left: Allowance,
}

impl<R: Read> Read for Bounded<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self.left.0.get();
        if left == 0 {
            return Err(std::io::Error::other("one row of more than 32 MB"));
        }
        let n = self.inner.read(buf)?;
        self.left.0.set(left.saturating_sub(n));
        Ok(n)
    }
}

/// Without the mark some software puts before UTF-8.
fn skip_bom(input: &mut impl BufRead) -> std::io::Result<()> {
    if input.fill_buf()?.starts_with(b"\xEF\xBB\xBF") {
        input.consume(3);
    }
    Ok(())
}
