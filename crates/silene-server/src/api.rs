//! `/v1`: JSON for programs.

use crate::{
    AppState, Settings, answer,
    answer::{Problem, ask},
    direct, download,
    formats::{CSV, MANIFEST, Writer, checked, write_tree},
    guard::Who,
    linked_art, openapi,
    params::{self, Params, address, search},
    summary::{cited, first_date, makers, thumbnail, title},
};
use axum::{
    Extension, Router,
    extract::{Path, RawQuery, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::Response,
    routing::get,
};
use serde_json::{Map, Value, json};
use silene_formats::{iiif, spreadsheet};
use silene_policy::Published;
use silene_store::{Change, Facet, FacetValue, Hit, MAX_DEPTH, Page, Query, Store, Suggestion};
use std::collections::BTreeMap;

type Answer = Result<Response, Problem>;

/// The results a download takes from the store at once.
const AT_ONCE: u32 = 100;
const CHANGED: &str = "the catalogue changed during the download";

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/v1/search", get(search_records))
        .route("/v1/facets", get(facets))
        .route("/v1/suggest", get(suggest))
        .route("/v1/collections", get(collections))
        .route("/v1/records/{id}", get(record))
        .route("/v1/records/{id}/parts", get(parts))
        .route("/v1/entities/{id}", get(entity))
        .route("/v1/export/{format}", get(export))
        .route("/v1/collections/{id}/manifest", get(collection_manifest))
        .route("/records/{id}/manifest", get(manifest))
        .route("/la/{type}/{id}", get(linked_art_document))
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
    let mut out = summary(settings, &hit.item, whole);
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
fn include(params: &Params) -> Result<(), Problem> {
    match params.one("include")? {
        None | Some("record") => Ok(()),
        Some(_) => Err(Problem::parameter("include", "Only `record`.")),
    }
}

/// The records of a page as others receive them.
fn ready(settings: &Settings, mut page: Page) -> Page {
    for hit in &mut page.hits {
        hit.item = hit.item.absolute(&settings.site.base_url);
    }
    page
}

async fn search_records(
    State(state): State<AppState>,
    RawQuery(query): RawQuery,
    asked: HeaderMap,
) -> Answer {
    let settings = state.settings();
    let allowed: Vec<&str> = params::SEARCH.into_iter().chain(["include"]).collect();
    let params = Params::read(&query.unwrap_or_default(), &allowed)?;
    include(&params)?;
    let query = search(&params)?;
    let page = params.page()?;
    let given = settings.clone();
    let found = ask(&state, move |s| {
        Ok(ready(&given, direct::search(s, &given, &query)?))
    })
    .await?;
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
    let settings = state.settings();
    let given = settings.clone();
    let found = ask(&state, move |s| direct::search(s, &given, &query)).await?;
    let body = json!({
        "total": found.total,
        "facets": facets_value(&settings, &found.facets),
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
    let settings = state.settings();
    let found = ask(&state, move |s| Ok(s.suggest(&typed, limit)?)).await?;
    let suggestions: Vec<Value> = found
        .into_iter()
        .map(|s| match s {
            Suggestion::Value { facet, value } => json!({
                "label": value.label,
                "url": settings.url(&address("/", &[(facet.name().to_owned(), value.value.clone())])),
                "facet": facet.name(),
                "value": value.value,
                "count": value.count,
            }),
            Suggestion::Record { id, title } => json!({
                "label": title,
                "url": settings.url(&format!("/records/{id}")),
                "record": id,
            }),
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
    let viewed = settings.formats.iter().any(|f| f.name == MANIFEST);
    let (collections, sources) = ask(&state, |s| Ok((s.collections()?, s.sources()?))).await?;
    let body = json!({
        "collections": collections
            .iter()
            .map(|c| json!({
                "id": c.slug,
                "label": c.label,
                "count": c.count,
                "url": settings.url(&address("/", &[("collection".to_owned(), c.slug.clone())])),
                "manifest": viewed.then(|| settings.url(&format!("/v1/collections/{}/manifest", c.slug))),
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
        "direct": settings
            .direct
            .iter()
            .map(|d| json!({"id": d.key(), "label": settings.source_label(d.key())}))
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
    Extension(who): Extension<Who>,
    Path(name): Path<String>,
    RawQuery(query): RawQuery,
    asked: HeaderMap,
) -> Answer {
    Params::read(&query.unwrap_or_default(), &[])?;
    if let Some((id, form)) = name.split_once('.') {
        return in_form(&state, who, id, form, &asked).await;
    }
    let settings = state.settings();
    let given = settings.clone();
    let item = ask(&state, move |s| present(s, &given, &name)).await?;
    let mut body = record_value(&item);
    if direct::holds(&settings, &item) {
        body["entities"] = json!([]);
    }
    let mut formats = Map::new();
    for f in settings
        .formats
        .iter()
        .filter(|f| direct::offers(&settings, f, &item))
    {
        formats.insert(f.name.to_owned(), settings.url(&f.path(&item.id)).into());
    }
    body["links"] = json!({
        "self": settings.url(&format!("/v1/records/{}", item.id)),
        "page": settings.url(&format!("/records/{}", item.id)),
        "parts": settings.url(&format!("/v1/records/{}/parts", item.id)),
        "formats": formats,
    });
    Ok(answer::json(&asked, &body, Some(&item.updated)))
}

/// A record as others receive it.
fn present(store: &Store, settings: &Settings, id: &str) -> Result<Published, Problem> {
    if let Some(item) = direct::get(settings, id)? {
        return Ok(item);
    }
    match store.change(id)? {
        None => Err(Problem::not_found()),
        Some(Change::Deleted { .. }) => Err(gone()),
        Some(Change::Present(item)) => Ok(item.absolute(&settings.site.base_url)),
    }
}

/// A record in the form of that name.
pub(crate) async fn in_form(
    state: &AppState,
    who: Who,
    id: &str,
    form: &str,
    asked: &HeaderMap,
) -> Answer {
    let settings = state.settings();
    let format = settings
        .formats
        .iter()
        .find(|f| f.name == form)
        .copied()
        .ok_or_else(Problem::not_found)?;
    let (id, given) = (id.to_owned(), settings.clone());
    let (item, text) = ask(state, move |s| {
        let item = present(s, &given, &id)?;
        if !direct::offers(&given, &format, &item) {
            return Err(Problem::new(
                StatusCode::NOT_FOUND,
                "No such form",
                format!("This record is not given in {}.", format.label),
            ));
        }
        let text = match format.writer {
            Writer::One(write) => write(&item, &given.site),
            Writer::Tree(_) => String::new(),
        };
        Ok((item, text))
    })
    .await?;
    match format.writer {
        Writer::One(_) => Ok(answer::body(asked, format.mime, text, Some(&item.updated))),
        Writer::Tree(write) => {
            let store = state.store().clone();
            download::stream(state, who, format.mime, move |out| {
                write_tree(write, store.tree(item), &settings, out)
            })
        }
    }
}

/// `/records/{id}/manifest`: the pictures of a record, for IIIF viewers.
async fn manifest(
    State(state): State<AppState>,
    Extension(who): Extension<Who>,
    Path(id): Path<String>,
    RawQuery(query): RawQuery,
    asked: HeaderMap,
) -> Answer {
    Params::read(&query.unwrap_or_default(), &[])?;
    in_form(&state, who, &id, MANIFEST, &asked).await
}

/// The manifests of all the records of a collection that have pictures.
async fn collection_manifest(
    State(state): State<AppState>,
    Extension(who): Extension<Who>,
    Path(id): Path<String>,
    RawQuery(query): RawQuery,
) -> Answer {
    Params::read(&query.unwrap_or_default(), &[])?;
    let settings = state.settings();
    let format = settings.formats.iter().find(|f| f.name == MANIFEST);
    let mime = format.ok_or_else(Problem::not_found)?.mime;
    let slug = id.clone();
    let label = ask(&state, move |s| {
        let all = s.collections()?.into_iter();
        all.into_iter()
            .find(|c| c.slug == slug)
            .map(|c| c.label)
            .ok_or_else(Problem::not_found)
    })
    .await?;
    let store = state.store().clone();
    let address = settings.url(&format!("/v1/collections/{id}/manifest"));
    download::stream(&state, who, mime, move |out| {
        let items = store.records_in(&id);
        checked(
            items.map(|i| Ok(i?.absolute(&settings.site.base_url))),
            |items| iiif::collection(&address, &label, items, &settings.site, out),
        )
    })
}

/// `/v1/export/{format}`: every record, or the results of a search, in one
/// file.
async fn export(
    State(state): State<AppState>,
    Extension(who): Extension<Who>,
    Path(name): Path<String>,
    RawQuery(query): RawQuery,
) -> Answer {
    let settings = state.settings();
    let (format, export) = settings
        .formats
        .iter()
        .find_map(|f| Some((*f, *f.exports.iter().find(|e| e.name == name)?)))
        .ok_or_else(Problem::not_found)?;
    let allowed: Vec<&str> = params::NARROWS
        .into_iter()
        .chain((name == CSV).then_some("separator"))
        .collect();
    let params = Params::read(&query.unwrap_or_default(), &allowed)?;
    let semicolon = match params.one("separator")? {
        None | Some("comma") => false,
        Some("semicolon") => true,
        Some(_) => {
            let known = "One of: comma, semicolon.";
            return Err(Problem::parameter("separator", known));
        }
    };
    let asked = params.0.iter().any(|(name, _)| name != "separator");
    let results = match asked {
        true => Some(results(&state, &settings, search(&params)?).await?),
        false => None,
    };
    let store = state.store().clone();
    let mut out = download::stream(&state, who, export.mime, move |out| {
        let mut all = match results {
            Some(results) => Box::new(results) as Box<dyn Iterator<Item = _>>,
            None => Box::new(store.records()),
        };
        let items = all
            .by_ref()
            .map(|i| Ok(i?.absolute(&settings.site.base_url)));
        let items = items.filter(|i| i.as_ref().map_or(true, |i| format.fits(i)));
        checked(items, |items| match semicolon {
            true => spreadsheet::write(items, &settings.site, b';', out),
            false => (export.write)(items, &settings.site, out),
        })
    })?;
    if let Ok(value) = HeaderValue::from_str(&format!("attachment; filename=\"records.{name}\"")) {
        out.headers_mut().insert(header::CONTENT_DISPOSITION, value);
    }
    Ok(out)
}

/// The records a search finds, in its order.
async fn results(
    state: &AppState,
    settings: &Settings,
    mut query: Query,
) -> Result<impl Iterator<Item = silene_store::Result<Published>> + Send + use<>, Problem> {
    if direct::named(settings, &query)?.is_some() {
        let why = "This source is asked at each visit: it has no download.";
        return Err(Problem::parameter("source", why));
    }
    (query.offset, query.limit) = (0, AT_ONCE);
    let first = query.clone();
    let total = ask(state, move |s| Ok(s.search(&first)?)).await?.total;
    if total > u64::from(MAX_DEPTH) {
        return Err(Problem::parameter(
            "q",
            format!("More than {MAX_DEPTH} results: narrow the search, or take the whole file."),
        ));
    }
    let store = state.store().clone();
    let mut hits = Vec::new().into_iter();
    // The first page is asked again: from here on, what is withdrawn cuts the
    // download.
    Ok(std::iter::from_fn(move || {
        if let Some(hit) = hits.next() {
            let hit: Hit = hit;
            return Some(Ok(hit.item));
        }
        if u64::from(query.offset) >= total {
            return None;
        }
        let page = store.search(&query);
        query.offset += AT_ONCE;
        match page {
            Ok(page) if page.total == total => {
                hits = page.hits.into_iter();
                hits.next().map(|hit| Ok(hit.item))
            }
            // The pages would not follow each other.
            Ok(_) => Some(Err(silene_store::Error::BadRequest(CHANGED.to_owned()))),
            Err(error) => Some(Err(error)),
        }
    }))
}

async fn linked_art_document(
    State(state): State<AppState>,
    Path(of): Path<(String, String)>,
    RawQuery(query): RawQuery,
    asked: HeaderMap,
) -> Answer {
    Params::read(&query.unwrap_or_default(), &[])?;
    linked_art::typed(&state, of, &asked).await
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
    include(&params)?;
    let (of, settings) = (id.clone(), state.settings());
    let given = settings.clone();
    let found = ask(&state, move |s| match s.change(&of)? {
        Some(Change::Present(_)) => Ok(ready(&given, s.children(&of, (page - 1) * size, size)?)),
        Some(Change::Deleted { .. }) => Err(gone()),
        None => Err(Problem::not_found()),
    })
    .await?;
    Ok(list(
        &settings,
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
    include(&params)?;
    let (of, settings) = (id.clone(), state.settings());
    let given = settings.clone();
    let (entity, found) = ask(&state, move |s| {
        let entity = s.entity(&of)?.ok_or_else(Problem::not_found)?;
        let found = s.citing(&of, (page - 1) * size, size)?;
        Ok((entity, ready(&given, found)))
    })
    .await?;
    Ok(list(
        &settings,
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
            body["validated"] = entity.validated.into();
        },
    ))
}
