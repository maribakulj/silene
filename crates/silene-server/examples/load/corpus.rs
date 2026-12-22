//! Made-up records with the shape of real ones: frequent and rare words,
//! names and subjects, in the proportions catalogues show (Zipf).

use silene_model::*;
use silene_policy::{Context, Field, Policy, PublicRecord};

/// SplitMix64: the same seed gives the same corpus everywhere.
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    /// A rank under `n`, the first ones much more often: about 1/rank.
    pub fn zipf(&mut self, n: usize) -> usize {
        let u = (self.next() >> 11) as f64 / (1u64 << 53) as f64;
        (((n as f64 + 1.0).powf(u)) as usize - 1).min(n - 1)
    }
}

const SYLLABLES: [&str; 40] = [
    "ba", "cor", "di", "é", "fran", "gé", "hu", "i", "jar", "ka", "lou", "ma", "né", "or", "pa",
    "qui", "ré", "so", "ta", "u", "vi", "xa", "yo", "zé", "bre", "cha", "du", "fleu", "gra", "lin",
    "mon", "nu", "per", "ro", "sé", "tion", "ver", "ment", "ques", "tier",
];

/// The word of that rank; short ones are the most frequent.
pub fn word(rank: usize) -> String {
    let mut n = rank * 7 + 3;
    let mut out = String::new();
    while n > 0 {
        out.push_str(SYLLABLES[n % SYLLABLES.len()]);
        n /= SYLLABLES.len();
    }
    out
}

fn sentence(r: &mut Random, words: usize) -> String {
    let mut out = String::new();
    for i in 0..words {
        if i > 0 {
            out.push(' ');
        }
        out.push_str(&word(r.zipf(60_000)));
    }
    out
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

fn name(rank: usize) -> String {
    format!(
        "{}, {}",
        capital(&word(rank * 13 + 400)),
        capital(&word(rank % 300 + 50))
    )
}

const TYPES: [&str; 14] = [
    "livre",
    "photographie",
    "peinture",
    "dessin",
    "estampe",
    "affiche",
    "carte postale",
    "manuscrit",
    "sculpture",
    "céramique",
    "monnaie",
    "carte",
    "revue",
    "partition",
];
const MATERIALS: [&str; 10] = [
    "papier",
    "huile sur toile",
    "encre",
    "bronze",
    "argile",
    "bois",
    "verre",
    "ivoire",
    "laine",
    "marbre",
];
const LANGUAGES: [&str; 6] = ["fr", "en", "la", "de", "it", "es"];

pub fn record(number: usize, r: &mut Random) -> Record {
    let kind_rank = r.zipf(TYPES.len());
    let (domain, kind) = match kind_rank {
        0 | 7 | 11..=13 => (Domain::Library, Kind::Publication),
        1 => (Domain::Photo, Kind::Image),
        _ => (Domain::Museum, Kind::HumanMadeObject),
    };
    let words = 3 + r.below(8);
    let mut out = Record {
        id: format!("{number:06}"),
        domain,
        kind,
        types: vec![Concept::label(TYPES[kind_rank])],
        titles: vec![Title {
            text: Text::with_lang(capital(&sentence(r, words)), Some("fr")),
            ..Title::default()
        }],
        identifiers: vec![Identifier {
            value: format!("{}.{}.{}", 1850 + r.below(170), r.below(90), number),
            kind: IdentifierKind::Inventory,
            source: None,
        }],
        ..Record::default()
    };
    if r.chance(75) {
        let words = 10 + r.below(70);
        out.notes.push(Note {
            text: sentence(r, words).as_str().into(),
            ..Note::default()
        });
    }
    let year = 2020 - r.zipf(600) as i32;
    let event = out.event_mut(match kind {
        Kind::Publication => EventKind::Publication,
        Kind::Image => EventKind::Capture,
        _ => EventKind::Production,
    });
    let date = if r.chance(30) {
        format!("vers {year}")
    } else {
        year.to_string()
    };
    event.date = Some(DateSpan::parse(date.as_str()));
    for _ in 0..1 + r.below(2) {
        let rank = r.zipf(60_000);
        event.participations.push(Participation {
            agent: Agent {
                ids: if rank.is_multiple_of(3) {
                    vec![format!("http://viaf.org/viaf/{rank}")]
                } else {
                    Vec::new()
                },
                ..Agent::named(name(rank))
            },
            role: Role::Creator,
            ..Participation::default()
        });
    }
    event
        .places
        .push(Place::named(capital(&word(r.zipf(4_000) + 900))));
    for _ in 0..r.below(6) {
        let rank = r.zipf(12_000);
        out.subjects.push(Subject::concept(Concept::label(format!(
            "{} {}",
            word(rank + 30),
            word(rank % 97)
        ))));
    }
    if kind == Kind::Publication {
        out.languages
            .push(LANGUAGES[r.zipf(LANGUAGES.len())].to_owned());
    } else {
        out.materials
            .push(Concept::label(MATERIALS[r.zipf(MATERIALS.len())]));
    }
    out.collections.push(Concept::label(format!(
        "Fonds {}",
        capital(&word(r.zipf(45) + 200))
    )));
    if r.chance(45) {
        out.media.push(Media {
            url: format!("https://images.example.org/{number}/full.jpg"),
            ..Media::default()
        });
    }
    out
}

pub fn public(record: Record) -> PublicRecord {
    let policy = Policy {
        fields: Field::all().into_iter().collect(),
        ..Policy::default()
    };
    let context = Context {
        today: Point::year(2026),
    };
    policy
        .apply(SourceRecord::new(record, Visibility::Public), &context)
        .published()
        .expect("everything is allowed")
}
