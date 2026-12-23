//! What a visitor may ask, read strictly: an unknown or misspelt parameter is
//! an error, not a search that silently ignores it.

use crate::{answer::Problem, state::Language};
use silene_store::{Facet, MAX_DEPTH, Query, Sort};

const MAX_TEXT: usize = 512;
const MAX_VALUES: usize = 10;
pub(crate) const PAGE_SIZE: u32 = 20;
const FACET_SIZE: u32 = 20;

/// The parameters of an address, in order.
#[derive(Debug, Clone, Default)]
pub(crate) struct Params(pub Vec<(String, String)>);

impl Params {
    pub fn read(query: &str, allowed: &[&str]) -> Result<Self, Problem> {
        let mut out = Vec::new();
        for (name, value) in form_urlencoded::parse(query.as_bytes()) {
            if !allowed.contains(&name.as_ref()) {
                return Err(Problem::parameter(
                    &name,
                    format!(
                        "Not a parameter of this address. Known: {}.",
                        allowed.join(", ")
                    ),
                ));
            }
            if value.chars().count() > MAX_TEXT {
                return Err(Problem::parameter(
                    &name,
                    format!("At most {MAX_TEXT} characters."),
                ));
            }
            if !value.trim().is_empty() {
                out.push((name.into_owned(), value.trim().to_owned()));
            }
        }
        Ok(Self(out))
    }

    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        self.0
            .iter()
            .filter(move |(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn one(&self, name: &str) -> Result<Option<&str>, Problem> {
        let mut values = self.0.iter().filter(|(n, _)| n == name);
        let first = values.next().map(|(_, v)| v.as_str());
        if values.next().is_some() {
            return Err(Problem::parameter(name, "Given more than once."));
        }
        Ok(first)
    }

    pub fn number<T: std::str::FromStr + PartialOrd + std::fmt::Display>(
        &self,
        name: &str,
        range: std::ops::RangeInclusive<T>,
    ) -> Result<Option<T>, Problem> {
        let Some(text) = self.one(name)? else {
            return Ok(None);
        };
        match text.parse::<T>() {
            Ok(n) if range.contains(&n) => Ok(Some(n)),
            _ => Err(Problem::parameter(
                name,
                format!("A number from {} to {}.", range.start(), range.end()),
            )),
        }
    }

    /// Page number (from 1) and size.
    pub fn page(&self) -> Result<(u32, u32), Problem> {
        let size = self.number("page_size", 1..=100)?.unwrap_or(PAGE_SIZE);
        let page = self.number("page", 1..=MAX_DEPTH)?.unwrap_or(1);
        if page.saturating_mul(size) > MAX_DEPTH {
            return Err(Problem::parameter(
                "page",
                format!("Only the first {MAX_DEPTH} results can be paged. OAI-PMH gives them all."),
            ));
        }
        Ok((page, size))
    }
}

/// The parameters of a search: the text, one per facet, the dates.
pub(crate) const SEARCH: [&str; 21] = [
    "q",
    "title",
    "source",
    "domain",
    "kind",
    "type",
    "collection",
    "maker",
    "subject",
    "material",
    "technique",
    "place",
    "language",
    "has_image",
    "from",
    "to",
    "sort",
    "page",
    "page_size",
    "facets",
    "facet_size",
];

/// Those that say which records, and in what order.
pub(crate) const NARROWS: [&str; 17] = [
    "q",
    "title",
    "source",
    "domain",
    "kind",
    "type",
    "collection",
    "maker",
    "subject",
    "material",
    "technique",
    "place",
    "language",
    "has_image",
    "from",
    "to",
    "sort",
];

const SORTS: [(&str, Sort); 5] = [
    ("relevance", Sort::Relevance),
    ("title", Sort::Title),
    ("oldest", Sort::Oldest),
    ("newest", Sort::Newest),
    ("updated", Sort::RecentlyUpdated),
];

pub(crate) fn sort_name(sort: Sort) -> &'static str {
    SORTS
        .into_iter()
        .find(|(_, s)| *s == sort)
        .map_or("relevance", |(n, _)| n)
}

pub(crate) fn search(params: &Params) -> Result<Query, Problem> {
    let mut query = Query {
        text: params.one("q")?.map(str::to_owned),
        title: params.one("title")?.map(str::to_owned),
        from_year: params.number("from", -999_999..=999_999)?,
        to_year: params.number("to", -999_999..=999_999)?,
        facet_size: params.number("facet_size", 1..=100)?.unwrap_or(FACET_SIZE),
        ..Query::default()
    };
    if let (Some(from), Some(to)) = (query.from_year, query.to_year)
        && from > to
    {
        return Err(Problem::parameter("from", "Later than `to`."));
    }
    for facet in Facet::ALL {
        let values: Vec<String> = params.all(facet.name()).map(str::to_owned).collect();
        if values.len() > MAX_VALUES {
            return Err(Problem::parameter(
                facet.name(),
                format!("At most {MAX_VALUES} values."),
            ));
        }
        if !values.is_empty() {
            query.filters.push((facet, values));
        }
    }
    if let Some(name) = params.one("sort")? {
        query.sort = SORTS
            .into_iter()
            .find(|(n, _)| *n == name)
            .ok_or_else(|| {
                let known: Vec<&str> = SORTS.iter().map(|(n, _)| *n).collect();
                Problem::parameter("sort", format!("One of: {}.", known.join(", ")))
            })?
            .1;
    }
    if let Some(names) = params.one("facets")? {
        for name in names.split(',') {
            let facet = Facet::from_name(name.trim()).ok_or_else(|| {
                let known: Vec<&str> = Facet::ALL.iter().map(|f| f.name()).collect();
                Problem::parameter("facets", format!("Among: {}.", known.join(", ")))
            })?;
            if !query.facets.contains(&facet) {
                query.facets.push(facet);
            }
        }
    }
    let (page, size) = params.page()?;
    query.offset = (page - 1) * size;
    query.limit = size;
    Ok(query)
}

/// An address with these parameters.
pub(crate) fn address(path: &str, params: &[(String, String)]) -> String {
    if params.is_empty() {
        return path.to_owned();
    }
    let query = form_urlencoded::Serializer::new(String::new())
        .extend_pairs(params)
        .finish();
    format!("{path}?{query}")
}

/// The language asked in the address, else in the browser's settings, else the
/// institution's.
pub(crate) fn language(
    query: &str,
    headers: &axum::http::HeaderMap,
    default: Language,
) -> Language {
    let asked = form_urlencoded::parse(query.as_bytes())
        .find(|(n, _)| n == "lang")
        .and_then(|(_, v)| Language::from_code(&v));
    asked
        .or_else(|| {
            let accepted = headers.get(axum::http::header::ACCEPT_LANGUAGE)?;
            let mut ranked: Vec<(f32, Language)> = accepted
                .to_str()
                .ok()?
                .split(',')
                .filter_map(|part| {
                    let (code, rest) = part.split_once(';').unwrap_or((part, ""));
                    let weight = rest
                        .trim()
                        .strip_prefix("q=")
                        .map_or(Some(1.0), |q| q.parse().ok())?;
                    Some((weight, Language::from_code(code.trim())?))
                })
                .collect();
            // Stable: at equal weight, the order written.
            ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
            ranked.first().map(|r| r.1)
        })
        .unwrap_or(default)
}
