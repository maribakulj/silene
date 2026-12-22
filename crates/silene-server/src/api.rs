//! `/v1`: JSON for programs.

use crate::{
    AppState, Settings, answer,
    answer::{Problem, ask},
    openapi,
    params::{self, Params, address, search},
    summary::{cited, first_date, makers, thumbnail, title},
};
use axum::{
    Router,
    extract::{Path, RawQuery, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::Response,
    routing::get,
};
use serde_json::{Map, Value, json};
use silene_policy::Published;
use silene_store::{Change, Facet, FacetValue, Hit, Page, Suggestion};
use std::collections::BTreeMap;

type Answer = Result<Response, Problem>;

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/v1/search", get(search_records))
        .route("/v1/facets", get(facets))
        .route("/v1/suggest", get(suggest))
        .route("/v1/collections", get(collections))
        .route("/v1/records/{id}", get(record))
        .route("/v1/records/{id}/parts", get(parts))
        .route("/v1/entities/{id}", get(entity))
        .route("/v1/openapi.json", get(openapi::document))
        .route("/v1/docs", get(crate::page::docs))
}

/// The public form of a record: its address and dates around the record itself.
pub(crate) fn record_value(item: &Published) -> Value {
    let entities: Vec<Value> = cited(item)
        .into_iter()
        .map(|c| json!({"id": c.id, "kind": c.kind.name(), "label": c.label}))
        .collect();
    json!({
        "id": item.id,
        "source": item.source,
        "updated": item.updated,
        "title": title(item),
        "record": &*item.record,
        "entities": entities,
    })
}

pub(crate) fn record_json(item: &Published) -> String {
    format!("{:#}", record_value(item))
}

fn summary(settings: &Settings, item: &Published, whole: bool) -> Value {
    let mut out = json!({
        "id": item.id,
        "url": settings.url(&format!("/records/{}", item.id)),
        "source": item.source,
        "updated": item.updated,
        "title": title(item),
        "domain": item.record.domain,
        "kind": item.record.kind,
        "types": item.record.types.iter().filter_map(|t| t.first_label()).collect::<Vec<_>>(),
        "makers": makers(item),
        "date": first_date(item).map(|d| d.show()),
        "thumbnail": thumbnail(item),
    });
    if whole {
        out["record"] = json!(&*item.record);
    }
    out
}

fn hit_value(settings: &Settings, hit: &Hit, whole: bool) -> Value {
    let item = hit.item.absolute(&settings.site.base_url);
    let mut out = summary(settings, &item, whole);
    if let Some((text, marks)) = &hit.snippet {
        // Offsets in characters, which every language can count.
        let chars = |byte: usize| text.get(..byte).map_or(0, |t| t.chars().count());
        let marks: Vec<_> = marks.iter().map(|(a, b)| [chars(*a), chars(*b)]).collect();
        out["snippet"] = json!({"text": text, "marks": marks});
    }
    out
}

fn value_json(settings: &Settings, facet: Facet, v: &FacetValue) -> Value {
    let label = if facet == Facet::Source {
        settings.source_label(&v.label)
    } else {
        &v.label
    };
    json!({"value": v.value, "label": label, "count": v.count})
}

fn facets_value(settings: &Settings, facets: &BTreeMap<Facet, Vec<FacetValue>>) -> Value {
    let mut out = Map::new();
    for (facet, values) in facets {
        let values = values
            .iter()
            .map(|v| value_json(settings, *facet, v))
            .collect();
        out.insert(facet.name().to_owned(), Value::Array(values));
    }
    Value::Object(out)
}

/// Links to the pages around this one, in the body and as a `Link` header.
fn paged(
    settings: &Settings,
    path: &str,
    params: &Params,
    page: (u32, u32),
    total: u64,
) -> (Value, String) {
    let (number, size) = page;
    let link = |n: u32| {
        let mut kept: Vec<_> = params.0.iter().filter(|p| p.0 != "page").cloned().collect();
        if n > 1 {
            kept.push(("page".to_owned(), n.to_string()));
        }
        settings.url(&address(path, &kept))
    };
    let shown = u64::from(number) * u64::from(size);
    let more = shown < total && shown + u64::from(size) <= u64::from(silene_store::MAX_DEPTH);
    let mut links = Map::new();
    links.insert("self".to_owned(), link(number).into());
    if number > 1 {
        links.insert("prev".to_owned(), link(number - 1).into());
    }
    if more {
        links.insert("next".to_owned(), link(number + 1).into());
    }
    let header = links
        .iter()
        .filter(|(name, _)| *name != "self")
        .map(|(name, url)| format!("<{}>; rel=\"{name}\"", url.as_str().unwrap_or_default()))
        .collect::<Vec<_>>()
        .join(", ");
    (Value::Object(links), header)
}

fn list(
    settings: &Settings,
    asked: &HeaderMap,
    path: &str,
    params: &Params,
    page: (u32, u32),
    found: &Page,
    extra: impl FnOnce(&mut Value),
) -> Response {
    let (links, header) = paged(settings, path, params, page, found.total);
    let whole = params.all("include").next().is_some();
    let mut body = json!({
        "total": found.total,
        "page": page.0,
        "page_size": page.1,
        "items": found.hits.iter().map(|h| hit_value(settings, h, whole)).collect::<Vec<_>>(),
        "links": links,
    });
    extra(&mut body);
    let mut out = answer::json(asked, &body, None);
    if let Ok(value) = HeaderValue::from_str(&header)
        && !header.is_empty()
    {
        out.headers_mut().insert(header::LINK, value);
    }
    out
}

/// `include=record` gives the whole records in a list.
fn check_include(params: &Params) -> Result<(), Problem> {
    match params.one("include")? {
        None | Some("record") => Ok(()),
        Some(_) => Err(Problem::parameter("include", "Only `record`.")),
    }
}

async fn search_records(
    State(state): State<AppState>,
    RawQuery(query): RawQuery,
    asked: HeaderMap,
) -> Answer {
    let settings = state.settings();
    let allowed: Vec<&str> = params::SEARCH.into_iter().chain(["include"]).collect();
    let params = Params::read(&query.unwrap_or_default(), &allowed)?;
    check_include(&params)?;
    let query = search(&params)?;
    let page = params.page()?;
    let found = ask(&state, move |s| Ok(s.search(&query)?)).await?;
    let facets = facets_value(&settings, &found.facets);
    Ok(list(
        &settings,
        &asked,
        "/v1/search",
        &params,
        page,
        &found,
        |body| body["facets"] = facets,
    ))
}

async fn facets(
    State(state): State<AppState>,
    RawQuery(query): RawQuery,
    asked: HeaderMap,
) -> Answer {
    let allowed: Vec<&str> = params::SEARCH
        .into_iter()
        .filter(|p| !matches!(*p, "sort" | "page" | "page_size"))
        .collect();
    let params = Params::read(&query.unwrap_or_default(), &allowed)?;
    let mut query = search(&params)?;
    if query.facets.is_empty() {
        query.facets = Facet::ALL.to_vec();
    }
    (query.offset, query.limit) = (0, 0);
    let found = ask(&state, move |s| Ok(s.search(&query)?)).await?;
    let body = json!({
        "total": found.total,
        "facets": facets_value(&state.settings(), &found.facets),
    });
    Ok(answer::json(&asked, &body, None))
}

async fn suggest(
    State(state): State<AppState>,
    RawQuery(query): RawQuery,
    asked: HeaderMap,
) -> Answer {
    let params = Params::read(&query.unwrap_or_default(), &["q", "limit"])?;
    let typed = params
        .one("q")?
        .ok_or_else(|| Problem::parameter("q", "Needed."))?
        .to_owned();
    let limit = params.number("limit", 1..=50)?.unwrap_or(10);
    let found = ask(&state, move |s| Ok(s.suggest(&typed, limit)?)).await?;
    let suggestions: Vec<Value> = found
        .into_iter()
        .map(|Suggestion { facet, value }| {
            json!({"facet": facet.name(), "value": value.value, "label": value.label, "count": value.count})
        })
        .collect();
    Ok(answer::json(
        &asked,
        &json!({ "suggestions": suggestions }),
        None,
    ))
}

async fn collections(
    State(state): State<AppState>,
    RawQuery(query): RawQuery,
    asked: HeaderMap,
) -> Answer {
    Params::read(&query.unwrap_or_default(), &[])?;
    let settings = state.settings();
    let (collections, sources) = ask(&state, |s| Ok((s.collections()?, s.sources()?))).await?;
    let body = json!({
        "collections": collections
            .iter()
            .map(|c| json!({
                "id": c.slug,
                "label": c.label,
                "count": c.count,
                "url": settings.url(&address("/", &[("collection".to_owned(), c.slug.clone())])),
            }))
            .collect::<Vec<_>>(),
        "sources": sources
            .iter()
            .map(|(key, count)| json!({
                "id": key,
                "label": settings.source_label(key),
                "count": count,
            }))
            .collect::<Vec<_>>(),
    });
    Ok(answer::json(&asked, &body, None))
}

pub(crate) fn gone() -> Problem {
    Problem::new(
        StatusCode::GONE,
        "Gone",
        "This record was published and no longer is.",
    )
}

/// `/v1/records/{id}` and `/v1/records/{id}.{format}`: an identifier holds no
/// dot.
async fn record(
    State(state): State<AppState>,
    Path(name): Path<String>,
    RawQuery(query): RawQuery,
    asked: HeaderMap,
) -> Answer {
    Params::read(&query.unwrap_or_default(), &[])?;
    let settings = state.settings();
    let (id, extension) = name.split_once('.').unwrap_or((&name, "json"));
    let format = settings
        .formats
        .iter()
        .find(|f| f.name == extension)
        .copied()
        .ok_or_else(Problem::not_found)?;
    let id = id.to_owned();
    let item = match ask(&state, move |s| Ok(s.change(&id)?)).await? {
        None => return Err(Problem::not_found()),
        Some(Change::Deleted { .. }) => return Err(gone()),
        Some(Change::Present(item)) => item,
    };
    if !(format.applies)(&item) {
        return Err(Problem::new(
            StatusCode::NOT_FOUND,
            "No such form",
            format!("This record is not given in {}.", format.label),
        ));
    }
    if name.contains('.') {
        let text = format.give(&item, &settings.site);
        return Ok(answer::body(&asked, format.mime, text, Some(&item.updated)));
    }
    let mut body = record_value(&item.absolute(&settings.site.base_url));
    let mut formats = Map::new();
    for f in settings.formats.iter().filter(|f| (f.applies)(&item)) {
        let url = settings.url(&format!("/v1/records/{}.{}", item.id, f.name));
        formats.insert(f.name.to_owned(), url.into());
    }
    body["links"] = json!({
        "self": settings.url(&format!("/v1/records/{}", item.id)),
        "page": settings.url(&format!("/records/{}", item.id)),
        "parts": settings.url(&format!("/v1/records/{}/parts", item.id)),
        "formats": formats,
    });
    Ok(answer::json(&asked, &body, Some(&item.updated)))
}

const PAGING: [&str; 3] = ["page", "page_size", "include"];

/// The direct parts: the files of a series, the pictures of an album.
async fn parts(
    State(state): State<AppState>,
    Path(id): Path<String>,
    RawQuery(query): RawQuery,
    asked: HeaderMap,
) -> Answer {
    let params = Params::read(&query.unwrap_or_default(), &PAGING)?;
    let (page, size) = params.page()?;
    check_include(&params)?;
    let of = id.clone();
    let found = ask(&state, move |s| match s.change(&of)? {
        Some(Change::Present(_)) => Ok(s.children(&of, (page - 1) * size, size)?),
        Some(Change::Deleted { .. }) => Err(gone()),
        None => Err(Problem::not_found()),
    })
    .await?;
    Ok(list(
        &state.settings(),
        &asked,
        &format!("/v1/records/{id}/parts"),
        &params,
        (page, size),
        &found,
        |_| (),
    ))
}

async fn entity(
    State(state): State<AppState>,
    Path(id): Path<String>,
    RawQuery(query): RawQuery,
    asked: HeaderMap,
) -> Answer {
    let params = Params::read(&query.unwrap_or_default(), &PAGING)?;
    let (page, size) = params.page()?;
    check_include(&params)?;
    let of = id.clone();
    let (entity, found) = ask(&state, move |s| {
        let entity = s.entity(&of)?.ok_or_else(Problem::not_found)?;
        Ok((entity, s.citing(&of, (page - 1) * size, size)?))
    })
    .await?;
    Ok(list(
        &state.settings(),
        &asked,
        &format!("/v1/entities/{id}"),
        &params,
        (page, size),
        &found,
        |body| {
            body["id"] = entity.id.into();
            body["kind"] = entity.kind.name().into();
            body["label"] = entity.labels.first().cloned().into();
            body["labels"] = entity.labels.into();
            body["same_as"] = entity.iris.into();
        },
    ))
}
