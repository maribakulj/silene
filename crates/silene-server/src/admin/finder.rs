//! From what `silene-sources` found to what the assistant keeps and asks.

use super::draft::{self, Draft, Found, Openness, Shelf};
use crate::Language;
use silene_formats::{
    mapping::{Confidence, Proposal, suggest},
    table::Row,
};
use silene_model::Domain;
use silene_policy::Policy;
use silene_sources::{
    config::Source,
    connector::Collection,
    detect::{Findings, Public, State, detect, examine as look_inside},
    failure::{Code, Failure, Lang},
    guidance::{self, Guidance},
    profiles::Access,
    software::{self, Account},
};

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

/// The steps to follow in the software, and the request ready to send.
pub fn guidance(draft: &Draft, language: Language) -> Guidance {
    let walled = Code::BotProtection.name();
    let walled = matches!(&draft.found, Some(Found::Nothing(code)) if code == walled);
    let state = walled.then_some(State::Nothing(Code::BotProtection));
    let software = draft.software_id.as_deref().and_then(software::by_id);
    guidance::guidance(software, state, lang(language))
}

fn account(account: Account) -> draft::Account {
    match account {
        Account::Password => draft::Account::Password,
        Account::Key => draft::Account::Key,
        Account::UserAndKey => draft::Account::UserAndKey,
    }
}

/// Finds what the person gave, writes it in the draft, and returns the first
/// rows when it is a table.
pub fn find(key: &str, draft: &mut Draft, access: &Access<'_>) -> Vec<Row> {
    let found = detect(&draft.typed, draft.internal, access);
    draft.found = Some(match found.state {
        State::Ready => Found::Ready,
        State::NeedsAccount(kind) => Found::NeedsAccount(account(kind)),
        State::Choose => Found::Choose,
        State::ConfirmInternal => Found::ConfirmInternal,
        State::Closed => Found::Closed,
        State::Nothing(code) => Found::Nothing(code.name().to_owned()),
    });
    let named = found.software.map(|s| match &found.version {
        // "25.11.05.000" is 25.11 for those who use it.
        Some(version) => {
            let short: Vec<&str> = version.split('.').take(2).collect();
            format!("{} {}", s.name, short.join("."))
        }
        None => s.name.to_owned(),
    });
    draft.software = named.or(found
        .form
        // Said by the photographs themselves.
        .filter(|f| *f != "Photo")
        .map(str::to_owned));
    draft.software_id = found.software.map(|s| s.id.to_owned());
    draft.open = match found.public {
        Public::Yes => Openness::Yes,
        Public::Ask => Openness::Ask,
        Public::No => Openness::No,
    };
    draft.elsewhere = found.elsewhere.map(String::from);
    draft.evidence = found.evidence;
    draft
        .evidence
        .extend(found.failures.iter().map(ToString::to_string));
    if let Some(connection) = found.connection {
        let domain = found.software.and_then(|s| s.domain);
        draft.connect(key, String::new(), domain.unwrap_or_default(), connection);
    }
    match found.state {
        State::Ready => return fill(draft, found.findings),
        State::Choose => draft.shelves = shelves(found.findings.collections),
        _ => {}
    }
    Vec::new()
}

/// Opens the source, with its account if it has one, and does the same.
pub fn examine(draft: &mut Draft, access: &Access<'_>) -> Result<Vec<Row>, Failure> {
    let Some(source) = &draft.source else {
        return Ok(Vec::new());
    };
    let found = look_inside(&source.connection, None, access)?;
    Ok(if draft.examined {
        found.rows
    } else {
        fill(draft, found)
    })
}

/// The versions of this software Silene is certified with, if any.
pub fn certified(draft: &Draft) -> Option<String> {
    let software = draft.software_id.as_deref().and_then(software::by_id)?;
    let versions = software.certified();
    (!versions.is_empty()).then(|| versions.join(", "))
}

fn shelves(found: Vec<Collection>) -> Vec<Shelf> {
    let shelf = |c: Collection| Shelf {
        key: Some(c.key),
        label: c.label,
        count: c.count,
    };
    found.into_iter().map(shelf).collect()
}

fn fill(draft: &mut Draft, found: Findings) -> Vec<Row> {
    draft.examined = true;
    draft.records = found.records;
    draft.shelves = shelves(found.collections);
    let Some(source) = &mut draft.source else {
        return Vec::new();
    };
    if found.format.is_some() {
        source.connection.options.format = found.format;
    }
    if let Some(name) = found.institution {
        source.name = name;
    }
    if let Some(domain) = found.domain {
        source.domain = domain;
        source.policy = Policy::proposed(domain);
    }
    draft.trade_known = source.domain != Domain::General;
    if let Some(proposal) = found.mapping {
        // Which lines are public is a guess on a column: a person confirms it.
        draft.open = Openness::Ask;
        draft.propose(proposal);
    }
    found.rows
}

impl Draft {
    fn propose(&mut self, mut proposal: Proposal) {
        // The draft is written on the disk: no value of the catalogue in it.
        for column in &mut proposal.columns {
            column.examples.clear();
        }
        if let Some(source) = &mut self.source {
            let mut mapping = proposal.mapping();
            mapping.domain = source.domain;
            // Left out of the mapping, they are told of in the preview.
            for column in &proposal.columns {
                if column.confidence == Confidence::None {
                    mapping.columns.remove(&column.path);
                }
            }
            source.mapping = Some(mapping);
        }
        self.proposal = Some(proposal);
    }

    /// Everything chosen for `old` that means something at the new place. What
    /// is published is still asked, with these answers.
    pub fn keep_rules(&mut self, old: &Source, rows: &[Row]) {
        self.set_trade(old.domain, rows);
        self.trade_known = true;
        let Some(source) = &mut self.source else {
            return;
        };
        if !old.name.is_empty() {
            source.name.clone_from(&old.name);
        }
        source.schedule = old.schedule.clone();
        source.policy = Policy {
            // This was said of the other place.
            unknown_visibility_is_public: false,
            ..old.policy.clone()
        };
        let (options, chosen) = (&mut source.connection.options, &old.connection.options);
        options.parts.clone_from(&chosen.parts);
        let there = |set: &String| self.shelves.iter().any(|s| s.key.as_ref() == Some(set));
        if options.sets.is_empty() && chosen.sets.iter().all(there) {
            options.sets.clone_from(&chosen.sets);
        }
    }

    /// The trade decides what is risky, and how columns are understood: the
    /// proposal starts again from it.
    pub fn set_trade(&mut self, domain: Domain, rows: &[Row]) {
        let Some(source) = &mut self.source else {
            return;
        };
        if source.domain == domain {
            return;
        }
        source.domain = domain;
        source.policy = Policy::proposed(domain);
        if let Some(mapping) = &mut source.mapping {
            mapping.domain = domain;
        }
        if self.proposal.is_some() {
            self.propose(suggest(rows, Some(domain)));
        }
    }
}
