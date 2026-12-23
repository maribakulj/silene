//! The stable names under which records, and what they mention, are published.
//!
//! The store makes the same ones: a name written in an export must open here.

use crate::Site;
use sha2::{Digest, Sha256};
use silene_model::{Agent, Concept, Place};
use unicode_normalization::{
    UnicodeNormalization,
    char::{canonical_combining_class, is_combining_mark},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum EntityKind {
    /// A person or a group.
    Agent,
    Place,
    Concept,
    /// An exhibition.
    Event,
    /// A collection.
    Set,
    /// The image a work shows, apart from the work.
    Visual,
    /// A file: a photograph of the work, a recording.
    Digital,
}

impl EntityKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::Place => "place",
            Self::Concept => "concept",
            Self::Event => "event",
            Self::Set => "set",
            Self::Visual => "visual",
            Self::Digital => "digital",
        }
    }
}

/// The stable identifier of an entity: from the first authority IRI its
/// source gives, else from its kind and folded label. `None` when it has
/// neither.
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

/// `None` for "Anonymous": two unknown authors are not one person.
pub fn agent_id(agent: &Agent) -> Option<String> {
    let nobody = agent.ids.is_empty()
        && agent
            .names
            .iter()
            .any(|n| crate::vocab::meaning("actor", &n.value) == Some("nobody"));
    if nobody {
        return None;
    }
    entity_id(EntityKind::Agent, &agent.ids, agent.first_name())
}

pub fn place_id(place: &Place) -> Option<String> {
    entity_id(EntityKind::Place, &place.ids, place.first_name())
}

pub fn concept_id(concept: &Concept) -> Option<String> {
    entity_id(EntityKind::Concept, &concept.ids, concept.first_label())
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

/// The same for a source asked at each visit: nothing keeps which record a
/// digest stands for, so its identifier can be read back from the name.
/// `None` for one too long to be named.
pub fn direct_id(source: &str, record_id: &str) -> Option<String> {
    if record_id.is_empty() || record_id.len() > 100 {
        return None;
    }
    let kept = public_id(source, record_id);
    if !kept.contains('~') {
        return Some(kept);
    }
    let hex: String = record_id.bytes().map(|b| format!("{b:02x}")).collect();
    Some(format!("{source}_~{hex}"))
}

/// The record a [`direct_id`] names.
pub fn direct_record_id(source: &str, public_id: &str) -> Option<String> {
    let rest = public_id.strip_prefix(source)?.strip_prefix('_')?;
    let id = match rest.strip_prefix('~') {
        None => rest.to_owned(),
        Some(hex) => {
            let byte = |pair: &[u8]| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok();
            let bytes = hex.as_bytes().chunks(2).map(byte).collect::<Option<_>>()?;
            String::from_utf8(bytes).ok()?
        }
    };
    // Written otherwise, it is no name of ours.
    (direct_id(source, &id)? == public_id).then_some(id)
}

/// The image a record's thing shows.
pub fn visual_id(public_id: &str) -> String {
    format!("visual-{public_id}")
}

/// A file a record gives. A file of ours keeps its name if the site moves.
pub fn digital_id(public_id: &str, url: &str, site: &Site) -> String {
    let url = url.strip_prefix(&site.base_url).unwrap_or(url);
    format!("digital-{}-{public_id}", digest(url))
}

/// The public identifier of the record an image or a file belongs to; the
/// other entities belong to none.
pub fn record_of(entity_id: &str) -> Option<&str> {
    let record = match entity_id.strip_prefix("visual-") {
        Some(record) => record,
        None => {
            let (digest, record) = entity_id.strip_prefix("digital-")?.split_once('-')?;
            (digest.len() == DIGEST).then_some(record)?
        }
    };
    (!record.is_empty()).then_some(record)
}

impl Site {
    /// The public address of an entity.
    pub fn entity_url(&self, id: &str) -> String {
        format!("{}/entities/{id}", self.base_url)
    }
}

const DIGEST: usize = 16;

/// 80 bits of a SHA-256, in lower-case base 32.
fn digest(text: &str) -> String {
    const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    let hash = Sha256::digest(text.as_bytes());
    let bits = hash
        .iter()
        .take(10)
        .fold(0u128, |acc, b| (acc << 8) | u128::from(*b));
    (0..DIGEST)
        .rev()
        .map(|i| char::from(ALPHABET[(bits >> (i * 5)) as usize & 31]))
        .collect()
}

fn slug(text: &str, max: usize) -> String {
    let mut out = String::new();
    for c in fold(text).chars() {
        if out.len() >= max {
            break;
        }
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.truncate(out.trim_end_matches('-').len());
    out
}

/// Scripts written without spaces: each character is a word of its own.
fn stands_alone(c: char) -> bool {
    matches!(u32::from(c),
        0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x3FFFF)
}

/// The words of a label without case, accents or punctuation: labels that
/// differ only by those are the same.
fn fold(text: &str) -> String {
    let mut words: Vec<String> = Vec::new();
    let mut open = false;
    for c in text.chars() {
        let mark = !c.is_ascii() && is_combining_mark(c);
        if !(c.is_alphanumeric() || (mark && open)) {
            open = false;
            continue;
        }
        let alone = stands_alone(c) && !mark;
        match words.last_mut() {
            Some(word) if open && !alone => fold_char(c, word),
            _ => {
                let mut word = String::new();
                fold_char(c, &mut word);
                words.push(word);
            }
        }
        open = !alone;
    }
    words.retain(|w| !w.is_empty());
    words.join(" ")
}

fn fold_char(c: char, out: &mut String) {
    if c.is_ascii() {
        out.push(c.to_ascii_lowercase());
        return;
    }
    for l in c.to_lowercase() {
        match l {
            'ß' => out.push_str("ss"),
            'œ' => out.push_str("oe"),
            'æ' => out.push_str("ae"),
            'ø' => out.push('o'),
            'ł' => out.push('l'),
            'đ' | 'ð' => out.push('d'),
            'þ' => out.push_str("th"),
            'ı' => out.push('i'),
            'ς' => out.push('σ'),
            _ => out.extend(std::iter::once(l).nfkd().filter(|d| {
                // Accents go; the signs of Indic and Japanese writing, which
                // make another letter, stay.
                match canonical_combining_class(*d) {
                    0 => d.is_alphanumeric() || is_combining_mark(*d),
                    7..=9 => true,
                    _ => false,
                }
            })),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Values worked out apart: a change here breaks published addresses.
    #[test]
    fn names_do_not_change() {
        let ids = |s: &str| vec![s.to_owned()];
        let of = |iris: &[String], label| entity_id(EntityKind::Agent, iris, label).unwrap();
        assert_eq!(
            of(&ids("https://viaf.org/viaf/1/"), None),
            "agent-mcfi4nmnwptt4cju"
        );
        assert_eq!(
            of(&ids("http://viaf.org/viaf/1"), Some("x")),
            "agent-mcfi4nmnwptt4cju"
        );
        assert_eq!(
            of(&[], Some("Élisabeth VIGÉE-Le Brun")),
            "agent-zb7s5t4nxbcruabk"
        );
        assert_eq!(entity_id(EntityKind::Place, &[], Some(" ? ")), None);
        assert_eq!(public_id("koha", "1234"), "koha_1234");
        assert_eq!(public_id("a", "b/c"), "a_b-c~xhrl5onazxjqtwpz");
    }

    #[test]
    fn a_direct_name_is_read_back() {
        let long = "x".repeat(100);
        for id in ["1234", "a_b-c", "b/c", "éà ~", "a.b", &long] {
            let name = direct_id("koha", id).expect("named");
            assert_eq!(direct_record_id("koha", &name).as_deref(), Some(id));
        }
        assert_eq!(direct_id("koha", "1234").as_deref(), Some("koha_1234"));
        assert_eq!(direct_id("koha", &"x".repeat(101)), None);
        for name in [
            "koha_", "koha_~", "koha_~6", "koha_~61", "koha_~+1", "koha_~é", "a_b~c", "koha_a.b",
            "other_1",
        ] {
            assert_eq!(direct_record_id("koha", name), None, "{name}");
        }
    }

    #[test]
    fn a_file_leads_back_to_its_record() {
        let site = |base: &str| Site {
            base_url: base.into(),
            name: String::new(),
        };
        let record = "a_b-c~xhrl5onazxjqtwpz";
        let here = digital_id(record, "https://a.org/media/1.jpg", &site("https://a.org"));
        let moved = digital_id(record, "https://b.org/media/1.jpg", &site("https://b.org"));
        assert_eq!(here, moved);
        assert_eq!(record_of(&here), Some(record));
        assert_eq!(record_of(&visual_id(record)), Some(record));
        for other in [
            "agent-mcfi4nmnwptt4cju",
            "visual-",
            "digital-é",
            "digital-a-b",
            "",
        ] {
            assert_eq!(record_of(other), None, "{other}");
        }
    }

    #[test]
    fn nobody_is_not_somebody() {
        for name in ["Anonyme", "Unknown artist", "unbekannt", "Anonym"] {
            assert_eq!(agent_id(&Agent::named(name)), None, "{name}");
        }
        assert!(agent_id(&Agent::named("Hugo, Victor")).is_some());
    }
}
