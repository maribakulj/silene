//! CSV and its variants.

use super::{
    Allowance, HEADER_WITHIN, Layout, Options, RowSink, SAMPLE, columns_of, header_among,
    malformed, row_of,
};
use crate::{FileKind, ReadError, ReadSummary};
use encoding_rs::{CoderResult, Decoder, Encoding, UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1252};
use std::io::{Read, Seek, SeekFrom};

const DELIMITERS: [u8; 4] = [b';', b',', b'\t', b'|'];
const PREFIX: usize = 256 * 1024;

/// By its mark, or by the zeros of Latin letters in UTF-16. `None` when only
/// the rest of the file can tell UTF-8 from Windows-1252, and `Err` for what
/// is no text.
fn encoding_of(prefix: &[u8]) -> Result<Option<&'static Encoding>, ()> {
    if let Some((encoding, _)) = Encoding::for_bom(prefix) {
        return Ok(Some(encoding));
    }
    let zeros = |from: usize| {
        let of = prefix.iter().skip(from).step_by(2).take(500);
        let (all, zero) = of.fold((0, 0), |(n, z), b| (n + 1, z + usize::from(*b == 0)));
        all > 0 && zero * 2 > all
    };
    match (zeros(0), zeros(1), prefix.contains(&0)) {
        (false, true, _) => Ok(Some(UTF_16LE)),
        (true, false, _) => Ok(Some(UTF_16BE)),
        (_, _, true) => Err(()),
        _ => Ok(None),
    }
}

/// The start of a file as text; `None` if it is not text.
pub(crate) fn decode_prefix(prefix: &[u8]) -> Option<String> {
    let encoding = match encoding_of(prefix).ok()? {
        Some(encoding) => encoding,
        None => match std::str::from_utf8(prefix) {
            Ok(_) => UTF_8,
            // A character may be cut by the end.
            Err(e) if e.error_len().is_none() => UTF_8,
            Err(_) => WINDOWS_1252,
        },
    };
    let text = encoding.decode(prefix).0.into_owned();
    let controls = text
        .chars()
        .filter(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t' | '\x0B'))
        .count();
    (controls * 100 <= text.len()).then_some(text)
}

/// Rows of the same number of cells, more than one.
pub(crate) fn looks_tabular(text: &str) -> bool {
    delimiter_of(text).is_some()
}

/// The delimiter that cuts the most rows in the same number of cells.
fn delimiter_of(text: &str) -> Option<u8> {
    let mut best = (0, 0, None);
    for delimiter in DELIMITERS {
        let mut widths: Vec<usize> = csv::ReaderBuilder::new()
            .delimiter(delimiter)
            .has_headers(false)
            .flexible(true)
            .from_reader(text.as_bytes())
            .records()
            .take(SAMPLE)
            .map_while(Result::ok)
            .map(|r| r.len())
            .collect();
        if widths.len() > 2 {
            // Cut by the end of the sample.
            widths.pop();
        }
        let mut sorted = widths.clone();
        sorted.sort_unstable();
        let Some(&usual) = sorted.get(sorted.len() / 2) else {
            continue;
        };
        let alike = widths.iter().filter(|w| **w == usual).count() * 100 / widths.len();
        if usual > 1 && widths.len() > 1 && alike >= 60 && (alike, usual) > (best.0, best.1) {
            best = (alike, usual, Some(delimiter));
        }
    }
    best.2
}

/// For rows of all widths, or of a single column.
fn commonest(text: &str) -> u8 {
    let count = |d: &u8| text.bytes().filter(|b| b == d).count();
    DELIMITERS.into_iter().max_by_key(count).unwrap_or(b',')
}

/// Turns any encoding into UTF-8 as it is read.
pub(super) struct Decoded<R> {
    inner: R,
    decoder: Decoder,
    raw: Vec<u8>,
    ready: Vec<u8>,
    at: usize,
    ended: bool,
}

impl<R: Read> Decoded<R> {
    pub fn new(inner: R, encoding: &'static Encoding) -> Self {
        Self {
            inner,
            decoder: encoding.new_decoder_with_bom_removal(),
            raw: Vec::new(),
            ready: Vec::new(),
            at: 0,
            ended: false,
        }
    }
}

impl<R: Read> Read for Decoded<R> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        while self.at == self.ready.len() && !self.ended {
            self.raw.resize(16 * 1024, 0);
            let n = self.inner.read(&mut self.raw)?;
            self.ended = n == 0;
            // Three bytes for one is the worst case.
            self.ready.resize(n * 3 + 16, 0);
            let (result, _, written, _) =
                self.decoder
                    .decode_to_utf8(&self.raw[..n], &mut self.ready, self.ended);
            debug_assert_eq!(result, CoderResult::InputEmpty);
            self.ready.truncate(written);
            self.at = 0;
        }
        let n = out.len().min(self.ready.len() - self.at);
        out[..n].copy_from_slice(&self.ready[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

/// Whether all of a file is UTF-8, whatever its size.
fn is_utf8(mut input: impl Read) -> std::io::Result<bool> {
    let mut buf = vec![0; 64 * 1024];
    let mut held = 0;
    loop {
        let n = input.read(&mut buf[held..])?;
        let end = held + n;
        match std::str::from_utf8(&buf[..end]) {
            Ok(_) => held = 0,
            Err(e) if e.error_len().is_none() && n > 0 => {
                let from = e.valid_up_to();
                buf.copy_within(from..end, 0);
                held = end - from;
            }
            Err(_) => return Ok(false),
        }
        if n == 0 {
            return Ok(true);
        }
    }
}

pub(super) fn encoding_for(
    input: &mut (impl Read + Seek),
    options: &Options,
) -> Result<&'static Encoding, ReadError> {
    if let Some(label) = &options.encoding {
        return Encoding::for_label(label.as_bytes())
            .ok_or_else(|| malformed(format!("unknown encoding {label}")));
    }
    let mut prefix = Vec::new();
    input.take(PREFIX as u64).read_to_end(&mut prefix)?;
    input.seek(SeekFrom::Start(0))?;
    let found = match encoding_of(&prefix).map_err(|()| malformed("not a text"))? {
        Some(encoding) => encoding,
        None if is_utf8(&mut *input)? => UTF_8,
        None => WINDOWS_1252,
    };
    input.seek(SeekFrom::Start(0))?;
    Ok(found)
}

fn reader<R: Read>(input: R, delimiter: u8, allowance: &Allowance) -> csv::Reader<impl Read> {
    csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .has_headers(false)
        .flexible(true)
        .from_reader(allowance.over(input))
}

fn failed(e: csv::Error) -> ReadError {
    match e.into_kind() {
        csv::ErrorKind::Io(e) => ReadError::Io(e),
        e => malformed(format!("{e:?}")),
    }
}

pub(super) fn inspect(
    input: &mut (impl Read + Seek),
    options: &Options,
) -> Result<Layout, ReadError> {
    let encoding = encoding_for(input, options)?;
    let mut text = Vec::new();
    Decoded::new(&mut *input, encoding)
        .take(PREFIX as u64)
        .read_to_end(&mut text)?;
    let text = String::from_utf8_lossy(&text);
    let delimiter = match options.delimiter {
        Some(c) => u8::try_from(c).map_err(|_| malformed("the delimiter is one ASCII sign"))?,
        None => delimiter_of(&text).unwrap_or_else(|| commonest(&text)),
    };
    let first: Vec<Vec<String>> = reader(text.as_bytes(), delimiter, &Allowance::new())
        .records()
        .take(SAMPLE.max(options.header_row.unwrap_or(0) + 1))
        .map_while(Result::ok)
        .map(|r| r.iter().map(str::to_owned).collect())
        .collect();
    debug_assert!(HEADER_WITHIN < SAMPLE);
    let header_row = options.header_row.unwrap_or_else(|| header_among(&first));
    let header = first
        .get(header_row)
        .ok_or_else(|| malformed("no row of column names"))?;
    Ok(Layout {
        header_row,
        delimiter: Some(char::from(delimiter)),
        encoding: Some(encoding.name().to_owned()),
        columns: columns_of(header)?,
        ..Layout::new(FileKind::Csv)
    })
}

pub(super) fn read(
    input: impl Read,
    layout: &Layout,
    sink: RowSink,
) -> Result<ReadSummary, ReadError> {
    let label = layout.encoding.as_deref().unwrap_or("UTF-8");
    let encoding = Encoding::for_label(label.as_bytes())
        .ok_or_else(|| malformed(format!("unknown encoding {label}")))?;
    let delimiter = layout.delimiter.and_then(|c| u8::try_from(c).ok());
    let allowance = Allowance::new();
    let mut reader = reader(
        Decoded::new(input, encoding),
        delimiter.unwrap_or(b','),
        &allowance,
    );
    let mut summary = ReadSummary::default();
    let mut record = csv::StringRecord::new();
    let mut number = 0;
    while reader.read_record(&mut record).map_err(failed)? {
        allowance.renew();
        number += 1;
        if number <= layout.header_row + 1 {
            continue;
        }
        if record.len() > super::MAX_COLUMNS {
            return Err(ReadError::TooLarge("more than 4096 columns"));
        }
        let cells = record.iter().map(str::to_owned).enumerate();
        if let Some(row) = row_of(&layout.columns, cells) {
            summary.read += 1;
            if sink(row).is_break() {
                break;
            }
        }
    }
    Ok(summary)
}
