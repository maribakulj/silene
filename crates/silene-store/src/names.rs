//! Public names of collections. Those of records and entities are in
//! `silene_formats::names`: exporters write them too.

use crate::text::{fold, slug};
use sha2::{Digest, Sha256};

/// The first `length` characters of `bytes` in lower-case base 32.
pub(crate) fn base32(bytes: &[u8], length: usize) -> String {
    const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    let bit = |i: usize| {
        bytes
            .get(i / 8)
            .map_or(0, |b| usize::from(b >> (7 - i % 8) & 1))
    };
    (0..length)
        .map(|c| (0..5).fold(0, |five, i| five << 1 | bit(c * 5 + i)))
        .map(|five| char::from(ALPHABET[five]))
        .collect()
}

/// 80 bits of a SHA-256.
fn digest(text: &str) -> String {
    base32(&Sha256::digest(text.as_bytes()), 16)
}

/// A source key is written in public identifiers and set names: lower-case
/// ASCII letters, digits and hyphens, 64 at most, no hyphen at the ends.
pub fn is_source_key(key: &str) -> bool {
    (1..=64).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !key.starts_with('-')
        && !key.ends_with('-')
}

/// The stable name of a collection, from its label. Labels that differ only by
/// case, accents or punctuation name the same collection.
pub fn collection_slug(label: &str) -> String {
    let folded = fold(label);
    let readable = slug(label, 80);
    // Nothing was lost but spaces: the slug says it all.
    if !readable.is_empty() && readable.replace('-', " ") == folded {
        return readable;
    }
    let source = if folded.is_empty() {
        label.trim()
    } else {
        &folded
    };
    format!("{readable}~{}", digest(source))
}

/// Whether it has the form of a slug that ends with a digest.
pub(crate) fn is_collection_slug(text: &str) -> bool {
    let lower = |b: u8| b.is_ascii_lowercase();
    text.split_once('~').is_some_and(|(readable, digest)| {
        readable
            .bytes()
            .all(|b| lower(b) || b.is_ascii_digit() || b == b'-')
            && digest.len() == 16
            && digest
                .bytes()
                .all(|b| lower(b) || (b'2'..=b'7').contains(&b))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collections_keep_one_name() {
        assert_eq!(
            collection_slug("Peintures  Flamandes"),
            "peintures-flamandes"
        );
        assert_eq!(
            collection_slug("PEINTURES FLAMANDES."),
            "peintures-flamandes"
        );
        assert_ne!(collection_slug("浮世絵"), collection_slug("版画"));
        assert!(collection_slug("Fonds 版画").starts_with("fonds~"));
    }
}
