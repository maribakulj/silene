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
    cell::Cell,
    io::{BufReader, Read, Seek, SeekFrom},
    ops::ControlFlow,
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
};

/// What one reading of a workbook may cost in all, however many sheets it has
/// and however often they are the same one: its parts once decompressed, the
/// text of its cells, and its cells, empty or not. Excel's longest sheet, of
/// forty columns, fits.
const MAX_BOOK_BYTES: u64 = 2 << 30;
const MAX_BOOK_CELLS: u64 = 50_000_000;
const TOO_LARGE: &str = "a workbook of more than 2 GB or 50 million cells";
/// The parts that are not sheets are kept in memory.
const MAX_PART_BYTES: u64 = 256 << 20;
const MAX_PARTS: usize = 10_000;
/// How much of a cell is kept while looking for the names of the columns.
const MAX_NAME: usize = 1000;
/// Old Excel files are read whole.
const MAX_XLS_BYTES: u64 = 200 << 20;
const MAX_XLS_CELLS: usize = 10_000_000;
/// The most a LibreOffice sheet holds.
const MAX_ROWS: usize = 1 << 24;

/// Receives the filled cells of each row, with its sheet and its number.
/// `Break` leaves the sheet.
type Cells<'a> = &'a mut dyn FnMut(&str, usize, Vec<(usize, String)>) -> ControlFlow<()>;

/// The bytes and cells that a reading may still cost.
#[derive(Clone)]
struct Purse(Rc<Cell<Option<(u64, u64)>>>);

impl Purse {
    fn new(bytes: u64, cells: u64) -> Self {
        Self(Rc::new(Cell::new(Some((bytes, cells)))))
    }

    /// Fails for good once there is not enough left.
    fn pay(&self, bytes: u64, cells: u64) -> Result<(), ReadError> {
        let left = self.0.get();
        self.0
            .set(left.and_then(|(b, c)| Some((b.checked_sub(bytes)?, c.checked_sub(cells)?))));
        self.check()
    }

    fn check(&self) -> Result<(), ReadError> {
        let left = self.0.get().map(|_| ());
        left.ok_or(ReadError::TooLarge(TOO_LARGE))
    }
}

/// Where a part lies in the file, and its true size.
struct Part {
    from: u64,
    to: u64,
    size: u64,
}

/// Decompresses every part once, for its true size: the one a file declares
/// may lie.
fn weigh(
    input: &mut (impl Read + Seek),
    whole: u64,
    unstreamed: u64,
) -> Result<Vec<Part>, ReadError> {
    let mut archive = zip::ZipArchive::new(&mut *input).map_err(malformed)?;
    if archive.len() > MAX_PARTS {
        return Err(ReadError::TooLarge("a workbook of too many parts"));
    }
    let mut left = whole;
    let mut parts = Vec::with_capacity(archive.len());
    for i in 0..archive.len() {
        let mut part = archive.by_index(i).map_err(malformed)?;
        let name = part.name().map_err(malformed)?;
        let streamed = name.contains("worksheets/") || name == "content.xml";
        drop(name);
        let most = if streamed { left } else { left.min(unstreamed) };
        let size = std::io::copy(&mut (&mut part).take(most + 1), &mut std::io::sink())?;
        if size > most {
            return Err(ReadError::TooLarge(TOO_LARGE));
        }
        left -= size;
        let from = part.data_start().unwrap_or_default();
        parts.push(Part {
            from,
            to: from.saturating_add(part.compressed_size()),
            size,
        });
    }
    drop(archive);
    input.seek(SeekFrom::Start(0))?;
    Ok(parts)
}

/// Pays for what each read of the file gives once decompressed: a workbook
/// may name one part as a thousand sheets.
struct Metered<R> {
    inner: R,
    at: u64,
    parts: Vec<Part>,
    purse: Purse,
}

impl<R: Read> Read for Metered<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)? as u64;
        let end = self.at + n;
        let cost = self.parts.iter().map(|p| {
            let here = end.min(p.to).saturating_sub(self.at.max(p.from));
            let part = u128::from(here) * u128::from(p.size) / u128::from((p.to - p.from).max(1));
            u64::try_from(part).unwrap_or(u64::MAX)
        });
        let cost = cost.fold(0, u64::saturating_add);
        self.at = end;
        self.purse.pay(cost, 0).map_err(std::io::Error::other)?;
        Ok(n as usize)
    }
}

impl<R: Seek> Seek for Metered<R> {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.at = self.inner.seek(to)?;
        Ok(self.at)
    }
}

/// A workbook opened once for all its sheets.
struct Book<R: Read + Seek> {
    inner: Inner<R>,
    /// In their order. Those of an ODS file are known once it is walked.
    sheets: Vec<String>,
    purse: Purse,
}

enum Inner<R: Read + Seek> {
    Xls(Box<Xls<BufReader<R>>>),
    Xlsx(Box<Xlsx<Metered<BufReader<R>>>>),
    Ods(Metered<BufReader<R>>),
}

impl<R: Read + Seek> Book<R> {
    fn open(mut input: R, kind: FileKind, bytes: u64, cells: u64) -> Result<Self, ReadError> {
        let purse = Purse::new(bytes, cells);
        input.seek(SeekFrom::Start(0))?;
        if kind == FileKind::Xls {
            let book = xls(input)?;
            return Ok(Self {
                sheets: book.sheet_names(),
                inner: Inner::Xls(Box::new(book)),
                purse,
            });
        }
        let parts = weigh(&mut input, bytes, MAX_PART_BYTES)?;
        // Buffered below, so that a read never pays for the part that follows.
        let input = Metered {
            inner: BufReader::new(input),
            at: 0,
            parts,
            purse: purse.clone(),
        };
        let (sheets, inner) = match kind {
            FileKind::Ods => (Vec::new(), Inner::Ods(input)),
            _ => {
                let book = guarded(|| Xlsx::new(input));
                purse.check()?;
                let book = book?;
                (book.sheet_names(), Inner::Xlsx(Box::new(book)))
            }
        };
        Ok(Self {
            inner,
            sheets,
            purse,
        })
    }

    /// The rows of the sheet `wanted`, or of all.
    fn rows(&mut self, wanted: Option<&str>, each: Cells) -> Result<(), ReadError> {
        let purse = self.purse.clone();
        let mut each = |sheet: &str, at: usize, cells: Vec<(usize, String)>| {
            let bytes = cells.iter().map(|(_, text)| text.len() as u64).sum();
            match purse.pay(bytes, cells.len() as u64) {
                Ok(()) => each(sheet, at, cells),
                Err(_) => ControlFlow::Break(()),
            }
        };
        let asked = |name: &&String| wanted.is_none_or(|w| w == name.as_str());
        let done = match &mut self.inner {
            Inner::Ods(input) => {
                self.sheets.clear();
                ods(input, wanted, &mut self.sheets, &mut each)
            }
            Inner::Xls(book) => (self.sheets.iter().filter(asked))
                .try_for_each(|name| xls_rows(book, name, &mut each)),
            Inner::Xlsx(book) => (self.sheets.iter().filter(asked))
                .try_for_each(|name| xlsx_rows(book, name, &self.purse, &mut each)),
        };
        // First: past it, what the file gives is cut short, and looks damaged.
        self.purse.check()?;
        done
    }
}

/// The first rows of a sheet.
#[derive(Default)]
struct Head {
    sheet: String,
    rows: Vec<Vec<String>>,
    filled: usize,
}

impl Head {
    /// The one that fills more cells; `before` if they are equal.
    fn or(self, before: Self) -> Self {
        match self.filled > before.filled {
            true => self,
            false => before,
        }
    }
}

pub(super) fn inspect(
    input: &mut (impl Read + Seek),
    kind: FileKind,
    options: &Options,
) -> Result<Layout, ReadError> {
    let mut layout = Layout::new(kind);
    let mut book = Book::open(input, kind, MAX_BOOK_BYTES, MAX_BOOK_CELLS)?;
    let within = HEADER_WITHIN.max(options.header_row.map_or(0, |r| r + 1));
    // The first rows of the sheet at hand, and of the one that fills the most
    // cells so far.
    let mut head = Head::default();
    let mut best = Head::default();
    book.rows(None, &mut |sheet, at, cells| {
        if options.sheet.as_ref().is_some_and(|s| s != sheet) || at >= within + SAMPLE {
            return ControlFlow::Break(());
        }
        if head.sheet != sheet {
            best = std::mem::take(&mut head).or(std::mem::take(&mut best));
            head.sheet = sheet.to_owned();
        }
        head.rows.resize(head.rows.len().max(at + 1), Vec::new());
        let row = &mut head.rows[at];
        for (column, value) in cells {
            row.resize(row.len().max(column + 1), String::new());
            head.filled += usize::from(!value.trim().is_empty());
            row[column] = value.chars().take(MAX_NAME).collect();
        }
        ControlFlow::Continue(())
    })?;
    let best = head.or(best);
    layout.sheets = book.sheets;
    if let Some(name) = &options.sheet
        && !layout.sheets.contains(name)
    {
        return Err(malformed(format!("no sheet named {name}")));
    }
    layout.header_row = options
        .header_row
        .unwrap_or_else(|| header_among(&best.rows));
    let header = best
        .rows
        .get(layout.header_row)
        .ok_or_else(|| malformed("no row of column names"))?;
    layout.columns = columns_of(header)?;
    layout.sheet = Some(best.sheet);
    Ok(layout)
}

pub(super) fn read(
    input: impl Read + Seek,
    layout: &Layout,
    sink: RowSink,
) -> Result<ReadSummary, ReadError> {
    let sheet = layout.sheet.as_deref().unwrap_or_default();
    let mut summary = ReadSummary::default();
    let mut book = Book::open(input, layout.kind, MAX_BOOK_BYTES, MAX_BOOK_CELLS)?;
    book.rows(Some(sheet), &mut |_, at, cells| {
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

fn xls_rows<R: Read + Seek>(book: &mut Xls<R>, sheet: &str, each: Cells) -> Result<(), ReadError> {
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
        if each(sheet, i + top as usize, cells.collect()).is_break() {
            break;
        }
    }
    Ok(())
}

fn xlsx_rows<R: Read + Seek>(
    book: &mut Xlsx<R>,
    sheet: &str,
    purse: &Purse,
    each: Cells,
) -> Result<(), ReadError> {
    let mut reader = guarded(|| book.worksheet_cells_reader(sheet))?;
    let mut row: (usize, Vec<(usize, String)>) = (0, Vec::new());
    let mut size = 0;
    while let Some(cell) = guarded(|| reader.next_cell())? {
        let (at, column) = cell.get_position();
        let (at, column) = (at as usize, column as usize);
        if at != row.0 {
            let cells = std::mem::take(&mut row.1);
            if !cells.is_empty() && each(sheet, row.0, cells).is_break() {
                return Ok(());
            }
            (row.0, size) = (at, 0);
        }
        let text = match cell.get_value() {
            DataRef::Empty | DataRef::Error(_) => {
                purse.pay(0, 1)?;
                continue;
            }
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
                purse.pay(0, 1)?;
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
        let _ = each(sheet, row.0, row.1);
    }
    Ok(())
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

/// Walks an ODS file once: gives the names of its sheets, and the rows of
/// `wanted`, or of all. Repeated cells and rows count, and are given once if
/// empty.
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
                        inside = wanted.is_none_or(|w| w == name);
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
                        let sheet = names.last().map_or("", String::as_str);
                        let more =
                            (0..row_times).try_for_each(|i| each(sheet, at + i, cells.clone()));
                        if more.is_break() {
                            if wanted.is_some() {
                                return Ok(());
                            }
                            inside = false;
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

    fn zipped(parts: &[(&str, String)]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        for (name, content) in parts {
            zip.start_file(*name, options).unwrap();
            zip.write_all(content.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    /// A workbook of these sheets, by the number of the part that holds each.
    fn xlsx(sheets: &[usize], parts: &[String], strings: &str) -> Vec<u8> {
        let (mut names, mut links) = (String::new(), String::new());
        for (i, part) in sheets.iter().enumerate() {
            names += &format!("<sheet name='S{i}' sheetId='{0}' r:id='r{0}'/>", i + 1);
            links += &format!(
                "<Relationship Id='r{}' Type='worksheet' Target='worksheets/{part}.xml'/>",
                i + 1
            );
        }
        let mut all = vec![
            ("_rels/.rels", "<Relationships><Relationship Id='a' Type='http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument' Target='xl/workbook.xml'/></Relationships>".to_owned()),
            (
                "xl/workbook.xml",
                format!(
                    "<workbook xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'><sheets>{names}</sheets></workbook>"
                ),
            ),
            (
                "xl/_rels/workbook.xml.rels",
                format!("<Relationships>{links}</Relationships>"),
            ),
            ("xl/sharedStrings.xml", format!("<sst>{strings}</sst>")),
        ];
        let paths: Vec<_> = (0..parts.len())
            .map(|i| format!("xl/worksheets/{i}.xml"))
            .collect();
        for (path, rows) in paths.iter().zip(parts) {
            let sheet = format!("<worksheet><sheetData>{rows}</sheetData></worksheet>");
            all.push((path, sheet));
        }
        zipped(&all)
    }

    /// Reads all of a workbook, with these limits: how many cells it gave.
    fn all(bytes: &[u8], kind: FileKind, most: (u64, u64)) -> Result<usize, ReadError> {
        let mut cells = 0;
        let mut book = Book::open(Cursor::new(bytes), kind, most.0, most.1)?;
        book.rows(None, &mut |_, _, row| {
            cells += row.len();
            ControlFlow::Continue(())
        })?;
        Ok(cells)
    }

    #[test]
    fn a_workbook_is_bounded_as_a_whole() {
        const NONE: u64 = 1 << 40;
        let row = "<row><c><v>1</v></c><c><v>2</v></c><c/></row>".repeat(1000);
        let size = row.len() as u64;
        let sheets = |n: usize| xlsx(&vec![0; n], std::slice::from_ref(&row), "");
        let text = format!("<si><t>{}</t></si>", "x".repeat(10_000));
        let shared = "<row><c t='s'><v>0</v></c></row>".repeat(1000);
        let ods = |rows: usize| {
            let row = "<t:table-row t:number-rows-repeated='1000'><t:table-cell t:number-columns-repeated='1000'><p>x</p></t:table-cell></t:table-row>";
            let table = format!("<t:table t:name='A'>{}</t:table>", row.repeat(rows));
            zipped(&[("content.xml", format!("<d xmlns:t='urn:t'>{table}</d>"))])
        };
        for (what, bytes, kind, enough, short) in [
            (
                "one sheet",
                sheets(1),
                FileKind::Xlsx,
                (3 * size, 3000),
                (NONE, 2999),
            ),
            (
                "a part that is ten sheets",
                sheets(10),
                FileKind::Xlsx,
                (20 * size, NONE),
                (5 * size, NONE),
            ),
            (
                "its cells",
                sheets(10),
                FileKind::Xlsx,
                (NONE, 30_000),
                (NONE, 29_999),
            ),
            (
                "one text everywhere",
                xlsx(&[0], &[shared], &text),
                FileKind::Xlsx,
                (11_000_000, NONE),
                (9_000_000, NONE),
            ),
            (
                "repeated rows",
                ods(1),
                FileKind::Ods,
                (NONE, 1_000_000),
                (NONE, 999_999),
            ),
        ] {
            assert!(all(&bytes, kind, enough).unwrap() >= 1000, "{what}");
            let refused = all(&bytes, kind, short);
            assert!(
                matches!(refused, Err(ReadError::TooLarge(_))),
                "{what}: {refused:?}"
            );
        }
    }

    #[test]
    fn weighs_what_comes_out_not_what_is_declared() {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let deflated = zip::write::SimpleFileOptions::default();
        zip.start_file("xl/sharedStrings.xml", deflated).unwrap();
        zip.write_all(&vec![b' '; 1_000_000]).unwrap();
        let bytes = zip.finish().unwrap().into_inner();
        assert!(bytes.len() < 10_000);
        assert!(weigh(&mut Cursor::new(&bytes), 1_000_000, 1_000_000).is_ok());
        for (whole, unstreamed) in [(1 << 40, 999_999), (999_999, 1 << 40)] {
            let refused = weigh(&mut Cursor::new(&bytes), whole, unstreamed);
            assert!(matches!(refused, Err(ReadError::TooLarge(_))));
        }
        // The same, its declared sizes made small.
        let mut lying = bytes.clone();
        let size = 1_000_000_u32.to_le_bytes();
        for at in 0..lying.len() - 4 {
            if lying[at..at + 4] == size {
                lying[at..at + 4].copy_from_slice(&[1, 0, 0, 0]);
            }
        }
        assert!(weigh(&mut Cursor::new(&lying), 1 << 40, 999_999).is_err());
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
        let kind = FileKind::Xlsx;
        let mut book =
            Book::open(Cursor::new(bytes), kind, MAX_BOOK_BYTES, MAX_BOOK_CELLS).unwrap();
        book.rows(Some("A"), &mut |_, _, cells| {
            widest = cells.iter().map(|c| c.0 + 1).max().unwrap_or(0);
            ControlFlow::Continue(())
        })
        .unwrap();
        assert_eq!(widest, 1);
    }
}
