use super::*;
use serde_json::Value;
use std::collections::BTreeSet;

/// The part of JSON Schema our description uses.
fn check(schema: &Value, value: &Value, all: &Value, at: &str) {
    if let Some(path) = schema["$ref"].as_str() {
        let target = all.pointer(path.trim_start_matches('#')).unwrap();
        return check(target, value, all, at);
    }
    let is = |kind: &str| match kind {
        "string" => value.is_string(),
        "integer" => value.is_i64() || value.is_u64(),
        "null" => value.is_null(),
        "array" => value.is_array(),
        "object" => value.is_object(),
        _ => panic!("{kind}"),
    };
    let kinds = match &schema["type"] {
        Value::Array(many) => many.iter().filter_map(Value::as_str).collect(),
        one => vec![one.as_str().unwrap()],
    };
    assert!(kinds.into_iter().any(is), "{at}: {value}");
    if let Some(fields) = value.as_object() {
        for name in schema["required"].as_array().into_iter().flatten() {
            assert!(
                fields.contains_key(name.as_str().unwrap()),
                "{at} lacks {name}"
            );
        }
        for (name, field) in fields {
            let at = format!("{at}.{name}");
            let own = &schema["properties"][name];
            let others = &schema["additionalProperties"];
            if own.is_object() {
                check(own, field, all, &at);
            } else if others.is_object() {
                check(others, field, all, &at);
            } else {
                assert!(!others.is_boolean(), "{at} is not described");
            }
        }
    }
    for item in value.as_array().into_iter().flatten() {
        check(&schema["items"], item, all, &format!("{at}[]"));
    }
}

#[tokio::test]
async fn says_what_the_routes_do() {
    let app = App::full();
    let described = app.get("/v1/openapi.json").await.json();
    let paths = described["paths"].as_object().unwrap();
    let source = include_str!("../../src/api.rs");
    let routes: BTreeSet<&str> = source
        .split(".route(\"")
        .skip(1)
        .filter_map(|r| r.split('"').next())
        .filter(|r| !matches!(*r, "/v1/openapi.json" | "/v1/docs"))
        .chain(["/v1/records/{id}.{format}"])
        .collect();
    assert_eq!(routes, paths.keys().map(String::as_str).collect());

    let record = public_id("musee", "1987.12.3");
    let one = app.get(&format!("/v1/records/{record}")).await.json();
    let agent = one["entities"][0]["id"].as_str().unwrap();
    for (path, item) in paths {
        let id = if path.contains("entities") {
            agent
        } else {
            &record
        };
        let id = if path.contains("collections") {
            "peintures-du-xixe-siecle"
        } else {
            id
        };
        let form = if path.contains("export") {
            "nt"
        } else {
            "json"
        };
        let path = path
            .replace("{id}", id)
            .replace("{format}", form)
            .replace("{type}", "object");
        let get = &item["get"];
        let (mut needed, mut asked) = (String::new(), vec![String::new()]);
        for p in get["parameters"].as_array().unwrap() {
            if p["in"] != "query" {
                continue;
            }
            let schema = &p["schema"];
            let value = match schema["type"].as_str().unwrap() {
                "integer" => schema["minimum"].to_string(),
                "array" if p["name"] == "facets" => "type,maker".to_owned(),
                _ => schema["enum"][0].as_str().unwrap_or("port").to_owned(),
            };
            let given = format!("{}={value}&", p["name"].as_str().unwrap());
            if p["required"] == true {
                needed = given;
            } else {
                asked.push(given);
            }
        }
        asked.push(asked.concat());
        for query in asked {
            let path = format!("{path}?{needed}{query}");
            let reply = app.get(&path).await;
            assert_eq!(reply.status, StatusCode::OK, "{path}: {}", reply.text());
            let schema = &get["responses"]["200"]["content"]["application/json"]["schema"];
            if !schema.is_null() {
                check(schema, &reply.json(), &described, &path);
            }
        }
        let problem = app.get(&format!("{path}?nonsense=1")).await;
        assert_eq!(problem.status, StatusCode::BAD_REQUEST, "{path}");
        let schema = &described["components"]["schemas"]["Problem"];
        check(schema, &problem.json(), &described, "problem");
    }
}

/// Every description exists in both languages, and the forms announced are
/// those there are.
#[tokio::test]
async fn is_described_in_french_and_in_english() {
    fn descriptions(value: &Value, out: &mut Vec<String>) {
        match value {
            Value::Object(fields) => {
                for (name, value) in fields {
                    match value.as_str() {
                        Some(text) if matches!(name.as_str(), "description" | "summary") => {
                            out.push(text.to_owned());
                        }
                        _ => descriptions(value, out),
                    }
                }
            }
            Value::Array(many) => many.iter().for_each(|v| descriptions(v, out)),
            _ => {}
        }
    }
    let app = App::full();
    let (mut french, mut english) = (Vec::new(), Vec::new());
    let document = app.get("/v1/openapi.json?lang=fr").await.json();
    descriptions(&document, &mut french);
    descriptions(&app.get("/v1/openapi.json").await.json(), &mut english);
    assert_eq!(french.len(), english.len());
    assert!(french.iter().zip(&english).all(|(f, e)| f != e));
    assert_eq!(
        app.get("/v1/openapi.json?lang=xx").await.status,
        StatusCode::BAD_REQUEST
    );
    let forms = &document["paths"]["/v1/export/{format}"]["get"]["parameters"][0]["schema"]["enum"];
    for form in forms.as_array().unwrap() {
        let path = format!("/v1/export/{}", form.as_str().unwrap());
        assert_eq!(app.get(&path).await.status, StatusCode::OK, "{path}");
    }
    let page = app.get("/v1/docs?lang=fr").await;
    assert!(read(page.text()).contains("Première année, négative avant notre ère."));
}
