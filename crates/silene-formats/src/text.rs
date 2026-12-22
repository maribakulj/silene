//! Comparing words whatever their case, accents and spacing.

use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

/// "31,5" and "31.5". A comma before three figures ("1,200") is a decimal one
/// here and a thousand there: no number.
pub(crate) fn number(text: &str) -> Option<f64> {
    let text = text.trim();
    if let Some((whole, rest)) = text.split_once(',')
        && rest.len() == 3
        && !whole.trim_start_matches(['-', '+', '0']).is_empty()
    {
        return None;
    }
    let value: f64 = text.replace(',', ".").parse().ok()?;
    value.is_finite().then_some(value)
}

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
