use super::{
    view::{TEMPLATES, say},
    words::WORDS,
};
use crate::Language;
use silene_formats::mapping::Target;
use silene_model::SensitiveKind;
use silene_policy::{Field, Risk};
use std::collections::BTreeSet;

fn known(key: &str) -> bool {
    let with = |end: &str| WORDS.iter().any(|w| w.0 == format!("{key}{end}"));
    with("") || (with(".one") && with(".many"))
}

#[test]
fn no_french_mark_is_left_alone_on_a_line() {
    for (key, french, _) in WORDS {
        for apart in [" ?", " !", " :", " ;", " »", "« "] {
            assert!(!french.contains(apart), "{key}: {french}");
        }
    }
}

#[test]
fn every_text_exists_in_both_languages() {
    let mut seen = BTreeSet::new();
    for (key, french, english) in WORDS {
        assert!(seen.insert(key), "{key} twice");
        assert!(!french.is_empty() && !english.is_empty(), "{key}");
        let names = |text: &str| -> BTreeSet<String> {
            let parts = text.split('{').skip(1);
            parts
                .filter_map(|p| Some(p.split_once('}')?.0.to_owned()))
                .collect()
        };
        assert_eq!(names(french), names(english), "{key}");
    }
}

#[test]
fn every_text_asked_for_exists() {
    for (name, source) in TEMPLATES {
        for call in source.split("t(\"").skip(1) {
            let key = call.split('"').next().unwrap_or_default();
            // The end of the key is a name, checked below.
            assert!(known(key) || key.ends_with('.'), "{name}: {key}");
        }
        for call in source.split("t('").skip(1) {
            let key = call.split('\'').next().unwrap_or_default();
            assert!(known(key), "{name}: {key}");
        }
    }
    for step in super::draft::Step::ALL {
        let page = format!("{}.html", step.name());
        assert!(TEMPLATES.iter().any(|t| t.0 == page), "{page}");
    }
    for domain in super::setup::TRADES {
        let trade = super::view::name_of(domain);
        for key in ["trade.{}", "trade.{}.text", "things.{}"] {
            assert!(known(&key.replace("{}", &trade)), "{key} {trade}");
        }
        for field in Field::all() {
            assert!(known(&format!("field.{}", field.name())), "{field:?}");
            let why = format!("why.{}", field.name());
            assert!(
                field.risk(domain) == Risk::Safe || known(&why),
                "{why}, {trade}"
            );
        }
    }
    for target in Target::all() {
        assert!(known(&format!("target.{}", target.name())), "{target:?}");
    }
    for kind in [
        SensitiveKind::Insurance,
        SensitiveKind::Price,
        SensitiveKind::Storage,
        SensitiveKind::LoanTerms,
        SensitiveKind::Contact,
        SensitiveKind::Patron,
        SensitiveKind::Other,
    ] {
        assert!(known(&format!("never.{}", super::view::name_of(kind))));
    }
}

#[test]
fn no_text_is_left_unused() {
    let code = [
        include_str!("columns.rs"),
        include_str!("dashboard.rs"),
        include_str!("expert.rs"),
        include_str!("health.rs"),
        include_str!("hidden.rs"),
        include_str!("history.rs"),
        include_str!("origin.rs"),
        include_str!("links.rs"),
        include_str!("online.rs"),
        include_str!("preview.rs"),
        include_str!("setup.rs"),
        include_str!("upkeep.rs"),
        include_str!("view.rs"),
        include_str!("mod.rs"),
    ];
    let templates = TEMPLATES.iter().map(|t| t.1);
    let sources: Vec<&str> = code.into_iter().chain(templates).collect();
    let used = |key: &str| {
        let quoted = [format!("\"{key}\""), format!("'{key}'")];
        sources.iter().any(|s| quoted.iter().any(|q| s.contains(q)))
    };
    // Their end is a name.
    let families = [
        "field.",
        "hidden.back.",
        "history.",
        "preview.moved.",
        "why.",
        "target.",
        "trade.",
        "things.",
        "never.",
        "open.",
        "because.",
        "links.",
        "month.",
        "refused.",
        "size.",
        "state.",
        "time.",
        "update.",
        "x.rules.on.",
    ];
    for (key, _, _) in WORDS {
        let stem = key.trim_end_matches(".one").trim_end_matches(".many");
        assert!(
            used(key) || used(stem) || families.iter().any(|f| key.starts_with(f)),
            "{key} is used nowhere"
        );
    }
}

/// Everything visible comes from the table: what is left of a template once
/// its tags and its expressions are gone is punctuation.
#[test]
fn templates_hold_no_text() {
    for (name, source) in TEMPLATES {
        let mut text = String::new();
        let mut inside = Vec::new();
        let mut rest = source.char_indices().peekable();
        while let Some((_, c)) = rest.next() {
            match (c, rest.peek().map(|n| n.1)) {
                ('{', Some('{' | '%')) => inside.push('}'),
                ('%' | '}', Some('}')) if inside.last() == Some(&'}') => {
                    rest.next();
                    inside.pop();
                }
                ('<', _) if inside.is_empty() => inside.push('>'),
                ('>', _) if inside.last() == Some(&'>') => {
                    inside.pop();
                }
                (c, _) if inside.is_empty() => text.push(c),
                _ => {}
            }
        }
        let text = ["Silene", "(ms)", "/oai", "/v1/docs"]
            .iter()
            .fold(text, |text, known| text.replace(known, ""));
        let words: Vec<&str> = text
            .split(|c: char| !c.is_alphabetic())
            .filter(|w| !w.is_empty())
            .collect();
        assert!(words.is_empty(), "{name}: {words:?}");
    }
}

/// What people who know their trade, and not computing, should never read.
const JARGON: &[&str] = &[
    "api",
    "oai",
    "oai-pmh",
    "sru",
    "json",
    "xml",
    "mapping",
    "schéma",
    "schema",
    "token",
    "jeton",
    "port",
    "http",
    "https",
    "url",
    "html",
    "toml",
    "sqlite",
    "proxy",
    "endpoint",
    "parser",
    "metadata",
    "métadonnée",
    "métadonnées",
    "backend",
    "cookie",
    "localhost",
    "dns",
    "ssl",
    "tls",
    "timeout",
    "encodage",
    "encoding",
    "synchronisation",
    "sync",
    "moissonnage",
    "harvesting",
    "payload",
    "string",
    "null",
    "regex",
];

#[test]
fn simple_pages_hold_no_jargon() {
    for (key, french, english) in WORDS.iter().filter(|w| !w.0.starts_with("x.")) {
        for text in [french, english] {
            let lower = text.to_lowercase();
            let words = lower.split(|c: char| !c.is_alphanumeric() && c != '-');
            for word in words {
                assert!(!JARGON.contains(&word), "{key}: {word}");
            }
        }
    }
    for code in silene_sources::failure::Code::ALL {
        for lang in [
            silene_sources::failure::Lang::Fr,
            silene_sources::failure::Lang::En,
        ] {
            let lower = code.text(lang).to_lowercase();
            for word in lower.split(|c: char| !c.is_alphanumeric() && c != '-') {
                assert!(!JARGON.contains(&word), "{}: {word}", code.name());
            }
        }
    }
}

#[test]
fn a_missing_text_shows() {
    assert_eq!(say(Language::French, "nothing", &[]), "⟦nothing⟧");
}
