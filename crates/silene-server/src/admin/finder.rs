//! From what `silene-sources` found to what the assistant keeps and asks.

use super::{
    draft::{self, Draft, Found, Openness, Shelf},
    looks::Sample,
    view::{Fields, Page},
};
use crate::Language;
use minijinja::{Value, context};
use silene_model::Domain;
use silene_policy::Policy;
use silene_sources::{
    config::Source,
    detect::{Findings, Public, State, detect, examine as look_inside},
    failure::{Failure, Lang},
    profiles::Access,
    software::{self, Account},
};

/// A column of a table, as Silene proposes to read it.
#[derive(Debug, Clone, Default)]
pub struct Guess {
    pub column: String,
    pub target: String,
    pub doubtful: bool,
    pub examples: Vec<String>,
}

fn lang(language: Language) -> Lang {
    match language {
        Language::French => Lang::Fr,
        Language::English => Lang::En,
    }
}

/// What to do so that Silene can read this software.
pub fn advice(id: &str, language: Language) -> Option<&'static str> {
    software::by_id(id).map(|s| s.advice(lang(language)))
}

/// The request for access, ready to send.
pub fn letter(id: &str, language: Language) -> Option<String> {
    software::access_request(id, lang(language))
}

fn account(account: Account) -> draft::Account {
    match account {
        Account::Password => draft::Account::Password,
        Account::Key => draft::Account::Key,
        Account::UserAndKey => draft::Account::UserAndKey,
    }
}

/// Finds what the person gave, and writes it in the draft.
pub fn find(key: &str, draft: &mut Draft, access: &Access<'_>) {
    let found = detect(&draft.typed, draft.internal, access);
    draft.found = Some(match found.state {
        State::Ready => Found::Ready,
        State::NeedsAccount(kind) => Found::NeedsAccount(account(kind)),
        State::ConfirmInternal => Found::ConfirmInternal,
        State::Closed => Found::Closed,
        State::Nothing(code) => Found::Nothing(code.name().to_owned()),
    });
    let named = found.software.map(|s| match &found.version {
        Some(version) => format!("{} {version}", s.name),
        None => s.name.to_owned(),
    });
    draft.software = named.or(found.form.map(str::to_owned));
    draft.software_id = found.software.map(|s| s.id.to_owned());
    draft.open = match found.public {
        Public::Yes => Openness::Yes,
        Public::Ask => Openness::Ask,
        Public::No => Openness::No,
    };
    draft.evidence = found.evidence;
    draft
        .evidence
        .extend(found.failures.iter().map(ToString::to_string));
    if let Some(connection) = found.connection {
        let domain = found.software.and_then(|s| s.domain);
        draft.connect(key, String::new(), domain.unwrap_or_default(), connection);
    }
    if found.state == State::Ready {
        Examined(found.findings).fill(draft);
    }
}

/// What a source says of itself, with its columns when it is a table.
pub struct Examined(Findings);

/// Opens the source, with its account if it has one.
pub fn examine(source: &Source, access: &Access<'_>) -> Result<Examined, Failure> {
    look_inside(&source.connection, source.mapping.as_ref(), access).map(Examined)
}

impl Examined {
    pub fn columns(&self) -> Vec<Guess> {
        Vec::new()
    }

    pub fn fill(self, draft: &mut Draft) {
        let found = self.0;
        draft.examined = true;
        draft.records = found.records;
        draft.shelves = found
            .collections
            .into_iter()
            .map(|c| Shelf {
                key: Some(c.key),
                label: c.label,
                count: c.count,
            })
            .collect();
        if let Some(source) = &mut draft.source {
            if let Some(name) = found.institution {
                source.name = name;
            }
            if let Some(domain) = found.domain {
                set_trade(source, domain);
            }
            draft.trade_known = source.domain != Domain::General;
        }
    }
}

/// The trade decides what is risky: the proposal starts again from it.
pub fn set_trade(source: &mut Source, domain: Domain) {
    if source.domain != domain {
        source.domain = domain;
        source.policy = Policy::proposed(domain);
    }
}

pub fn columns_page(_: &Page, _: &Source, sample: &Sample) -> Value {
    let guesses: Vec<Value> = sample
        .doubts()
        .map(|g| context!(column => &g.column, target => &g.target, examples => &g.examples))
        .collect();
    context!(guesses)
}

pub fn take_columns(_: &mut Source, _: &Fields) {}

/// Every column with its reading, for the expert mode.
pub fn all_columns(_: &Page, _: &Source) -> Value {
    Value::from(Vec::<Value>::new())
}
