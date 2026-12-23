//! Which candidates may be the one the catalogue means, and why. Every reason
//! is told to the person who decides; nothing here is a score out of a hat.
//!
//! "Strong" is kept for what a careful cataloguer would accept at a glance:
//! the name and the years of a life, and nobody else who fits.

use super::{
    Authority, Slot,
    names::{Agreement, NameFit, Years, bare, fit, life, words},
};
use serde::{Deserialize, Serialize};
use silene_model::{AgentKind, Match, Role};
use std::cmp::Reverse;

/// What the published records say of what a term names.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Known {
    pub names: Vec<String>,
    pub kind: AgentKind,
    pub born: Option<Years>,
    pub died: Option<Years>,
    /// When the works they made were made.
    pub active: Option<Years>,
    pub roles: Vec<Role>,
    /// The addresses the sources give.
    pub ids: Vec<String>,
    /// What the catalogue says a place is in: "Lyon (France)".
    pub within: Vec<String>,
    pub point: Option<(f64, f64)>,
    /// The records give this one name lives that cannot be one.
    pub several: bool,
    /// Some records that cite it: public identifier and title.
    pub examples: Vec<(String, String)>,
}

/// What an authority says of one of its entries.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    pub iri: String,
    pub label: String,
    /// Its other names.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
    pub kind: AgentKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub born: Option<Years>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub died: Option<Years>,
    /// Trades, in the authority's words.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub trades: Vec<String>,
    /// What it is, in a sentence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The regions and country around a place, or the broader terms.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub within: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub point: Option<(f64, f64)>,
    /// Its addresses in the other authorities.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub same: Vec<String>,
}

/// Why a candidate is, or is not, the one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum Reason {
    /// The catalogue's name and the authority's.
    Name { fit: NameFit, theirs: String },
    /// Years of birth, ours and theirs.
    Birth {
        fit: Agreement,
        ours: Years,
        theirs: Years,
    },
    Death {
        fit: Agreement,
        ours: Years,
        theirs: Years,
    },
    /// The source already gives this address, and the authority links to it.
    SharedId { iri: String },
    /// The source gives another address of the same authority as this one.
    OtherId { iri: String },
    /// A person here, a group there.
    OtherKind,
    /// Too young to have made the works, which date from then.
    BornAfter { works: Years },
    /// The works were made after their death.
    DiedBefore { works: Years },
    /// A trade that goes with what they did.
    Trade { theirs: String },
    /// The place is in what the catalogue says it is in.
    Within { theirs: String },
    /// Close to the point the catalogue gives.
    Nearby,
    /// Hundreds of kilometres from it.
    FarAway,
    /// The AAT keeps it elsewhere: an object for a material.
    OtherBranch { theirs: String },
    /// Silene's own table has this very word.
    Table,
    /// The term says several things, each in Silene's own table.
    Parts,
}

/// How far a proposal can be trusted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    /// Nothing fits.
    Nothing,
    /// One may be it: to be checked.
    Possible,
    /// Several may be it.
    Ambiguous,
    /// The first is it, as far as the two sides say.
    Strong,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Candidate {
    /// What accepting it writes: one link, or one for each part of a term.
    pub matches: Vec<Match>,
    pub entry: Entry,
    pub reasons: Vec<Reason>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Proposal {
    pub standing: Standing,
    /// The likeliest first.
    pub candidates: Vec<Candidate>,
    /// Those of the same name that something contradicts, with what.
    pub excluded: Vec<Candidate>,
    /// The authority has more under this name than it was asked for.
    pub more: bool,
}

struct Weighed {
    candidate: Candidate,
    excluded: bool,
    /// Something speaks against it, without excluding it.
    doubtful: bool,
    shared: bool,
    name: NameFit,
    exact: u8,
    near: u8,
    support: u8,
}

impl Weighed {
    fn rank(&self) -> impl Ord + use<> {
        (
            Reverse(self.shared),
            self.doubtful,
            Reverse(self.exact),
            Reverse(self.near),
            Reverse(self.name),
            Reverse(self.support),
        )
    }
}

/// The words that name a trade, by what they do in the catalogue.
const TRADES: &[(&[Role], &[&str])] = &[
    (&[Role::Photographer], &["photogra", "fotogra"]),
    (
        &[Role::Creator, Role::Contributor],
        &[
            "artis",
            "peint",
            "paint",
            "maler",
            "grav",
            "engrav",
            "etch",
            "printm",
            "sculpt",
            "bildhau",
            "zeichn",
            "draft",
            "draught",
            "dessin",
            "illustr",
            "lithogr",
            "archite",
            "photogra",
            "fotogra",
            "ecriv",
            "writer",
            "auteur",
            "author",
            "schrift",
            "poet",
            "dichter",
            "compos",
            "kompon",
            "design",
            "goldsm",
            "orfevr",
            "ceram",
            "historian",
            "historien",
            "journalis",
        ],
    ),
    (
        &[Role::Publisher, Role::Printer],
        &[
            "publish", "edit", "verleg", "print", "imprim", "druck", "librair", "booksel",
        ],
    ),
];

/// How far apart two authorities may put one birth.
const DISPUTED: i32 = 15;
/// A maker is not at work before this age.
const YOUNGEST: i32 = 10;
/// How long after a death a work may still be dated.
const POSTHUMOUS: i32 = 3;

fn weigh(slot: Slot, known: &Known, names: &[Vec<String>], entry: Entry) -> Option<Weighed> {
    let mut reasons = Vec::new();
    let (mut excluded, mut doubtful) = (false, known.several);
    let shared = entry.same.iter().chain([&entry.iri]).find_map(|iri| {
        let (_, iri) = Authority::of(iri)?;
        known.ids.contains(&iri).then_some(iri)
    });
    let theirs = std::iter::once(&entry.label).chain(&entry.names);
    let name = theirs
        .filter_map(|n| {
            let their = words(&bare(n).0);
            let best = names.iter().filter_map(|our| fit(our, &their)).max()?;
            Some((best, n))
        })
        // The first of equals: the authority's own preference.
        .reduce(|a, b| if b.0 > a.0 { b } else { a });
    if name.is_none() && shared.is_none() {
        return None;
    }
    if let Some((fit, theirs)) = name {
        reasons.push(Reason::Name {
            fit,
            theirs: theirs.clone(),
        });
    }
    match &shared {
        Some(iri) => reasons.push(Reason::SharedId { iri: iri.clone() }),
        None => {
            let other = known.ids.iter().find(|ours| {
                let of = Authority::of(ours).map(|(a, _)| a);
                of.is_some()
                    && entry
                        .same
                        .iter()
                        .any(|t| Authority::of(t).map(|(a, _)| a) == of)
            });
            if let Some(iri) = other {
                doubtful = true;
                reasons.push(Reason::OtherId { iri: iri.clone() });
            }
        }
    }
    let (mut exact, mut near, mut support) = (0, 0, 0);
    let mut against = Vec::new();
    match slot {
        Slot::Agent => {
            if matches!(
                (known.kind, entry.kind),
                (AgentKind::Person, AgentKind::Group) | (AgentKind::Group, AgentKind::Person)
            ) {
                excluded = true;
                reasons.push(Reason::OtherKind);
            }
            for (birth, ours, theirs) in [
                (true, known.born, entry.born),
                (false, known.died, entry.died),
            ] {
                let (Some(ours), Some(theirs)) = (ours, theirs) else {
                    continue;
                };
                let fit = ours.agrees(theirs);
                match fit {
                    Agreement::Exact => exact += 1,
                    Agreement::Near => near += 1,
                    Agreement::Contradicts => against.push(ours.gap(theirs)),
                }
                reasons.push(match birth {
                    true => Reason::Birth { fit, ours, theirs },
                    false => Reason::Death { fit, ours, theirs },
                });
            }
            // Historians differ on a birth when nobody wrote it down. With the
            // very year of the death, a few years do not make another person;
            // a person looks, all the same.
            match against[..] {
                [] => {}
                [gap] if exact == 1 && gap <= DISPUTED => doubtful = true,
                _ => excluded = true,
            }
            if let Some(works) = known.active {
                if entry.born.is_some_and(|b| works.to < b.from + YOUNGEST) {
                    // A manufacture is founded again under another name.
                    match entry.kind {
                        AgentKind::Group => doubtful = true,
                        _ => excluded = true,
                    }
                    reasons.push(Reason::BornAfter { works });
                } else if entry.died.is_some_and(|d| works.from > d.to + POSTHUMOUS) {
                    // A plate is printed again, a bronze cast again.
                    doubtful |= exact < 2;
                    reasons.push(Reason::DiedBefore { works });
                }
            }
            if let Some(trade) = trade(&known.roles, &entry) {
                support += 1;
                reasons.push(Reason::Trade { theirs: trade });
            }
        }
        Slot::Place => {
            let inside = entry.within.iter().find(|w| {
                let their = words(w);
                known.within.iter().any(|our| words(our) == their)
            });
            if let Some(theirs) = inside {
                exact += 1;
                reasons.push(Reason::Within {
                    theirs: theirs.clone(),
                });
            }
            if let (Some(ours), Some(theirs)) = (known.point, entry.point) {
                let apart = (ours.0 - theirs.0).abs().max((ours.1 - theirs.1).abs());
                if apart < 0.3 {
                    exact += 1;
                    reasons.push(Reason::Nearby);
                } else if apart > 5.0 {
                    // In between, the middle of a country or of a region.
                    excluded = true;
                    reasons.push(Reason::FarAway);
                }
            }
        }
        Slot::Type | Slot::Material | Slot::Technique => {
            let branch = entry.within.iter().find(|w| w.ends_with(" Facet"));
            let right: &[&str] = match slot {
                Slot::Type => &["Objects Facet"],
                Slot::Material => &["Materials Facet"],
                _ => &["Activities Facet"],
            };
            if let Some(theirs) = branch.filter(|b| !right.contains(&b.as_str())) {
                excluded = true;
                reasons.push(Reason::OtherBranch {
                    theirs: theirs.clone(),
                });
            }
        }
        Slot::Subject => {}
    }
    let matches = vec![Match {
        iri: entry.iri.clone(),
        label: Some(entry.label.clone()),
        part: false,
    }];
    Some(Weighed {
        shared: shared.is_some(),
        name: name.map_or(NameFit::Part, |(fit, _)| fit),
        candidate: Candidate {
            matches,
            entry,
            reasons,
        },
        excluded,
        doubtful,
        exact,
        near,
        support,
    })
}

fn trade(roles: &[Role], entry: &Entry) -> Option<String> {
    let mut said = entry.trades.iter().chain(&entry.note);
    said.find(|theirs| {
        let theirs = words(theirs);
        TRADES.iter().any(|(of, stems)| {
            roles.iter().any(|r| of.contains(r))
                && stems
                    .iter()
                    .any(|s| theirs.iter().any(|w| w.starts_with(s)))
        })
    })
    .cloned()
}

/// Sorts what an authority answered.
pub(super) fn judge(slot: Slot, known: &Known, entries: Vec<Entry>, more: bool) -> Proposal {
    let names: Vec<Vec<String>> = known
        .names
        .iter()
        .map(|n| words(&split(slot, n).0))
        .collect();
    let mut seen = std::collections::HashSet::new();
    let mut weighed: Vec<Weighed> = entries
        .into_iter()
        .filter(|e| seen.insert(e.iri.clone()))
        .filter_map(|e| weigh(slot, known, &names, e))
        .collect();
    weighed.sort_by_key(Weighed::rank);
    let (excluded, plausible): (Vec<_>, Vec<_>) = weighed.into_iter().partition(|w| w.excluded);

    let standing = match &plausible[..] {
        [] => Standing::Nothing,
        [first, others @ ..] if strong(slot, first, others, more) => Standing::Strong,
        [_] => Standing::Possible,
        _ => Standing::Ambiguous,
    };
    let candidates = |of: Vec<Weighed>| of.into_iter().map(|w| w.candidate).collect();
    Proposal {
        standing,
        candidates: candidates(plausible),
        excluded: candidates(excluded),
        more,
    }
}

fn strong(slot: Slot, first: &Weighed, others: &[Weighed], more: bool) -> bool {
    if first.doubtful {
        return false;
    }
    if first.shared {
        return !others.iter().any(|o| o.shared);
    }
    let same_name = |w: &Weighed| w.name >= NameFit::Initials;
    match slot {
        // Both years of a life, and nobody else with them.
        Slot::Agent if first.exact == 2 => !others.iter().any(|o| o.exact == 2),
        // One year, the very name, and nobody else of that name.
        Slot::Agent if first.exact == 1 && first.near == 0 => {
            first.name == NameFit::Same && !more && !others.iter().any(same_name)
        }
        Slot::Place if first.exact > 0 => {
            // The city, and the district around it: only a namesake of another
            // country is no doubt.
            let around = &first.candidate.entry.within;
            let elsewhere = |o: &Weighed| {
                let theirs = &o.candidate.entry.within;
                o.exact == 0 && !theirs.is_empty() && !theirs.iter().any(|w| around.contains(w))
            };
            let rival = |o: &Weighed| same_name(o) && !elsewhere(o);
            first.name == NameFit::Same && !more && !others.iter().any(rival)
        }
        _ => false,
    }
}

/// Written before a name, and never by an authority.
const TITLES: &[&str] = &[
    "dr", "prof", "sir", "dame", "lord", "lady", "capt", "captain", "col", "gen", "rev", "mr",
    "mrs", "mme", "mlle", "frau", "herr",
];

/// A name, and what the catalogue adds to it: "Lyon, France" is Lyon.
pub(super) fn split(slot: Slot, name: &str) -> (String, String) {
    let (mut name, mut rest) = bare(name);
    if slot == Slot::Agent
        && let Some((first, others)) = name.split_once(' ')
        && TITLES.contains(&first.trim_end_matches('.').to_lowercase().as_str())
        && others.contains(' ')
    {
        name = others.to_owned();
    }
    match name.split_once(',') {
        Some((place, region)) if slot == Slot::Place => {
            rest = format!("{region},{rest}");
            (place.trim().to_owned(), rest)
        }
        _ => (name, rest),
    }
}

/// What the text beside a name says: "(1802-1885)", "(France)".
pub(super) fn aside(slot: Slot, name: &str, known: &mut Known) {
    let (_, rest) = split(slot, name);
    match slot {
        Slot::Agent if known.born.is_none() && known.died.is_none() => {
            (known.born, known.died) = life(&rest);
        }
        Slot::Place => {
            let parts = rest.split([',', '(', ')', '[', ']', ';']);
            let parts = parts.map(str::trim).filter(|p| !p.is_empty());
            known.within.extend(parts.map(str::to_owned));
        }
        _ => {}
    }
}
