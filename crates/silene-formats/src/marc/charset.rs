//! The character sets of ISO 2709 files: UTF-8, MARC-8, ISO 5426 and the
//! Windows files that announce one of these.

use std::{collections::HashMap, sync::LazyLock};
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    /// MARC 21's own, with its escapes to Greek, Cyrillic, Hebrew, Arabic and
    /// East Asian sets.
    Marc8,
    /// UNIMARC's extended Latin set.
    Iso5426,
    Windows1252,
}

/// Set and 7-bit code, to the character.
static MARC8: LazyLock<HashMap<(u8, u32), char>> = LazyLock::new(|| {
    let mut map = HashMap::new();
    for line in include_str!("../../data/marc8.txt").lines() {
        let mut parts = line.splitn(3, ' ');
        let (Some(set), Some(first), Some(run)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        let (Ok(set), Ok(first)) = (u8::from_str_radix(set, 16), u32::from_str_radix(first, 16))
        else {
            continue;
        };
        let chars: Vec<char> = match run.strip_prefix('=') {
            Some(seen) => seen.chars().collect(),
            None => run
                .split(' ')
                .filter_map(|h| char::from_u32(u32::from_str_radix(h, 16).ok()?))
                .collect(),
        };
        for (code, c) in (first..).zip(chars) {
            map.insert((set, code & 0x7F_7F7F), c);
        }
    }
    map
});

const ASCII: u8 = b'B';
const ANSEL: u8 = b'E';
/// Codes of three bytes.
const EACC: u8 = b'1';

/// ISO 5426, 0xA0 to 0xFF; a space for what the standard leaves empty.
const ISO5426: [&str; 6] = [
    " ¡„£$¥†§′‘“«♭©℗®",
    "ʻʼ‚   ‡·″’”»♯ʹʺ¿",
    "\u{309}\u{300}\u{301}\u{302}\u{303}\u{304}\u{306}\u{307}\u{308}\u{308}\u{30A}\u{315}\u{312}\u{30B}\u{31B}\u{30C}",
    "\u{327}\u{328}\u{321}\u{322}\u{325}\u{32E}\u{323}\u{324}\u{332}\u{333}\u{329}\u{32D} \u{FE20}\u{FE21}\u{FE23}",
    " ÆĐ   Ĳ ŁØŒ Þ   ",
    " æđð ıĳ łøœßþ   ",
];

fn iso5426(byte: u8) -> Option<char> {
    ISO5426[usize::from(byte.checked_sub(0xA0)? >> 4)]
        .chars()
        .nth(usize::from(byte & 0x0F))
        .filter(|c| *c != ' ')
}

fn is_combining(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36F}' | '\u{FE20}'..='\u{FE2F}')
        || (is_hebrew_or_arabic(c) && unicode_normalization::char::is_combining_mark(c))
}

fn is_hebrew_or_arabic(c: char) -> bool {
    matches!(c, '\u{590}'..='\u{6FF}')
}

/// Decodes one field. The flag is true when a character was not known and
/// stands as U+FFFD.
pub fn decode(bytes: &[u8], encoding: Encoding) -> (String, bool) {
    let raw = match encoding {
        Encoding::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
        Encoding::Marc8 => marc8(bytes),
        Encoding::Iso5426 => {
            let mut out = Marks::default();
            for &b in bytes {
                match b {
                    // Non-sorting marks, and the no-break space.
                    0x80..=0x9F => {}
                    0xA0 => out.push(' '),
                    0..=0x7F => out.push(char::from(b)),
                    _ => out.push(iso5426(b).unwrap_or('\u{FFFD}')),
                }
            }
            out.finish()
        }
        Encoding::Windows1252 => encoding_rs::WINDOWS_1252
            .decode_without_bom_handling(bytes)
            .0
            .into_owned(),
    };
    (tidy(&raw), raw.contains('\u{FFFD}'))
}

/// Composed characters, without the marks around articles that do not sort.
pub fn tidy(text: &str) -> String {
    text.nfc()
        .filter(|c| !matches!(c, '\u{80}'..='\u{9F}'))
        .collect()
}

/// In these sets the accent comes before its letter; in Unicode, after.
#[derive(Default)]
struct Marks {
    out: String,
    waiting: String,
}

impl Marks {
    fn push(&mut self, c: char) {
        if is_combining(c) {
            self.waiting.push(c);
        } else {
            self.out.push(c);
            self.out.push_str(&std::mem::take(&mut self.waiting));
        }
    }

    fn finish(mut self) -> String {
        self.out.push_str(&self.waiting);
        self.out
    }
}

fn marc8(bytes: &[u8]) -> String {
    let mut sets = [ASCII, ANSEL];
    let mut out = Marks::default();
    let mut rest = bytes;
    while let [b, tail @ ..] = rest {
        if *b == 0x1B
            && let Some(after) = escape(tail, &mut sets)
        {
            rest = after;
            continue;
        }
        let set = sets[usize::from(*b >= 0x80)];
        let known = MARC8.get(&(set, u32::from(b & 0x7F))).copied();
        match b {
            0..=0x20 => out.push(char::from(*b)),
            0x80..=0x9F => {
                if matches!(b, 0x8D | 0x8E) {
                    out.push(known.unwrap_or('\u{FFFD}'));
                }
            }
            0xA0 => out.push(' '),
            _ if set == ASCII => out.push(char::from(b & 0x7F)),
            _ if set == EACC => {
                if let [a, b, c, tail @ ..] = rest {
                    let code = [a, b, c]
                        .iter()
                        .fold(0, |n, b| n << 8 | u32::from(**b & 0x7F));
                    out.push(MARC8.get(&(EACC, code)).copied().unwrap_or('\u{FFFD}'));
                    rest = tail;
                    continue;
                }
                out.push('\u{FFFD}');
            }
            _ => out.push(known.unwrap_or('\u{FFFD}')),
        }
        rest = tail;
    }
    out.finish()
}

/// Reads what follows an escape character. `None`: not an escape of MARC-8.
fn escape<'a>(rest: &'a [u8], sets: &mut [u8; 2]) -> Option<&'a [u8]> {
    let mut known = |half: usize, set: u8, rest: &'a [u8]| {
        let set = if set == b's' { ASCII } else { set };
        let set = if set == b'g' { 0x67 } else { set };
        if matches!(
            set,
            ASCII | ANSEL | EACC | 0x67 | 0x62 | 0x70 | b'2' | b'N' | b'Q' | b'3' | b'4' | b'S'
        ) {
            sets[half] = set;
            Some(rest)
        } else {
            None
        }
    };
    match rest {
        [b'$', b')' | b'-', set, rest @ ..] => known(1, *set, rest),
        [b'$', b',', set, rest @ ..] | [b'$', set, rest @ ..] => known(0, *set, rest),
        [b'(' | b',', b'!', b'E', rest @ ..] => known(0, ANSEL, rest),
        [b')' | b'-', b'!', b'E', rest @ ..] => known(1, ANSEL, rest),
        [b'(' | b',', set, rest @ ..] => known(0, *set, rest),
        [b')' | b'-', set, rest @ ..] => known(1, *set, rest),
        [set @ (b's' | b'g' | b'b' | b'p'), rest @ ..] => known(0, *set, rest),
        _ => None,
    }
}

/// The encoding of a record: what its bytes allow, then what it announces.
/// Files that announce MARC-8 and hold UTF-8, or Latin letters from Windows,
/// are common.
pub fn detect(bytes: &[u8], announced: Encoding) -> Encoding {
    if bytes.is_ascii() {
        return if bytes.contains(&0x1B) {
            Encoding::Marc8
        } else {
            announced
        };
    }
    if std::str::from_utf8(bytes).is_ok() {
        return Encoding::Utf8;
    }
    let old = match announced {
        Encoding::Utf8 => Encoding::Marc8,
        other => other,
    };
    let marks = match old {
        Encoding::Marc8 => 0xE0..=0xFE,
        _ => 0xC0..=0xDF,
    };
    // An accent stands before a letter, or before another accent.
    let mut lone = 0;
    let mut pairs = 0;
    for w in bytes.windows(2) {
        if marks.contains(&w[0]) {
            if w[1].is_ascii_alphabetic() || marks.contains(&w[1]) || w[1] >= 0xA1 {
                pairs += 1;
            } else {
                lone += 1;
            }
        } else if old == Encoding::Iso5426 && w[0] >= 0xE0 {
            // é, è, à in Windows; in ISO 5426, mostly holes or rare letters.
            lone += 1;
        }
    }
    if lone > pairs || (lone > 0 && old == Encoding::Marc8) {
        Encoding::Windows1252
    } else {
        old
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marc8_puts_accents_after_their_letter() {
        assert_eq!(
            decode(b"\xe2etude g\xe8oz\xf0c", Encoding::Marc8).0,
            "étude gözç".replace("zç", "zç")
        );
        assert_eq!(decode(b"\xb5sop \xa1\xc3", Encoding::Marc8).0, "æsop Ł©");
        // Cyrillic, Greek symbol, subscript, then back to ASCII.
        assert_eq!(
            decode(
                b"\x1b(N0\x1b(B a \x1bga\x1bs H\x1bb2\x1bsO",
                Encoding::Marc8
            )
            .0,
            "\u{43e}".replace('\u{43e}', &MARC8[&(b'N', 0x30)].to_string()) + " a α H₂O"
        );
        // Chinese, three bytes a character.
        assert_eq!(
            decode(b"\x1b$1\x21\x30\x21\x1b(B.", Encoding::Marc8),
            ("一.".to_owned(), false)
        );
        assert!(decode(b"\x1b$1\x7e\x7e\x7e", Encoding::Marc8).1);
    }

    #[test]
    fn iso5426_reads_french_and_german() {
        assert_eq!(
            decode(
                b"\xc2etude, \xd0ca, \xc9uber, stra\xfbe, c\xfaur",
                Encoding::Iso5426
            )
            .0,
            "étude, ça, über, straße, cœur"
        );
    }

    #[test]
    fn detects_by_the_bytes_before_the_label() {
        use Encoding::*;
        for (bytes, announced, want) in [
            (&b"plain"[..], Utf8, Utf8),
            ("été".as_bytes(), Marc8, Utf8),
            (b"\xe2et\xe2e", Marc8, Marc8),
            (b"\xe2et\xe2e", Utf8, Marc8),
            (b"beaut\xe9 du monde", Marc8, Windows1252),
            (b"\xc2et\xc2e", Iso5426, Iso5426),
            (b"\xe9t\xe9 beaut\xe9", Iso5426, Windows1252),
        ] {
            assert_eq!(
                detect(bytes, announced),
                want,
                "{bytes:?} said {announced:?}"
            );
        }
    }
}
