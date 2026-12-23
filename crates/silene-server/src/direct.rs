//! Sources asked at each visit. One is searched alone, by its name: its
//! counts and its order cannot be mixed with those of the store. It has no
//! page for what its records cite, no harvest and no download.

use crate::{Format, Settings, answer::Problem};
use axum::http::StatusCode;
use silene_policy::Published;
use silene_sources::direct::Direct;
use silene_sources::failure::{Code, Failure};
use silene_store::{Facet, Page, Query, Store};

impl From<Failure> for Problem {
    fn from(failure: Failure) -> Self {
        match failure.code {
            Code::NotOffered => Self::new(
                StatusCode::BAD_REQUEST,
                "Not offered",
                "This source does not allow this search.",
            ),
            Code::Busy => Self::busy(),
            // The cause is for the operator's log, not for the public.
            _ => {
                tracing::error!(error = %failure, "a source asked directly failed");
                Self {
                    retry_after: Some(30),
                    ..Self::new(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "Source unavailable",
                        "This catalogue does not answer at the moment.",
                    )
                }
            }
        }
    }
}

fn by_key<'a>(settings: &'a Settings, key: &str) -> Option<&'a Direct> {
    let found = settings.direct.iter().find(|d| d.key() == key);
    found.map(AsRef::as_ref)
}

/// The source this question is for, when it is one asked directly.
pub(crate) fn named<'a>(
    settings: &'a Settings,
    query: &Query,
) -> Result<Option<&'a Direct>, Problem> {
    let sources = query.filters.iter().filter(|(f, _)| *f == Facet::Source);
    let keys: Vec<&String> = sources.flat_map(|(_, keys)| keys).collect();
    let found = keys.iter().find_map(|key| by_key(settings, key));
    if found.is_some() && keys.len() > 1 {
        return Err(Problem::parameter(
            "source",
            "This source is searched alone.",
        ));
    }
    Ok(found)
}

pub(crate) fn search(store: &Store, settings: &Settings, query: &Query) -> Result<Page, Problem> {
    match named(settings, query)? {
        Some(direct) => Ok(direct.search(query)?),
        None => Ok(store.search(query)?),
    }
}

/// The record of that address, if it is one of a source asked directly;
/// `None` when it is for the store to say, or for nobody.
pub(crate) fn get(settings: &Settings, id: &str) -> Result<Option<Published>, Problem> {
    let Some(direct) = settings.direct.iter().find(|d| d.names(id)) else {
        return Ok(None);
    };
    let item = direct.get(id)?;
    Ok(item.map(|i| i.absolute(&settings.site.base_url)))
}

pub(crate) fn holds(settings: &Settings, item: &Published) -> bool {
    by_key(settings, &item.source).is_some()
}

/// Whether a record has this form: not those that name what it cites by an
/// address, or that need the records around it.
pub(crate) fn offers(settings: &Settings, format: &Format, item: &Published) -> bool {
    format.fits(item) && !(format.linked && holds(settings, item))
}
