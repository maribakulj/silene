//! Comparing words whatever their case, accents and spacing.

use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

/// Lower case, without accents, one space between words, straight quotes.
pub(crate) fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.nfkd().filter(|c| !is_combining_mark(*c)) {
        let c = match c {
            '’' | '‘' | 'ʼ' => '\'',
            '‐'..='―' => '-',
            c if c.is_whitespace() => ' ',
            c => c,
        };
        if c != ' ' || !out.ends_with(' ') {
            out.extend(c.to_lowercase());
        }
    }
    out.trim().to_owned()
}
