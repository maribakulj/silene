//! A search index asked at each visit, instead of being copied.
//!
//! Nothing is kept here, so the engine itself must leave out what the public
//! may not see: the publication rules go into every question, whatever is
//! counted included. A source whose rules cannot be put that way is refused.
//! Each record then passes the policy like any other. Words are only looked
//! for, and values only counted, in fields the policy approves: otherwise the
//! number of results would tell what the page does not.

mod elastic;
mod solr;

use crate::config::{Kind, Source};
use crate::failure::{Code, Failure};
use crate::http::{Client, Network};
use crate::profiles::Access;
use crate::search::Index;
use crate::sync::{placed, today};
use silene_formats::mapping::{Mapping, Target, apply};
use silene_formats::names::{direct_id, direct_record_id};
use silene_formats::table::Row;
use silene_model::{SourceRecord, Visibility};
use silene_policy::{Context, Policy, PublicRecord, Published, Selector, Withheld};
use silene_store::{Facet, FacetValue, Hit, MAX_DEPTH, Page, Query, Sort, rfc3339};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use url::Url;

/// A rule on more values than this is not put in a question.
const MAX_VALUES: usize = 1000;
/// The values the rules were made from are read again after this time.
const RULES_LAST: Duration = Duration::from_secs(300);
const MAX_WORDS: usize = 64;
const MAX_AT_ONCE: usize = 8;

/// The column that answers for each facet: the first that is mapped,
/// approved, and exact in the engine.
const FACETS: &[(Facet, &[Target])] = &[
    (Facet::Type, &[Target::Type]),
    (Facet::Collection, &[Target::Collection]),
    (Facet::Maker, &[Target::Creator, Target::Photographer]),
    (Facet::Subject, &[Target::Subject]),
    (Facet::Material, &[Target::Material]),
    (Facet::Technique, &[Target::Technique]),
    (
        Facet::Place,
        &[
            Target::CreationPlace,
            Target::PublicationPlace,
            Target::CapturePlace,
        ],
    ),
    (Facet::Language, &[Target::Language]),
];

/// How the engine holds the exact values of a column.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Exact {
    name: String,
    form: Form,
    /// Solr sorts on nothing else.
    single: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    Text,
    Number,
    Date,
}

/// What the engine says of a column.
#[derive(Debug, Clone, Default)]
struct About {
    /// It holds words that can be looked for.
    searched: bool,
    exact: Option<Exact>,
}

#[derive(Debug, Clone, PartialEq)]
enum Clause {
    /// One of these values, exactly.
    Any(Exact, Vec<String>),
    /// None of these values.
    None(Exact, Vec<String>),
    /// Nothing at all in this column.
    Empty(String),
    Filled(String),
    Either(Vec<Clause>),
    /// Years, both included.
    From(Exact, i32),
    To(Exact, i32),
}

/// One question, in no engine's language.
#[derive(Debug, Default)]
struct Ask<'a> {
    words: Option<&'a str>,
    title: Option<&'a str>,
    searched: &'a [String],
    titles: &'a [String],
    /// What the policy lets out, and the visitor's years.
    scope: Vec<Clause>,
    /// The visitor's choices, set aside to count their own facet.
    chosen: Vec<(Facet, Clause)>,
    counted: Vec<(Facet, Exact)>,
    facet_size: u32,
    /// Then by relevance.
    sort: Option<(Exact, bool)>,
    offset: u32,
    limit: u32,
}

#[derive(Debug, Default)]
struct Found {
    total: u64,
    /// The engine's own key, and the fields.
    rows: Vec<(String, Row)>,
    counts: BTreeMap<Facet, Vec<(String, u64)>>,
}

/// What the engine must be asked, and how it is told apart.
trait Engine: Send + Sync {
    /// What it knows of these columns. Those it does not name are left out.
    fn about(&self, columns: &[&str]) -> Result<BTreeMap<String, About>, Failure>;
    /// Every value of a column, or `None` when there are too many.
    fn values(&self, column: &Exact) -> Result<Option<Vec<String>>, Failure>;
    fn ask(&self, ask: &Ask<'_>) -> Result<Found, Failure>;
    /// Where the engine keeps its own key.
    fn own_key(&self) -> Exact;
    /// The records under that key of the engine's own.
    fn keyed(&self, key: &str, scope: &[Clause]) -> Result<Found, Failure>;
}

/// How an engine is reached: its index, and the search the operator set.
struct Reach {
    client: Client,
    index: Url,
    only: Option<String>,
    /// Only what is mapped is asked for.
    columns: Vec<String>,
}

type Rules = Arc<Vec<Clause>>;

pub struct Direct {
    source: Source,
    mapping: Mapping,
    engine: Box<dyn Engine>,
    about: BTreeMap<String, About>,
    searched: Vec<String>,
    titles: Vec<String>,
    facets: Vec<(Facet, Exact)>,
    sorts: Vec<(Sort, Exact, bool)>,
    years: Option<(Exact, Exact)>,
    keys: Vec<Exact>,
    rules: RwLock<(Instant, Rules)>,
    /// The policy's, as they are now: one more must not wait for the engine.
    hidden: RwLock<BTreeSet<String>>,
    /// Questions under way.
    asked: AtomicUsize,
}

/// Held while a question is under way.
struct Turn<'a>(&'a AtomicUsize);

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl std::fmt::Debug for Direct {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Direct").field(&self.source.key).finish()
    }
}

impl Direct {
    /// Looks at the engine and at the rules: slow, and to do again when either
    /// changes.
    pub fn open(source: &Source, access: &Access<'_>) -> Result<Self, Failure> {
        let mapping = source.mapping.clone();
        let mapping = mapping.ok_or(Code::MappingNeeded)?;
        let network = Network {
            // Visitors are waiting, and the engine is the institution's own.
            pace_ms: 0,
            retries: 0,
            timeout_s: access.network.timeout_s.min(5),
            answer_s: access.network.answer_s.min(10),
            ..access.network.clone()
        };
        let access = Access {
            network: &network,
            ..*access
        };
        let columns: Vec<String> = mapping
            .columns
            .iter()
            .filter(|(name, column)| is_plain(name) && column.target != Target::Ignore)
            .map(|(name, _)| name.clone())
            .collect();
        let (client, index) = Index::new(&source.connection, None, &access)?.reach()?;
        let reach = Reach {
            client,
            index,
            only: source.connection.options.query.clone(),
            columns: columns.clone(),
        };
        let engine: Box<dyn Engine> = match source.connection.kind {
            Kind::Elasticsearch | Kind::Opensearch => Box::new(elastic::Elastic(reach)),
            Kind::Solr => Box::new(solr::Solr::new(reach)?),
            _ => return Err(Failure::new(Code::BadConfiguration, "not a search index")),
        };
        let names: Vec<&str> = columns.iter().map(String::as_str).collect();
        let about = engine.about(&names)?;
        let mut this = Self {
            source: source.clone(),
            mapping,
            engine,
            about,
            searched: Vec::new(),
            titles: Vec::new(),
            facets: Vec::new(),
            sorts: Vec::new(),
            years: None,
            keys: Vec::new(),
            rules: RwLock::new((Instant::now(), Rules::default())),
            hidden: RwLock::new(source.policy.hidden.clone()),
            asked: AtomicUsize::new(0),
        };
        this.keys = this.key_columns()?;
        this.rules = RwLock::new((Instant::now(), Arc::new(this.read_rules()?)));
        this.offer();
        Ok(this)
    }

    pub fn key(&self) -> &str {
        &self.source.key
    }

    /// Hides these records and no other, from the next question on.
    pub fn hide(&self, records: BTreeSet<String>) {
        *self.hidden.write().unwrap_or_else(PoisonError::into_inner) = records;
    }

    fn hidden(&self) -> BTreeSet<String> {
        let hidden = self.hidden.read().unwrap_or_else(PoisonError::into_inner);
        hidden.clone()
    }

    /// Whether this is the address of a record of its own, there or not.
    pub fn names(&self, id: &str) -> bool {
        direct_record_id(&self.source.key, id).is_some()
    }

    /// What a visitor may choose among.
    pub fn facets(&self) -> Vec<Facet> {
        let own = [Facet::Source, Facet::Domain, Facet::Kind];
        own.into_iter()
            .chain(self.facets.iter().map(|f| f.0))
            .collect()
    }

    pub fn sorts(&self) -> Vec<Sort> {
        let own = self.sorts.iter().map(|s| s.0);
        std::iter::once(Sort::Relevance).chain(own).collect()
    }

    /// Whether years can be asked for.
    pub fn has_years(&self) -> bool {
        self.years.is_some()
    }

    fn columns(&self, wanted: Target) -> impl Iterator<Item = &String> {
        let all = self.mapping.columns.iter();
        all.filter(move |(_, c)| c.target == wanted)
            .map(|(name, _)| name)
    }

    fn exact(&self, column: &str) -> Option<&Exact> {
        self.about.get(column)?.exact.as_ref()
    }

    /// The columns an identifier may come from, as the mapping makes it.
    fn key_columns(&self) -> Result<Vec<Exact>, Failure> {
        let mut names: Vec<_> = self.columns(Target::Id).collect();
        if names.is_empty() {
            names.extend(self.columns(Target::Inventory));
            names.extend(self.columns(Target::CallNumber));
        }
        let exact = |name: &String| {
            let found = self.exact(name).cloned();
            found.ok_or_else(|| Failure::new(Code::NotSearchable, name.clone()))
        };
        names.into_iter().map(exact).collect()
    }

    /// What this row alone would become, were it public.
    fn probe(&self, column: &str, value: &str) -> SourceRecord {
        let row: Row = vec![(column.to_owned(), vec![value.to_owned()])];
        let mut found = apply(&row, &self.mapping);
        "x".clone_into(&mut found.record.id);
        found
    }

    /// Whether the public sees anything of this value.
    fn shows(&self, column: &str, value: &str) -> bool {
        let policy = Policy {
            fields: self.source.policy.fields.clone(),
            ..Policy::default()
        };
        let seen = |mut record: SourceRecord| {
            record.visibility = Visibility::Public;
            decide(&policy, record)
        };
        let nothing = seen(self.probe("", ""));
        seen(self.probe(column, value)).is_some_and(|r| Some(r) != nothing)
    }

    fn offer(&mut self) {
        let approved = |name: &str, value: &str| self.shows(name, value);
        let searched = |name: &&String| self.about.get(*name).is_some_and(|a| a.searched);
        let words: Vec<String> = self
            .mapping
            .columns
            .keys()
            .filter(searched)
            .filter(|name| approved(name, "Silene"))
            .cloned()
            .collect();
        let titles: Vec<String> = self
            .columns(Target::Title)
            .filter(|name| words.contains(name))
            .cloned()
            .collect();
        // One value a cell, or the engine would count "wood ; bronze".
        let whole = |name: &&String| self.mapping.columns[*name].separator.is_none();
        let first = |targets: &[Target], value: &str| {
            let names = targets.iter().flat_map(|t| self.columns(*t));
            names
                .filter(whole)
                .filter(|name| approved(name, value))
                .find_map(|name| self.exact(name).cloned())
        };
        // "School of" is in another column, which the counts would not see.
        let attributed = self.columns(Target::CreatorAttribution).next().is_some();
        let facets = FACETS
            .iter()
            .filter(|(facet, _)| !(attributed && *facet == Facet::Maker))
            .filter_map(|(facet, targets)| Some((*facet, first(targets, "fr")?)))
            .collect();

        let dated = |targets| first(targets, "1900").filter(|e| e.form != Form::Text);
        let begin = dated(&[
            Target::CreationDateBegin,
            Target::CreationDate,
            Target::PublicationDate,
            Target::CaptureDate,
        ]);
        let end = dated(&[Target::CreationDateEnd]).or_else(|| begin.clone());
        let years = begin.zip(end);
        let title = first(&[Target::Title], "Silene");
        let changed = first(&[Target::Modified], "2026-01-01").filter(|e| e.form == Form::Date);
        let sorts = [
            (Sort::Title, title, false),
            (Sort::Oldest, years.clone().map(|y| y.0), false),
            (Sort::Newest, years.clone().map(|y| y.1), true),
            (Sort::RecentlyUpdated, changed, true),
        ];
        let sorts = sorts
            .into_iter()
            .filter_map(|(sort, on, down)| Some((sort, on.filter(|e| e.single)?, down)))
            .collect();
        (self.searched, self.titles) = (words, titles);
        (self.facets, self.sorts, self.years) = (facets, sorts, years);
    }

    /// The publication rules, in values the engine holds: each is put through
    /// the policy itself, so that both always say the same.
    fn read_rules(&self) -> Result<Vec<Clause>, Failure> {
        let refuse = |why: &str| Err(Failure::new(Code::NotSearchable, why));
        let policy = &self.source.policy;
        let mut rules = Vec::new();

        let mut visibility = self.columns(Target::Visibility);
        match (visibility.next(), visibility.next()) {
            (None, _) if policy.unknown_visibility_is_public => {}
            (None, _) => return refuse("no column says what is public"),
            (Some(_), Some(_)) => return refuse("two columns say what is public"),
            (Some(column), None) => {
                let is_public = |value: &str| {
                    let found = self.probe(column, value);
                    found.visibility == Visibility::Public
                };
                let (exact, shown, hidden) = self.sort_out(column, is_public)?;
                rules.push(Clause::Any(exact.clone(), shown));
                rules.push(Clause::None(exact, hidden));
            }
        }

        // A row that names a reader is never published.
        rules.extend(self.columns(Target::Patron).cloned().map(Clause::Empty));

        let passes = |policy: Policy, column: &str, value: &str| {
            let mut found = self.probe(column, value);
            found.visibility = Visibility::Public;
            decide(&policy, found).is_some()
        };
        if policy.collections.is_some() {
            let mut any = Vec::new();
            for column in self.columns(Target::Collection) {
                let chosen = |value: &str| {
                    let policy = Policy {
                        collections: policy.collections.clone(),
                        ..Policy::default()
                    };
                    passes(policy, column, value)
                };
                let (exact, inside, _) = self.sort_out(column, chosen)?;
                any.push(Clause::Any(exact, inside));
            }
            if any.is_empty() {
                return refuse("no column holds the collection");
            }
            rules.push(Clause::Either(any));
        }
        for rule in &policy.exclusions {
            let target = match rule.selector {
                Selector::Type => Target::Type,
                Selector::Collection => Target::Collection,
                Selector::Extra { .. } => Target::Extra,
            };
            for column in self.columns(target) {
                let allowed = |value: &str| {
                    let policy = Policy {
                        exclusions: vec![rule.clone()],
                        ..Policy::default()
                    };
                    passes(policy, column, value)
                };
                let (exact, _, out) = self.sort_out(column, allowed)?;
                rules.push(Clause::None(exact, out));
            }
        }
        rules.retain(|r| !matches!(r, Clause::None(_, values) if values.is_empty()));
        Ok(rules)
    }

    /// The values of a column: those that pass, then the others.
    fn sort_out(
        &self,
        column: &str,
        passes: impl Fn(&str) -> bool,
    ) -> Result<(Exact, Vec<String>, Vec<String>), Failure> {
        let refused = || Failure::new(Code::NotSearchable, column);
        let exact = self.exact(column).ok_or_else(refused)?;
        let values = self.engine.values(exact)?.ok_or_else(refused)?;
        let (yes, no) = values.into_iter().partition(|v| passes(v));
        Ok((exact.clone(), yes, no))
    }

    /// A slow engine must not hold up the rest of Silene.
    fn turn(&self) -> Result<Turn<'_>, Failure> {
        let turn = Turn(&self.asked);
        match self.asked.fetch_add(1, Ordering::SeqCst) < MAX_AT_ONCE {
            true => Ok(turn),
            false => Err(Code::Busy.into()),
        }
    }

    /// With the records hidden one by one, or they would still be counted.
    fn scope(&self) -> Result<Vec<Clause>, Failure> {
        let mut scope = self.rules()?.to_vec();
        let hidden: Vec<String> = self.hidden().into_iter().collect();
        if hidden.is_empty() {
            return Ok(scope);
        }
        for key in &self.keys {
            let mut ids = hidden.clone();
            if key.form == Form::Number {
                ids.retain(|id| id.parse::<f64>().is_ok());
            }
            if !ids.is_empty() {
                scope.push(Clause::None(key.clone(), ids));
            }
        }
        // The engine's key only counts where the column is empty.
        let filled = self.keys.iter().map(|key| Clause::Filled(key.name.clone()));
        let by_key = Clause::None(self.engine.own_key(), hidden);
        scope.push(Clause::Either(filled.chain([by_key]).collect()));
        Ok(scope)
    }

    fn rules(&self) -> Result<Rules, Failure> {
        {
            let held = self.rules.read().unwrap_or_else(PoisonError::into_inner);
            if held.0.elapsed() < RULES_LAST {
                return Ok(held.1.clone());
            }
        }
        let new = Arc::new(self.read_rules()?);
        let mut held = self.rules.write().unwrap_or_else(PoisonError::into_inner);
        *held = (Instant::now(), new.clone());
        Ok(new)
    }

    /// Answers a question put to this source alone. Facets it does not have
    /// are left out of the answer; a filter on one is refused.
    pub fn search(&self, query: &Query) -> Result<Page, Failure> {
        let _turn = self.turn()?;
        let refuse = |what: &str| Err(Failure::new(Code::NotOffered, what));
        if query.offset.saturating_add(query.limit) > MAX_DEPTH {
            return refuse("too far");
        }
        let mut ask = Ask {
            words: said(query.text.as_deref())?,
            title: said(query.title.as_deref())?,
            searched: &self.searched,
            titles: &self.titles,
            scope: self.scope()?,
            facet_size: query.facet_size,
            offset: query.offset,
            limit: query.limit,
            ..Ask::default()
        };
        let own = self.own_values()?;
        for (facet, values) in &query.filters {
            if let Some((_, own)) = own.iter().find(|(f, _)| f == facet) {
                if !values.contains(own) {
                    return Ok(Page::default());
                }
                continue;
            }
            let Some((_, exact)) = self.facets.iter().find(|f| f.0 == *facet) else {
                return refuse(facet.name());
            };
            let clause = Clause::Any(exact.clone(), values.clone());
            ask.chosen.push((*facet, clause));
        }
        for (year, from) in [(query.from_year, true), (query.to_year, false)] {
            let Some(year) = year else { continue };
            let Some((begin, end)) = self.years.clone() else {
                return refuse("years");
            };
            ask.scope.push(match from {
                true => Clause::From(end, year),
                false => Clause::To(begin, year),
            });
        }
        let by = |sort| self.sorts.iter().find(|s| s.0 == sort);
        ask.sort = match query.sort {
            // Without words, every record is as relevant.
            Sort::Relevance if ask.words.or(ask.title).is_none() => by(Sort::Title),
            Sort::Relevance => None,
            sort => match by(sort) {
                None => return refuse("sort"),
                found => found,
            },
        }
        .map(|(_, exact, down)| (exact.clone(), *down));
        let counted = self.facets.iter();
        ask.counted = counted
            .filter(|(facet, _)| query.facets.contains(facet))
            .cloned()
            .collect();

        let found = self.engine.ask(&ask)?;
        let mut page = Page {
            total: found.total,
            hits: self.published(found.rows)?,
            facets: BTreeMap::new(),
        };
        for (facet, value) in own {
            if query.facets.contains(&facet) && found.total > 0 {
                let value = counted_value((value, found.total));
                page.facets.insert(facet, vec![value]);
            }
        }
        for (facet, values) in found.counts {
            let values = values.into_iter().map(counted_value).collect();
            page.facets.insert(facet, values);
        }
        Ok(page)
    }

    /// The record published under this address, or `None`: hidden and absent
    /// are not told apart.
    pub fn get(&self, id: &str) -> Result<Option<Published>, Failure> {
        let Some(wanted) = direct_record_id(&self.source.key, id) else {
            return Ok(None);
        };
        let _turn = self.turn()?;
        let rules = self.scope()?;
        let this = |found: Found| -> Result<Option<Published>, Failure> {
            let hits = self.published(found.rows)?.into_iter();
            Ok(hits.map(|h| h.item).find(|item| item.id == id))
        };
        for key in &self.keys {
            if key.form == Form::Number && wanted.parse::<f64>().is_err() {
                continue;
            }
            let mut scope = rules.clone();
            scope.push(Clause::Any(key.clone(), vec![wanted.clone()]));
            let ask = Ask {
                scope,
                limit: 2,
                ..Ask::default()
            };
            if let Some(item) = this(self.engine.ask(&ask)?)? {
                return Ok(Some(item));
            }
        }
        // A row whose own column is empty goes by the engine's key.
        this(self.engine.keyed(&wanted, &rules)?)
    }

    /// The same for every record of a source.
    fn own_values(&self) -> Result<[(Facet, String); 3], Failure> {
        let record = placed(self.probe("", ""), &self.source).record;
        let name = |value: serde_json::Result<serde_json::Value>| match value {
            Ok(serde_json::Value::String(name)) => Ok(name),
            _ => Err(Failure::new(Code::BadConfiguration, "domain")),
        };
        Ok([
            (Facet::Source, self.source.key.clone()),
            (Facet::Domain, name(serde_json::to_value(record.domain))?),
            (Facet::Kind, name(serde_json::to_value(record.kind))?),
        ])
    }

    fn published(&self, rows: Vec<(String, Row)>) -> Result<Vec<Hit>, Failure> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
        let today = today(now).ok_or_else(|| Failure::new(Code::BadConfiguration, "clock"))?;
        let context = Context { today };
        let policy = Policy {
            hidden: self.hidden(),
            ..self.source.policy.clone()
        };
        let read = |(key, row): (String, Row)| {
            let mut found = placed(apply(&row, &self.mapping), &self.source);
            if found.record.id.is_empty() {
                found.record.id = key;
            }
            let id = direct_id(&self.source.key, &found.record.id)?;
            let record = policy.apply(found, &context).published()?;
            // Nothing tells whether what it cites is public.
            let record = record.linked(|_| None, &mut Withheld::new());
            let item = Published {
                id,
                source: self.source.key.clone(),
                // Nothing keeps when it changed.
                updated: record.modified.clone().unwrap_or_else(|| rfc3339(now)),
                record,
            };
            Some(Hit {
                item,
                snippet: None,
            })
        };
        Ok(rows.into_iter().filter_map(read).collect())
    }
}

fn decide(policy: &Policy, record: SourceRecord) -> Option<PublicRecord> {
    let context = Context { today: today(0)? };
    policy.apply(record, &context).published()
}

fn counted_value((value, count): (String, u64)) -> FacetValue {
    FacetValue {
        label: value.clone(),
        value,
        count,
    }
}

/// What a visitor typed, if anything.
fn said(text: Option<&str>) -> Result<Option<&str>, Failure> {
    let text = text.map(str::trim).filter(|t| !t.is_empty());
    match text {
        Some(t) if t.split_whitespace().count() > MAX_WORDS => {
            Err(Failure::new(Code::NotOffered, "too many words"))
        }
        text => Ok(text),
    }
}

/// A name that means itself alone in the language of both engines.
fn is_plain(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['_', '-', '.'])
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || "_-.@".contains(c))
}
