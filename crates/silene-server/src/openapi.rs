//! The description of `/v1` for programs. Written by hand, held to the real
//! routes by `tests/openapi.rs`.

use crate::{AppState, Settings, answer, params::SEARCH};
use axum::{extract::State, http::HeaderMap, response::Response};
use serde_json::{Map, Value, json};
use silene_store::{Facet, MAX_DEPTH};

pub(crate) async fn document(State(state): State<AppState>, asked: HeaderMap) -> Response {
    answer::json(&asked, &of(&state.settings()), None)
}

pub(crate) fn of(settings: &Settings) -> Value {
    let formats: Vec<&str> = settings.formats.iter().map(|f| f.name).collect();
    describe(&settings.site.base_url, &settings.site.name, &formats)
}

fn facet_names() -> Vec<&'static str> {
    Facet::ALL.iter().map(|f| f.name()).collect()
}

fn parameter(name: &str) -> Value {
    let one = |description: &str, schema: Value| json!({"name": name, "in": "query", "description": description, "schema": schema});
    let text = json!({"type": "string", "maxLength": 512});
    let year = json!({"type": "integer", "minimum": -999_999, "maximum": 999_999});
    match name {
        "q" => one(
            "Words to find anywhere in the record. All must match; case and accents do not count.",
            text,
        ),
        "title" => one("Words to find in the title.", text),
        "from" => one(
            "First year, negative before our era. A record matches when its dates overlap the span.",
            year,
        ),
        "to" => one("Last year.", year),
        "sort" => one(
            "`relevance` sorts by title when there is no text.",
            json!({"type": "string", "enum": ["relevance", "title", "oldest", "newest", "updated"], "default": "relevance"}),
        ),
        "page" => one(
            "Page, from 1. Only the first 10 000 results can be paged; OAI-PMH gives everything.",
            json!({"type": "integer", "minimum": 1, "maximum": MAX_DEPTH, "default": 1}),
        ),
        "page_size" => one(
            "Results in a page.",
            json!({"type": "integer", "minimum": 1, "maximum": 100, "default": 20}),
        ),
        "facet_size" => one(
            "Values given for each facet.",
            json!({"type": "integer", "minimum": 1, "maximum": 100, "default": 20}),
        ),
        "facets" => {
            let mut out = one(
                "Facets to count, separated by commas.",
                json!({"type": "array", "items": {"type": "string", "enum": facet_names()}}),
            );
            out["style"] = "form".into();
            out["explode"] = false.into();
            out
        }
        "include" => one(
            "`record` gives the whole record of each result.",
            json!({"type": "string", "enum": ["record"]}),
        ),
        facet => {
            let mut out = one(
                &format!(
                    "Keeps the records whose `{facet}` is this value, as the facets give it. Repeated: any of the values (10 at most). Different facets: all of them."
                ),
                json!({"type": "array", "maxItems": 10, "items": {"type": "string", "maxLength": 512}}),
            );
            out["style"] = "form".into();
            out["explode"] = true.into();
            out
        }
    }
}

fn parameters(names: &[&str]) -> Vec<Value> {
    names.iter().map(|n| parameter(n)).collect()
}

fn in_path(name: &str, description: &str) -> Value {
    json!({"name": name, "in": "path", "required": true, "description": description, "schema": {"type": "string"}})
}

fn path(summary: &str, parameters: Vec<Value>, schema: &str, errors: &[(&str, &str)]) -> Value {
    let mut responses = Map::new();
    responses.insert(
        "200".to_owned(),
        json!({
            "description": "Found.",
            "headers": {"ETag": {"schema": {"type": "string"}}},
            "content": {"application/json": {"schema": {"$ref": format!("#/components/schemas/{schema}")}}},
        }),
    );
    let common = [
        ("400", "A parameter is unknown or out of bounds."),
        ("401", "A key is needed, or the one given is not known."),
        ("429", "Too many requests: see `Retry-After`."),
        ("503", "The catalogue is closed or busy: see `Retry-After`."),
    ];
    for (code, description) in common.iter().chain(errors) {
        responses.insert(
            (*code).to_owned(),
            json!({
                "description": description,
                "content": {"application/problem+json": {"schema": {"$ref": "#/components/schemas/Problem"}}},
            }),
        );
    }
    json!({"get": {"summary": summary, "parameters": parameters, "responses": responses}})
}

fn describe(base_url: &str, name: &str, formats: &[&str]) -> Value {
    let missing = [("404", "Nothing is published under this identifier.")];
    let withdrawn = [missing[0], ("410", "It was published and no longer is.")];
    let search: Vec<&str> = SEARCH.into_iter().chain(["include"]).collect();
    let facets: Vec<&str> = SEARCH
        .into_iter()
        .filter(|p| !matches!(*p, "sort" | "page" | "page_size"))
        .collect();
    let paging = ["page", "page_size", "include"];
    let with_id = |what: &str, more: &[&str]| {
        let mut all = vec![in_path("id", what)];
        all.extend(parameters(more));
        all
    };
    let mut in_form = path(
        "A record in one of its forms",
        vec![
            in_path("id", "The record's public identifier."),
            json!({"name": "format", "in": "path", "required": true, "description": "The form wanted.", "schema": {"type": "string", "enum": formats}}),
        ],
        "Record",
        &withdrawn,
    );
    in_form["get"]["responses"]["200"] = json!({
        "description": "The record. The media type is that of the form.",
        "content": {"*/*": {"schema": {"type": "string"}}},
    });
    json!({
        "openapi": "3.1.0",
        "info": {
            "title": name,
            "version": "1",
            "description": "Search and read the published records. Harvesting is at `/oai` (OAI-PMH 2.0).",
        },
        "servers": [{"url": base_url}],
        "security": [{}, {"key": []}, {"bearer": []}],
        "paths": {
            "/v1/search": path("Search", parameters(&search), "Results", &[]),
            "/v1/facets": path("Count the values of a search", parameters(&facets), "Facets", &[]),
            "/v1/suggest": path(
                "Complete a word",
                vec![
                    json!({"name": "q", "in": "query", "required": true, "description": "The first letters.", "schema": {"type": "string", "maxLength": 512}}),
                    json!({"name": "limit", "in": "query", "description": "Suggestions given.", "schema": {"type": "integer", "minimum": 1, "maximum": 50, "default": 10}}),
                ],
                "Suggestions",
                &[],
            ),
            "/v1/collections": path("Collections and sources", vec![], "Collections", &[]),
            "/v1/records/{id}": path("A record", with_id("The record's public identifier.", &[]), "Record", &withdrawn),
            "/v1/records/{id}.{format}": in_form,
            "/v1/records/{id}/parts": path(
                "The direct parts of a record, in the order of the source",
                with_id("The record's public identifier.", &paging),
                "Results",
                &withdrawn,
            ),
            "/v1/entities/{id}": path(
                "An agent, a place or a concept, and the records that cite it",
                with_id("The entity's identifier, as records give it.", &paging),
                "Entity",
                &missing,
            ),
        },
        "components": {
            "securitySchemes": {
                "key": {"type": "apiKey", "in": "header", "name": "X-Api-Key"},
                "bearer": {"type": "http", "scheme": "bearer"},
            },
            "schemas": schemas(),
        },
    })
}

fn schemas() -> Value {
    let string = json!({"type": "string"});
    let strings = json!({"type": "array", "items": {"type": "string"}});
    let maybe = json!({"type": ["string", "null"]});
    let count = json!({"type": "integer", "minimum": 0});
    let list = |of: &str| json!({"type": "array", "items": {"$ref": format!("#/components/schemas/{of}")}});
    let object = |properties: Value, optional: &[&str]| {
        let required: Vec<String> = properties
            .as_object()
            .into_iter()
            .flat_map(|p| p.keys())
            .filter(|k| !optional.contains(&k.as_str()))
            .cloned()
            .collect();
        json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false})
    };
    let mut results = json!({
        "total": count, "page": count, "page_size": count,
        "items": list("Summary"),
        "links": {"type": "object", "additionalProperties": string},
        "facets": {"$ref": "#/components/schemas/FacetValues"},
    });
    let page = object(results.clone(), &["facets"]);
    if let Some(p) = results.as_object_mut() {
        p.remove("facets");
        for (name, schema) in [
            ("id", &string),
            ("kind", &string),
            ("label", &string),
            ("labels", &strings),
            ("same_as", &strings),
        ] {
            p.insert(name.to_owned(), schema.clone());
        }
    }
    json!({
        "Results": page,
        "Entity": object(results, &[]),
        "Summary": object(json!({
            "id": string, "url": string, "source": string, "updated": string, "title": string,
            "domain": string, "kind": string, "types": strings, "makers": strings,
            "date": maybe, "thumbnail": maybe,
            "snippet": {
                "type": "object",
                "description": "Where the words were found. Marks are [start, end[ in characters.",
                "properties": {"text": string, "marks": {"type": "array", "items": {"type": "array", "items": {"type": "integer"}}}},
                "required": ["text", "marks"],
            },
            "record": {"type": "object"},
        }), &["snippet", "record"]),
        "Record": object(json!({
            "id": string, "source": string, "updated": string, "title": string,
            "record": {"type": "object", "description": "The record as published. Absent fields are empty or withheld."},
            "entities": {"type": "array", "items": object(json!({"id": string, "kind": string, "label": string}), &[])},
            "links": {"type": "object"},
        }), &["links"]),
        "FacetValue": object(json!({"value": string, "label": string, "count": count}), &[]),
        "FacetValues": {"type": "object", "additionalProperties": list("FacetValue")},
        "Facets": object(json!({"total": count, "facets": {"$ref": "#/components/schemas/FacetValues"}}), &[]),
        "Suggestions": object(json!({"suggestions": {"type": "array", "items": object(
            json!({"facet": string, "value": string, "label": string, "count": count}), &[])}}), &[]),
        "Collections": object(json!({
            "collections": {"type": "array", "items": object(json!({"id": string, "label": string, "count": count, "url": string}), &[])},
            "sources": {"type": "array", "items": object(json!({"id": string, "label": string, "count": count}), &[])},
        }), &[]),
        "Problem": {
            "type": "object",
            "properties": {"type": string, "title": string, "status": {"type": "integer"}, "detail": string, "parameter": string},
            "required": ["type", "title", "status", "detail"],
        },
    })
}
