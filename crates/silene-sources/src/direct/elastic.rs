//! Elasticsearch and OpenSearch.

use super::{About, Ask, Clause, Engine, Exact, Form, Found, MAX_VALUES, Reach};
use crate::config::under;
use crate::failure::{Code, Failure};
use crate::json::{at, scalar, text_at};
use serde_json::{Map, Value, json};
use silene_formats::table::row;
use silene_store::Facet;
use std::collections::BTreeMap;

pub(super) struct Elastic(pub Reach);

fn form(kind: &str) -> Option<Form> {
    Some(match kind {
        "keyword" | "constant_keyword" | "wildcard" | "boolean" => Form::Text,
        "long" | "integer" | "short" | "byte" | "double" | "float" | "half_float"
        | "scaled_float" => Form::Number,
        "date" => Form::Date,
        _ => return None,
    })
}

fn clause(clause: &Clause) -> Value {
    match clause {
        Clause::Any(on, values) => json!({"terms": {&on.name: values}}),
        Clause::None(on, values) => {
            json!({"bool": {"must_not": [{"terms": {&on.name: values}}]}})
        }
        Clause::Empty(name) => json!({"bool": {"must_not": [{"exists": {"field": name}}]}}),
        Clause::Filled(name) => json!({"exists": {"field": name}}),
        Clause::Either(any) => {
            let any: Vec<_> = any.iter().map(self::clause).collect();
            json!({"bool": {"should": any, "minimum_should_match": 1}})
        }
        Clause::From(on, year) => range(on, "gte", *year),
        Clause::To(on, year) => range(on, "lte", *year),
    }
}

fn range(on: &Exact, bound: &str, year: i32) -> Value {
    let field = match on.form {
        // Rounded to its first or its last day by the bound itself.
        Form::Date => json!({bound: format!("{year:04}||/y"), "format": "yyyy"}),
        _ => json!({bound: year}),
    };
    json!({"range": {&on.name: field}})
}

/// Every word, in the same field or in several.
fn words(text: &str, fields: &[String]) -> Value {
    if fields.is_empty() {
        return json!({"match_none": {}});
    }
    let each: Vec<Value> = text
        .split_whitespace()
        .map(|word| {
            json!({"multi_match": {
                "query": word, "fields": fields, "operator": "and", "lenient": true,
            }})
        })
        .collect();
    // The first knows the words a language leaves out; the second, the fields
    // that do not cut their text alike.
    json!({"bool": {"minimum_should_match": 1, "should": [
        {"multi_match": {
            "query": text, "fields": fields, "type": "cross_fields",
            "operator": "and", "lenient": true,
        }},
        {"bool": {"must": each}},
    ]}})
}

impl Elastic {
    fn put(&self, body: &Value) -> Result<Value, Failure> {
        let url = under(&self.0.index, "_search");
        let body = self.0.client.post_json(&url, body)?.json()?;
        if at(&body, "timed_out") == Some(&Value::Bool(true))
            || at(&body, "_shards.failed").and_then(Value::as_u64) > Some(0)
        {
            return Err(Failure::new(Code::Incomplete, "a part of the index failed"));
        }
        Ok(body)
    }

    fn filters(&self, scope: &[Clause]) -> Vec<Value> {
        let only = self.0.only.iter();
        only.map(|q| json!({"query_string": {"query": q}}))
            .chain(scope.iter().map(clause))
            .collect()
    }

    fn found(&self, body: &Value) -> Result<Found, Failure> {
        let total = at(body, "hits.total.value").and_then(Value::as_u64);
        let hits = at(body, "hits.hits").and_then(Value::as_array);
        let (Some(total), Some(hits)) = (total, hits) else {
            return Err(Failure::new(Code::NotUnderstood, "no hits"));
        };
        let rows = hits.iter().map(|hit| {
            let key = text_at(hit, "_id").unwrap_or_default();
            (key, hit.get("_source").map(row).unwrap_or_default())
        });
        Ok(Found {
            total,
            rows: rows.collect(),
            counts: BTreeMap::new(),
        })
    }
}

/// The values counted under `path`, or nothing if some were left out and
/// `all` are needed.
fn buckets(body: &Value, path: &str, all: bool) -> Result<Option<Vec<(String, u64)>>, Failure> {
    let counted = at(body, path).ok_or_else(|| Failure::new(Code::NotUnderstood, "no counts"))?;
    let left = at(counted, "sum_other_doc_count").and_then(Value::as_u64);
    if all && left != Some(0) {
        return Ok(None);
    }
    let list = at(counted, "buckets").and_then(Value::as_array);
    let one = |b: &Value| {
        let value = b.get("key_as_string").or_else(|| b.get("key"))?;
        Some((scalar(value)?, b.get("doc_count")?.as_u64()?))
    };
    Ok(Some(list.into_iter().flatten().filter_map(one).collect()))
}

impl Engine for Elastic {
    fn about(&self, columns: &[&str]) -> Result<BTreeMap<String, About>, Failure> {
        let mut asked: Vec<String> = Vec::new();
        for name in columns {
            asked.extend([(*name).to_owned(), format!("{name}.keyword")]);
            // Of "a.b.c", "a" and "a.b" too: what is nested answers nothing.
            asked.extend(name.match_indices('.').map(|(i, _)| name[..i].to_owned()));
        }
        asked.sort();
        asked.dedup();
        let mut known = Map::new();
        for some in asked.chunks(50) {
            let mut url = under(&self.0.index, "_field_caps");
            url.query_pairs_mut().append_pair("fields", &some.join(","));
            let mut body = self.0.client.get(&url)?.json()?;
            if let Some(Value::Object(fields)) = body.get_mut("fields").map(Value::take) {
                known.extend(fields);
            }
        }
        // The only kind of a field, the same in every index of an alias.
        let kind = |name: &str| {
            let kinds = known.get(name)?.as_object()?;
            let (kind, about) = kinds.iter().next().filter(|_| kinds.len() == 1)?;
            let can = |what| about.get(what) == Some(&Value::Bool(true));
            Some((kind.as_str(), can("searchable"), can("aggregatable")))
        };
        let exact = |name: &str| {
            let (kind, searched, counted) = kind(name)?;
            Some(Exact {
                name: name.to_owned(),
                form: form(kind).filter(|_| searched && counted)?,
                single: true,
            })
        };
        let mut out = BTreeMap::new();
        for name in columns {
            let mut above = name.match_indices('.').map(|(i, _)| &name[..i]);
            if above.any(|a| kind(a).is_some_and(|k| k.0 == "nested")) {
                continue;
            }
            let about = About {
                searched: kind(name).is_some_and(|k| k.1),
                exact: exact(name).or_else(|| exact(&format!("{name}.keyword"))),
            };
            out.insert((*name).to_owned(), about);
        }
        Ok(out)
    }

    fn values(&self, column: &Exact) -> Result<Option<Vec<String>>, Failure> {
        let body = self.put(&json!({
            "size": 0,
            "aggs": {"v": {"terms": {"field": column.name, "size": MAX_VALUES}}},
        }))?;
        let all = buckets(&body, "aggregations.v", true)?;
        Ok(all.map(|v| v.into_iter().map(|(value, _)| value).collect()))
    }

    fn ask(&self, ask: &Ask<'_>) -> Result<Found, Failure> {
        let must: Vec<Value> = [(ask.words, ask.searched), (ask.title, ask.titles)]
            .into_iter()
            .filter_map(|(text, fields)| Some(words(text?, fields)))
            .collect();
        let others = |but: Option<Facet>| -> Vec<Value> {
            let kept = ask.chosen.iter().filter(|(f, _)| Some(*f) != but);
            kept.map(|(_, c)| clause(c)).collect()
        };
        let mut aggs = Map::new();
        for (facet, on) in &ask.counted {
            let count = json!({
                "filter": {"bool": {"filter": others(Some(*facet))}},
                "aggs": {"v": {"terms": {"field": on.name, "size": ask.facet_size.max(1)}}},
            });
            aggs.insert(facet.name().to_owned(), count);
        }
        let mut sort = Vec::new();
        if let Some((on, down)) = &ask.sort {
            let order = if *down { "desc" } else { "asc" };
            sort.push(json!({&on.name: {"order": order, "missing": "_last"}}));
        }
        sort.push(json!("_score"));
        let mut body = json!({
            "from": ask.offset,
            "size": ask.limit,
            "track_total_hits": true,
            "timeout": "5s",
            "_source": self.0.columns,
            "query": {"bool": {"must": must, "filter": self.filters(&ask.scope)}},
            "sort": sort,
        });
        if !ask.chosen.is_empty() {
            // After the counts, which each set their own choice aside.
            body["post_filter"] = json!({"bool": {"filter": others(None)}});
        }
        if !aggs.is_empty() {
            body["aggs"] = Value::Object(aggs);
        }
        let body = self.put(&body)?;
        let mut found = self.found(&body)?;
        for (facet, _) in &ask.counted {
            let path = format!("aggregations.{}.v", facet.name());
            let values = buckets(&body, &path, false)?.unwrap_or_default();
            found.counts.insert(*facet, values);
        }
        Ok(found)
    }

    fn own_key(&self) -> Exact {
        Exact {
            name: "_id".to_owned(),
            form: Form::Text,
            single: true,
        }
    }

    fn keyed(&self, key: &str, scope: &[Clause]) -> Result<Found, Failure> {
        let mut filter = self.filters(scope);
        filter.push(json!({"ids": {"values": [key]}}));
        let body = self.put(&json!({
            "size": 2,
            "track_total_hits": true,
            "_source": self.0.columns,
            "query": {"bool": {"filter": filter}},
        }))?;
        self.found(&body)
    }
}
