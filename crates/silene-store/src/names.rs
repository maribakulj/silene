//! Public names: of records, collections and entities.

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

/// The public identifier of a record: `{source}_{record id}`, the record's own
/// identifier being kept when it is safe in an address and in a file name, and
/// otherwise made readable and completed with a digest.
pub fn public_id(source: &str, record_id: &str) -> String {
    let safe = (1..=100).contains(&record_id.len())
        && record_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if safe {
        return format!("{source}_{record_id}");
    }
    let readable = slug(record_id, 60);
    // "~" cannot stand in a kept identifier: the two forms never meet.
    format!("{source}_{readable}~{}", digest(record_id))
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum EntityKind {
    Agent,
    Place,
    Concept,
}

impl EntityKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::Place => "place",
            Self::Concept => "concept",
        }
    }
}

/// The stable identifier of an agent, a place or a concept: from the first
/// authority IRI its source gives, else from its kind and folded label. `None`
/// when it has neither.
pub fn entity_id(kind: EntityKind, iris: &[String], label: Option<&str>) -> Option<String> {
    let iri = iris.iter().map(|i| i.trim()).find(|i| !i.is_empty());
    let key = match iri {
        // http and https, with or without a final slash, are the same address.
        Some(iri) => iri
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_end_matches('/')
            .to_owned(),
        None => {
            let folded = fold(label?);
            if folded.is_empty() {
                return None;
            }
            format!("label:{folded}")
        }
    };
    let name = kind.name();
    Some(format!("{name}-{}", digest(&format!("{name}\n{key}"))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_ids_are_unique_and_safe() {
        assert_eq!(public_id("koha", "1234"), "koha_1234");
        let ids = [
            public_id("a", "b/c"),
            public_id("a", "b c"),
            public_id("a", "b.c"),
            public_id("a", "b-c"),
            public_id("a", "é"),
            public_id("a", "富"),
            public_id("a", &"x".repeat(200)),
            public_id("a", &"x".repeat(201)),
        ];
        let distinct: std::collections::BTreeSet<_> = ids.iter().collect();
        assert_eq!(distinct.len(), ids.len());
        for id in &ids {
            assert!(id.len() < 180);
            assert!(
                id.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_~".contains(&b)),
                "{id}"
            );
        }
    }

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

    #[test]
    fn entities_join_by_authority_then_by_label() {
        let ids = |s: &str| vec![s.to_owned()];
        let a = entity_id(
            EntityKind::Agent,
            &ids("http://viaf.org/viaf/1"),
            Some("Hugo"),
        );
        assert_eq!(
            a,
            entity_id(EntityKind::Agent, &ids("https://viaf.org/viaf/1/"), None)
        );
        let b = entity_id(EntityKind::Agent, &[], Some("Victor HUGO"));
        assert_eq!(b, entity_id(EntityKind::Agent, &[], Some("victor hugo")));
        assert_ne!(a, b);
        assert_ne!(b, entity_id(EntityKind::Place, &[], Some("victor hugo")));
        assert_eq!(entity_id(EntityKind::Place, &[], Some(" ? ")), None);
    }
}
