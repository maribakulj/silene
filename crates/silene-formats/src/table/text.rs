//! CSV and its variants.

use super::{
    Allowance, HEADER_WITHIN, Layout, Options, RowSink, SAMPLE, columns_of, header_among,
    malformed, row_of,
};
use crate::{FileKind, ReadError, ReadSummary};
use encoding_rs::{
    CoderResult, Decoder, Encoding, MACINTOSH, UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1252,
};
use std::io::{Read, Seek, SeekFrom};

const DELIMITERS: [u8; 4] = *b";,\t|";
const PREFIX: usize = 256 * 1024;

/// How the letters of a file are written.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Charset {
    Known(&'static Encoding),
    /// Code page 850, that of DOS in Western Europe: old software still writes
    /// it. The letters of page 437 are at the same places.
    Dos,
}

/// The upper half of code page 850.
const DOS: [char; 128] = [
    'Ç', 'ü', 'é', 'â', 'ä', 'à', 'å', 'ç', 'ê', 'ë', 'è', 'ï', 'î', 'ì', 'Ä', 'Å', //
    'É', 'æ', 'Æ', 'ô', 'ö', 'ò', 'û', 'ù', 'ÿ', 'Ö', 'Ü', 'ø', '£', 'Ø', '×', 'ƒ', //
    'á', 'í', 'ó', 'ú', 'ñ', 'Ñ', 'ª', 'º', '¿', '®', '¬', '½', '¼', '¡', '«', '»', //
    '░', '▒', '▓', '│', '┤', 'Á', 'Â', 'À', '©', '╣', '║', '╗', '╝', '¢', '¥', '┐', //
    '└', '┴', '┬', '├', '─', '┼', 'ã', 'Ã', '╚', '╔', '╩', '╦', '╠', '═', '╬', '¤', //
    'ð', 'Ð', 'Ê', 'Ë', 'È', 'ı', 'Í', 'Î', 'Ï', '┘', '┌', '█', '▄', '¦', 'Ì', '▀', //
    'Ó', 'ß', 'Ô', 'Ò', 'õ', 'Õ', 'µ', 'þ', 'Þ', 'Ú', 'Û', 'Ù', 'ý', 'Ý', '¯', '´', //
    '\u{ad}', '±', '‗', '¾', '¶', '§', '÷', '¸', '°', '¨', '·', '¹', '³', '²', '■', '\u{a0}',
];

fn of_dos(byte: u8) -> char {
    match byte {
        0..128 => char::from(byte),
        _ => DOS[usize::from(byte - 128)],
    }
}

impl Charset {
    pub fn name(self) -> &'static str {
        match self {
            Self::Known(encoding) => encoding.name(),
            Self::Dos => "IBM850",
        }
    }

    pub fn for_label(label: &str) -> Option<Self> {
        let dos = ["ibm850", "cp850", "850", "ibm437", "cp437", "437"];
        match dos.contains(&label.trim().to_ascii_lowercase().as_str()) {
            true => Some(Self::Dos),
            false => Encoding::for_label(label.as_bytes()).map(Self::Known),
        }
    }
}

/// How often each byte above ASCII stands inside a word, in small letters and
/// in capitals: where an accent is, and hardly a sign.
struct Inside {
    small: [u64; 128],
    capital: [u64; 128],
    last: [u8; 2],
}

impl Inside {
    fn new() -> Self {
        Self {
            small: [0; 128],
            capital: [0; 128],
            last: [0; 2],
        }
    }

    fn see(&mut self, bytes: &[u8]) {
        for &next in bytes {
            let [before, byte] = self.last;
            if byte >= 128 {
                let at = usize::from(byte - 128);
                if before.is_ascii_lowercase() && next.is_ascii_lowercase() {
                    self.small[at] += 1;
                } else if before.is_ascii_uppercase() && next.is_ascii_uppercase() {
                    self.capital[at] += 1;
                }
            }
            self.last = [byte, next];
        }
    }

    /// The one that makes the most letters of them, each in the case of its
    /// neighbours. In doubt, that of Windows.
    fn charset(&self) -> Charset {
        let score = |charset: Charset| {
            let mut score = 0;
            for (byte, (small, capital)) in (128..=255).zip(self.small.iter().zip(&self.capital)) {
                let c = match charset {
                    Charset::Dos => of_dos(byte),
                    Charset::Known(encoding) => {
                        let one = [byte];
                        let text = encoding.decode_without_bom_handling(&one).0;
                        text.chars().next().unwrap_or_default()
                    }
                };
                let sign = matches!(c, '’' | '–' | '\u{ad}');
                score += small * u64::from(c.is_lowercase() || sign);
                score += capital * u64::from(c.is_uppercase() || sign);
            }
            score
        };
        let mut best = Charset::Known(WINDOWS_1252);
        for other in [Charset::Dos, Charset::Known(MACINTOSH)] {
            if score(other) > score(best) {
                best = other;
            }
        }
        best
    }
}

/// By its mark, or by the zeros of Latin letters in UTF-16. `None` when only
/// the rest of the file can tell UTF-8 from the others, and `Err` for what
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
    let charset = match encoding_of(prefix).ok()? {
        Some(encoding) => Charset::Known(encoding),
        None => match std::str::from_utf8(prefix) {
            Ok(_) => Charset::Known(UTF_8),
            // A character may be cut by the end.
            Err(e) if e.error_len().is_none() => Charset::Known(UTF_8),
            Err(_) => {
                let mut inside = Inside::new();
                inside.see(prefix);
                inside.charset()
            }
        },
    };
    let text = match charset {
        Charset::Known(encoding) => encoding.decode(prefix).0.into_owned(),
        Charset::Dos => prefix.iter().copied().map(of_dos).collect(),
    };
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
pub(crate) struct Decoded<R> {
    inner: R,
    /// None: [`Charset::Dos`].
    decoder: Option<Decoder>,
    raw: Vec<u8>,
    ready: Vec<u8>,
    at: usize,
    ended: bool,
}

impl<R: Read> Decoded<R> {
    pub fn new(inner: R, charset: Charset) -> Self {
        Self {
            inner,
            decoder: match charset {
                Charset::Known(encoding) => Some(encoding.new_decoder_with_bom_removal()),
                Charset::Dos => None,
            },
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
            self.at = 0;
            let Some(decoder) = &mut self.decoder else {
                let text: String = self.raw[..n].iter().copied().map(of_dos).collect();
                self.ready = text.into_bytes();
                continue;
            };
            // Three bytes for one is the worst case.
            self.ready.resize(n * 3 + 16, 0);
            let (result, _, written, _) =
                decoder.decode_to_utf8(&self.raw[..n], &mut self.ready, self.ended);
            debug_assert_eq!(result, CoderResult::InputEmpty);
            self.ready.truncate(written);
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

pub(crate) fn encoding_for(
    input: &mut (impl Read + Seek),
    options: &Options,
) -> Result<Charset, ReadError> {
    if let Some(label) = &options.encoding {
        return Charset::for_label(label)
            .ok_or_else(|| malformed(format!("unknown encoding {label}")));
    }
    let mut prefix = Vec::new();
    input.take(PREFIX as u64).read_to_end(&mut prefix)?;
    input.seek(SeekFrom::Start(0))?;
    let found = match encoding_of(&prefix).map_err(|()| malformed("not a text"))? {
        Some(encoding) => Charset::Known(encoding),
        None if is_utf8(&mut *input)? => Charset::Known(UTF_8),
        None => {
            input.seek(SeekFrom::Start(0))?;
            let (mut inside, mut buf) = (Inside::new(), vec![0; 64 * 1024]);
            loop {
                match input.read(&mut buf)? {
                    0 => break inside.charset(),
                    n => inside.see(&buf[..n]),
                }
            }
        }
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
    const { assert!(HEADER_WITHIN < SAMPLE) };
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
    let encoding =
        Charset::for_label(label).ok_or_else(|| malformed(format!("unknown encoding {label}")))?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn dos(text: &str) -> Vec<u8> {
        let one = |c: char| match DOS.iter().position(|d| *d == c) {
            Some(at) => u8::try_from(at + 128).expect("a byte"),
            None => u8::try_from(c).expect("ASCII"),
        };
        text.chars().map(one).collect()
    }

    #[test]
    fn old_files_keep_their_accents() {
        let options = Options::default();
        let french =
            "Cote;Titre;Matière\n1;Église de Créteil, façade;pierre\n2;Fenêtre à meneaux;chêne";
        let german = "Nummer;Höhe;Länge\n1;Größe;Blüte\n2;MÜHLE;Gemälde";
        let italian = "Numero;Città\n1;Perché così, virtù\n2;Società";
        for text in [french, german, italian] {
            let windows = WINDOWS_1252.encode(text).0.into_owned();
            let mac: Vec<u8> = MACINTOSH.encode(text).0.into_owned();
            for (bytes, name) in [
                (windows, "windows-1252"),
                (dos(text), "IBM850"),
                (mac, "macintosh"),
            ] {
                if text == italian && name != "windows-1252" {
                    // Its accents are at the end of words, where a sign may be.
                    continue;
                }
                assert_eq!(decode_prefix(&bytes).as_deref(), Some(text), "{name}");
                let mut file = Cursor::new(&bytes);
                let charset = encoding_for(&mut file, &options).expect("a text");
                assert_eq!(charset.name(), name, "{text}");
                assert_eq!(Charset::for_label(name), Some(charset));
                let mut read = String::new();
                let mut decoded = Decoded::new(Cursor::new(&bytes), charset);
                decoded.read_to_string(&mut read).expect("read");
                assert_eq!(read, text);
            }
        }
    }

    #[test]
    fn signs_of_windows_are_not_taken_for_letters_of_dos() {
        let text = "Titre;Note\nL’homme à l’œil…;1914–1918\nParis–Lyon;“Cité”\nDušan;30 €";
        let bytes = WINDOWS_1252.encode(text).0.into_owned();
        assert_eq!(decode_prefix(&bytes).as_deref(), Some(text));
    }
}
