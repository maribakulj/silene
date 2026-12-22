//! Workbooks: XLSX and XLS through calamine, ODS by hand, since a cell of ODS
//! may say it stands for a million others.

use super::{
    HEADER_WITHIN, Layout, MAX_COLUMNS, MAX_ROW_BYTES, Options, RowSink, SAMPLE, columns_of,
    header_among, malformed, row_of,
};
use crate::{
    FileKind, ReadError, ReadSummary,
    xml::{Doctype, Step, Walker},
};
use calamine::{Data, DataRef, ExcelDateTime, Reader, Xls, XlsOptions, Xlsx};
use std::{
    io::{BufReader, Read, Seek, SeekFrom},
    ops::ControlFlow,
    panic::{AssertUnwindSafe, catch_unwind},
};

/// What a part of a workbook may weigh once decompressed. The sheets are read
/// as a stream, the rest is kept in memory.
const MAX_SHEET_BYTES: u64 = 4 << 30;
const MAX_PART_BYTES: u64 = 256 << 20;
const MAX_PARTS: usize = 10_000;
/// Old Excel files are read whole.
const MAX_XLS_BYTES: u64 = 200 << 20;
const MAX_XLS_CELLS: usize = 10_000_000;
/// The most a LibreOffice sheet holds.
const MAX_ROWS: usize = 1 << 24;

/// Receives the filled cells of each row, with its number.
type Cells<'a> = &'a mut dyn FnMut(usize, Vec<(usize, String)>) -> ControlFlow<()>;

/// Decompresses every part once, for its true size: the one a file declares
/// may lie.
fn weigh(input: &mut (impl Read + Seek), sheet: u64, other: u64) -> Result<(), ReadError> {
    let mut archive = zip::ZipArchive::new(&mut *input).map_err(malformed)?;
    if archive.len() > MAX_PARTS {
        return Err(ReadError::TooLarge("a workbook of too many parts"));
    }
    for i in 0..archive.len() {
        let mut part = archive.by_index(i).map_err(malformed)?;
        let name = part.name().map_err(malformed)?;
        let streamed = name.contains("worksheets/") || name == "content.xml";
        drop(name);
        let most = if streamed { sheet } else { other };
        let size = std::io::copy(&mut (&mut part).take(most + 1), &mut std::io::sink())?;
        if size > most {
            return Err(ReadError::TooLarge(
                "a workbook too large once decompressed",
            ));
        }
    }
    drop(archive);
    input.seek(SeekFrom::Start(0))?;
    Ok(())
}

pub(super) fn inspect(
    input: &mut (impl Read + Seek),
    kind: FileKind,
    options: &Options,
) -> Result<Layout, ReadError> {
    let mut layout = Layout::new(kind);
    layout.sheets = sheets(input, kind)?;
    if let Some(name) = &options.sheet
        && !layout.sheets.contains(name)
    {
        return Err(malformed(format!("no sheet named {name}")));
    }
    let within = HEADER_WITHIN.max(options.header_row.map_or(0, |r| r + 1));
    // The sheet that holds the most, by its first rows.
    let mut best = (0, None);
    for name in &layout.sheets {
        if options.sheet.as_ref().is_some_and(|s| s != name) {
            continue;
        }
        let mut first: Vec<Vec<String>> = Vec::new();
        input.seek(SeekFrom::Start(0))?;
        rows(&mut *input, kind, name, &mut |at, cells| {
            if at >= within + SAMPLE {
                return ControlFlow::Break(());
            }
            first.resize(at + 1, Vec::new());
            let row = &mut first[at];
            for (column, value) in cells {
                row.resize(row.len().max(column + 1), String::new());
                row[column] = value;
            }
            ControlFlow::Continue(())
        })?;
        let filled = first
            .iter()
            .flatten()
            .filter(|c| !c.trim().is_empty())
            .count();
        if filled > best.0 || best.1.is_none() {
            best = (filled, Some((name.clone(), first)));
        }
    }
    let (name, first) = best.1.ok_or_else(|| malformed("no sheet"))?;
    layout.header_row = options.header_row.unwrap_or_else(|| header_among(&first));
    let header = first
        .get(layout.header_row)
        .ok_or_else(|| malformed("no row of column names"))?;
    layout.columns = columns_of(header)?;
    layout.sheet = Some(name);
    Ok(layout)
}

pub(super) fn read(
    input: impl Read + Seek,
    layout: &Layout,
    sink: RowSink,
) -> Result<ReadSummary, ReadError> {
    let sheet = layout.sheet.as_deref().unwrap_or_default();
    let mut summary = ReadSummary::default();
    rows(input, layout.kind, sheet, &mut |at, cells| {
        if at <= layout.header_row {
            return ControlFlow::Continue(());
        }
        match row_of(&layout.columns, cells) {
            Some(row) => {
                summary.read += 1;
                sink(row)
            }
            None => ControlFlow::Continue(()),
        }
    })?;
    Ok(summary)
}

fn sheets(input: &mut (impl Read + Seek), kind: FileKind) -> Result<Vec<String>, ReadError> {
    Ok(match kind {
        FileKind::Xls => xls(&mut *input)?.sheet_names(),
        FileKind::Ods => {
            weigh(input, MAX_SHEET_BYTES, MAX_PART_BYTES)?;
            let mut names = Vec::new();
            ods(&mut *input, None, &mut names, &mut |_, _| {
                ControlFlow::Continue(())
            })?;
            names
        }
        _ => {
            weigh(input, MAX_SHEET_BYTES, MAX_PART_BYTES)?;
            let book = guarded(|| Xlsx::new(BufReader::new(&mut *input)))?;
            book.sheet_names()
        }
    })
}

/// Runs what belongs to calamine, which may panic on a damaged file.
fn guarded<T, E: std::fmt::Display>(run: impl FnOnce() -> Result<T, E>) -> Result<T, ReadError> {
    catch_unwind(AssertUnwindSafe(run))
        .map_err(|_| malformed("a damaged workbook"))?
        .map_err(malformed)
}

fn xls<R: Read + Seek>(mut input: R) -> Result<Xls<BufReader<R>>, ReadError> {
    if input.seek(SeekFrom::End(0))? > MAX_XLS_BYTES {
        return Err(ReadError::TooLarge("an XLS file of more than 200 MB"));
    }
    input.seek(SeekFrom::Start(0))?;
    let mut options = XlsOptions::default();
    options.max_cells = MAX_XLS_CELLS;
    guarded(|| Xls::new_with_options(BufReader::new(input), options))
}

fn rows(
    mut input: impl Read + Seek,
    kind: FileKind,
    sheet: &str,
    each: Cells,
) -> Result<(), ReadError> {
    match kind {
        FileKind::Xls => {
            let mut book = xls(input)?;
            let range = guarded(|| book.worksheet_range(sheet))?;
            let (top, left) = range.start().unwrap_or_default();
            for (i, row) in range.rows().enumerate() {
                let cells = row.iter().enumerate().filter_map(|(c, value)| {
                    let text = match value {
                        Data::DateTime(d) => date(d),
                        Data::Empty | Data::Error(_) => return None,
                        value => number(&value.to_string()),
                    };
                    Some((c + left as usize, text))
                });
                if each(i + top as usize, cells.collect()).is_break() {
                    break;
                }
            }
            Ok(())
        }
        FileKind::Ods => {
            weigh(&mut input, MAX_SHEET_BYTES, MAX_PART_BYTES)?;
            ods(input, Some(sheet), &mut Vec::new(), each)
        }
        _ => {
            weigh(&mut input, MAX_SHEET_BYTES, MAX_PART_BYTES)?;
            let mut book = guarded(|| Xlsx::new(BufReader::new(input)))?;
            let mut reader = guarded(|| book.worksheet_cells_reader(sheet))?;
            let mut row: (usize, Vec<(usize, String)>) = (0, Vec::new());
            let mut size = 0;
            while let Some(cell) = guarded(|| reader.next_cell())? {
                let (at, column) = cell.get_position();
                let (at, column) = (at as usize, column as usize);
                if at != row.0 {
                    let cells = std::mem::take(&mut row.1);
                    if !cells.is_empty() && each(row.0, cells).is_break() {
                        return Ok(());
                    }
                    (row.0, size) = (at, 0);
                }
                let text = match cell.get_value() {
                    DataRef::Empty | DataRef::Error(_) => continue,
                    DataRef::DateTime(d) => date(d),
                    DataRef::String(s) => s.clone(),
                    DataRef::SharedString(s) => (*s).to_owned(),
                    DataRef::Int(n) => n.to_string(),
                    DataRef::Float(n) => number(&n.to_string()),
                    DataRef::Bool(b) => b.to_string(),
                    DataRef::DateTimeIso(s) | DataRef::DurationIso(s) => s.clone(),
                };
                size += text.len();
                if column >= MAX_COLUMNS {
                    if text.trim().is_empty() {
                        continue;
                    }
                    return Err(ReadError::TooLarge("more than 4096 columns"));
                }
                if size > MAX_ROW_BYTES || row.1.len() > MAX_COLUMNS {
                    return Err(ReadError::TooLarge("one row of more than 32 MB"));
                }
                row.1.push((column, text));
            }
            if !row.1.is_empty() {
                let _ = each(row.0, row.1);
            }
            Ok(())
        }
    }
}

/// "1885.0" is 1885.
fn number(text: &str) -> String {
    text.strip_suffix(".0").unwrap_or(text).to_owned()
}

fn date(d: &ExcelDateTime) -> String {
    if d.is_duration() {
        return number(&d.as_f64().to_string());
    }
    let (year, month, day, hour, minute, second, _) = d.to_ymd_hms_milli();
    match (hour, minute, second) {
        (0, 0, 0) => format!("{year:04}-{month:02}-{day:02}"),
        _ => format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}"),
    }
}

/// Walks the sheets of an ODS file: gives their names, and the rows of
/// `wanted`. Repeated cells and rows count, and are given once if empty.
fn ods(
    input: impl Read + Seek,
    wanted: Option<&str>,
    names: &mut Vec<String>,
    each: Cells,
) -> Result<(), ReadError> {
    let mut archive = zip::ZipArchive::new(input).map_err(malformed)?;
    let content = archive.by_name("content.xml").map_err(malformed)?;
    let mut walker = Walker::new(BufReader::new(content), Doctype::Refuse);
    let mut path: Vec<String> = Vec::new();
    let (mut inside, mut at, mut column, mut size) = (false, 0_usize, 0_usize, 0_usize);
    let mut cells: Vec<(usize, String)> = Vec::new();
    let mut row_times = 1;
    // The cell being read: how often it stands, its typed value, its text.
    let mut cell: Option<(usize, Option<String>, String)> = None;
    let mut hidden = 0;
    while let Some(step) = walker.step()? {
        match step {
            Step::Open(e) => {
                let times = |name: &str| {
                    let n = e.attr(name).and_then(|n| n.parse::<usize>().ok());
                    n.unwrap_or(1).max(1)
                };
                match e.name.as_str() {
                    "table" => {
                        let name = e.attr("name").unwrap_or_default().to_owned();
                        inside = wanted == Some(name.as_str());
                        names.push(name);
                        at = 0;
                    }
                    "table-row" => {
                        row_times = times("number-rows-repeated");
                        (column, size) = (0, 0);
                    }
                    "table-cell" | "covered-table-cell" if inside => {
                        let typed = match e.attr("value-type") {
                            Some("float" | "currency" | "percentage") => e.attr("value"),
                            Some("date") => e.attr("date-value"),
                            _ => None,
                        };
                        let typed = typed.map(|v| number(v.trim_end_matches("T00:00:00")));
                        cell = Some((times("number-columns-repeated"), typed, String::new()));
                    }
                    "annotation" => hidden += 1,
                    "p" => {
                        if let Some((_, _, text)) = &mut cell
                            && !text.is_empty()
                        {
                            text.push('\n');
                        }
                    }
                    "s" => {
                        if let Some((_, _, text)) = &mut cell {
                            text.push(' ');
                        }
                    }
                    _ => {}
                }
                path.push(e.name);
            }
            Step::Text(t) => {
                // Between paragraphs there is only layout.
                if let Some((_, _, text)) = &mut cell
                    && hidden == 0
                    && path.last().is_some_and(|n| !n.ends_with("cell"))
                {
                    text.push_str(&t);
                    size += t.len();
                }
            }
            Step::Close => match path.pop().as_deref() {
                Some("annotation") => hidden -= 1,
                Some("table") => inside = false,
                Some("table-cell" | "covered-table-cell") => {
                    let Some((times, typed, text)) = cell.take() else {
                        continue;
                    };
                    let value = typed.unwrap_or(text);
                    if value.trim().is_empty() {
                        column = column.saturating_add(times);
                        continue;
                    }
                    size = size.saturating_add(value.len().saturating_mul(times));
                    if column.saturating_add(times) > MAX_COLUMNS || size > MAX_ROW_BYTES {
                        return Err(ReadError::TooLarge("a row too long"));
                    }
                    for _ in 0..times {
                        cells.push((column, value.clone()));
                        column += 1;
                    }
                }
                Some("table-row") if inside => {
                    let cells = std::mem::take(&mut cells);
                    if !cells.is_empty() {
                        if at.saturating_add(row_times) > MAX_ROWS {
                            return Err(ReadError::TooLarge("a sheet of too many rows"));
                        }
                        // The same row, that many times.
                        for i in 0..row_times {
                            if each(at + i, cells.clone()).is_break() {
                                return Ok(());
                            }
                        }
                    }
                    at = at.saturating_add(row_times);
                }
                _ => {}
            },
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    #[test]
    fn weighs_what_comes_out_not_what_is_declared() {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let deflated = zip::write::SimpleFileOptions::default();
        zip.start_file("xl/sharedStrings.xml", deflated).unwrap();
        zip.write_all(&vec![b' '; 1_000_000]).unwrap();
        let bytes = zip.finish().unwrap().into_inner();
        assert!(bytes.len() < 10_000);
        assert!(weigh(&mut Cursor::new(&bytes), 10, 1_000_000).is_ok());
        let refused = weigh(&mut Cursor::new(&bytes), u64::MAX - 1, 999_999);
        assert!(
            matches!(refused, Err(ReadError::TooLarge(_))),
            "{refused:?}"
        );
        // The same, its declared sizes made small.
        let mut lying = bytes.clone();
        let size = 1_000_000_u32.to_le_bytes();
        for at in 0..lying.len() - 4 {
            if lying[at..at + 4] == size {
                lying[at..at + 4].copy_from_slice(&[1, 0, 0, 0]);
            }
        }
        assert!(weigh(&mut Cursor::new(&lying), 10, 999_999).is_err());
    }

    #[test]
    fn a_blank_cell_far_to_the_right_makes_no_wide_row() {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let plain = zip::write::SimpleFileOptions::default();
        let main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
        let links = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        let package = "http://schemas.openxmlformats.org/package/2006/relationships";
        for (name, text) in [
            (
                "_rels/.rels",
                format!(
                    "<Relationships xmlns=\"{package}\"><Relationship Id=\"r1\" \
                     Type=\"{links}/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>"
                ),
            ),
            (
                "xl/workbook.xml",
                format!(
                    "<workbook xmlns=\"{main}\" xmlns:r=\"{links}\"><sheets>\
                     <sheet name=\"A\" sheetId=\"1\" r:id=\"r1\"/></sheets></workbook>"
                ),
            ),
            (
                "xl/_rels/workbook.xml.rels",
                format!(
                    "<Relationships xmlns=\"{package}\"><Relationship Id=\"r1\" \
                     Type=\"{links}/worksheet\" Target=\"worksheets/sheet1.xml\"/></Relationships>"
                ),
            ),
            (
                "xl/worksheets/sheet1.xml",
                format!(
                    "<worksheet xmlns=\"{main}\"><sheetData><row r=\"1\">\
                     <c r=\"A1\" t=\"str\"><v>Title</v></c>\
                     <c r=\"XFD1\" t=\"str\"><v> </v></c></row></sheetData></worksheet>"
                ),
            ),
        ] {
            zip.start_file(name, plain).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        let bytes = zip.finish().unwrap().into_inner();
        let mut widest = 0;
        rows(Cursor::new(bytes), FileKind::Xlsx, "A", &mut |_, cells| {
            widest = cells.iter().map(|c| c.0 + 1).max().unwrap_or(0);
            ControlFlow::Continue(())
        })
        .unwrap();
        assert_eq!(widest, 1);
    }
}
