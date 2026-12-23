//! Solr.

use super::{About, Ask, Clause, Engine, Exact, Form, Found, MAX_VALUES, Reach};
use crate::config::{under, with_query};
use crate::failure::{Code, Failure};
use crate::json::{at, scalar, text_at};
use serde_json::{Map, Value, json};
use silene_formats::table::row;
use std::collections::BTreeMap;

pub(super) struct Solr {
    reach: Reach,
    key: Exact,
}

/// A value that means itself.
fn quoted(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

/// A word without the signs of Solr's language.
fn plain(word: &str) -> String {
    let mut out = String::new();
    for c in word.chars() {
        if !c.is_alphanumeric() {
            out.push('\\');
        }
        out.push(c);
    }
    match out.as_str() {
        "AND" | "OR" | "NOT" => out.to_lowercase(),
        _ => out,
    }
}

fn clause(clause: &Clause) -> String {
    let any = |values: &[String]| {
        let values: Vec<_> = values.iter().map(|v| quoted(v)).collect();
        values.join(" OR ")
    };
    match clause {
        Clause::Any(_, values) if values.is_empty() => "(*:* -*:*)".to_owned(),
        Clause::Any(on, values) => format!("{}:({})", on.name, any(values)),
        Clause::None(on, values) => format!("(*:* -{}:({}))", on.name, any(values)),
        Clause::Empty(name) => format!("(*:* -{name}:[* TO *])"),
        Clause::Filled(name) => format!("{name}:[* TO *]"),
        Clause::Either(all) => {
            let all: Vec<_> = all.iter().map(self::clause).collect();
            format!("({})", all.join(" OR "))
        }
        Clause::From(on, year) if on.form == Form::Date => {
            format!("{}:[{} TO *]", on.name, day(*year, "01-01T00:00:00Z"))
        }
        Clause::To(on, year) if on.form == Form::Date => {
            format!("{}:[* TO {}]", on.name, day(*year, "12-31T23:59:59.999Z"))
        }
        Clause::From(on, year) => format!("{}:[{year} TO *]", on.name),
        Clause::To(on, year) => format!("{}:[* TO {year}]", on.name),
    }
}

fn day(year: i32, rest: &str) -> String {
    let sign = if year < 0 { "-" } else { "" };
    format!("\"{sign}{:04}-{rest}\"", year.unsigned_abs())
}

/// "name^3 other", in Solr's words.
fn searched(text: &str, fields: &[String]) -> Option<(String, String)> {
    let words: Vec<_> = text.split_whitespace().map(plain).collect();
    (!fields.is_empty()).then(|| (words.join(" "), fields.join(" ")))
}

impl Solr {
    pub fn new(reach: Reach) -> Result<Self, Failure> {
        let url = under(&reach.index, "schema/uniquekey?wt=json");
        let key = text_at(&reach.client.get(&url)?.json()?, "uniqueKey")
            .ok_or_else(|| Failure::new(Code::NotUnderstood, "no unique key"))?;
        let key = Exact {
            name: key,
            form: Form::Text,
            single: true,
        };
        Ok(Self { reach, key })
    }

    /// Put as JSON: a question may be longer than an address.
    fn put(&self, mut params: Map<String, Value>, filters: Vec<String>) -> Result<Value, Failure> {
        let mut filters = filters;
        filters.extend(self.reach.only.clone());
        for (name, value) in [
            ("wt", "json"),
            ("json.nl", "arrarr"),
            ("timeAllowed", "5000"),
        ] {
            params.insert(name.to_owned(), value.into());
        }
        params.insert("fq".to_owned(), json!(filters));
        let url = under(&self.reach.index, "select");
        let body = json!({"params": params});
        let body = self.reach.client.post_json(&url, &body)?.json()?;
        if at(&body, "responseHeader.partialResults") == Some(&Value::Bool(true)) {
            return Err(Failure::new(Code::Incomplete, "a part of the index failed"));
        }
        Ok(body)
    }

    fn found(&self, body: &Value) -> Result<Found, Failure> {
        let total = at(body, "response.numFound").and_then(Value::as_u64);
        let docs = at(body, "response.docs").and_then(Value::as_array);
        let (Some(total), Some(docs)) = (total, docs) else {
            return Err(Failure::new(Code::NotUnderstood, "no docs"));
        };
        let rows = docs.iter().map(|doc| {
            let key = doc.get(&self.key.name).and_then(scalar);
            let mut fields = row(doc);
            // Asked for as the engine's own key.
            fields.retain(|(name, _)| self.reach.columns.contains(name));
            (key.unwrap_or_default(), fields)
        });
        Ok(Found {
            total,
            rows: rows.collect(),
            counts: BTreeMap::new(),
        })
    }

    fn listed(&self) -> Value {
        let mut names = self.reach.columns.clone();
        names.push(self.key.name.clone());
        names.join(",").into()
    }
}

fn counts(body: &Value, name: &str) -> Result<Vec<(String, u64)>, Failure> {
    let fields = at(body, "facet_counts.facet_fields");
    let list = fields.and_then(|f| f.get(name)).and_then(Value::as_array);
    let list = list.ok_or_else(|| Failure::new(Code::NotUnderstood, "no counts"))?;
    let one = |pair: &Value| Some((scalar(pair.get(0)?)?, pair.get(1)?.as_u64()?));
    Ok(list.iter().filter_map(one).collect())
}

fn params<const N: usize>(pairs: [(&str, Value); N]) -> Map<String, Value> {
    pairs.map(|(n, v)| (n.to_owned(), v)).into_iter().collect()
}

impl Engine for Solr {
    fn about(&self, columns: &[&str]) -> Result<BTreeMap<String, About>, Failure> {
        let mut out = BTreeMap::new();
        let mut known = BTreeMap::new();
        let asked: Vec<String> = columns
            .iter()
            .flat_map(|name| [(*name).to_owned(), format!("{name}_str")])
            .collect();
        for some in asked.chunks(50) {
            let url = with_query(
                &under(&self.reach.index, "schema/fields"),
                &[
                    ("wt", "json"),
                    ("includeDynamic", "true"),
                    ("showDefaults", "true"),
                    ("fl", &some.join(",")),
                ],
            );
            let body = self.reach.client.get(&url)?.json()?;
            let list = at(&body, "fields").and_then(Value::as_array);
            for field in list.into_iter().flatten() {
                if let Some(name) = text_at(field, "name") {
                    known.insert(name, field.clone());
                }
            }
        }
        let is = |name: &str, what: &str| {
            let field = known.get(name);
            field.and_then(|f| f.get(what)) == Some(&Value::Bool(true))
        };
        let exact = |name: &str| {
            let kind = text_at(known.get(name)?, "type")?.to_lowercase();
            let form = match kind {
                k if k.contains("date") => Form::Date,
                k if ["int", "long", "float", "double"]
                    .iter()
                    .any(|n| k.contains(n)) =>
                {
                    Form::Number
                }
                _ => Form::Text,
            };
            let exact = !is(name, "tokenized") && (is(name, "docValues") || is(name, "indexed"));
            exact.then(|| Exact {
                name: name.to_owned(),
                form,
                single: !is(name, "multiValued"),
            })
        };
        for name in columns {
            let about = About {
                searched: is(name, "indexed"),
                // The copy Solr's default configuration makes of each text.
                exact: exact(name).or_else(|| exact(&format!("{name}_str"))),
            };
            out.insert((*name).to_owned(), about);
        }
        Ok(out)
    }

    fn values(&self, column: &Exact) -> Result<Option<Vec<String>>, Failure> {
        let ask = params([
            ("q", "*:*".into()),
            ("rows", 0.into()),
            ("facet", "true".into()),
            ("facet.field", column.name.clone().into()),
            ("facet.mincount", 1.into()),
            ("facet.limit", (MAX_VALUES + 1).into()),
        ]);
        let values = counts(&self.put(ask, Vec::new())?, &column.name)?;
        let all = values.len() <= MAX_VALUES;
        Ok(all.then(|| values.into_iter().map(|(value, _)| value).collect()))
    }

    fn ask(&self, ask: &Ask<'_>) -> Result<Found, Failure> {
        let mut asked = params([
            ("start", ask.offset.into()),
            ("rows", ask.limit.into()),
            ("fl", self.listed()),
            ("q", "*:*".into()),
            ("uf", "-*".into()),
            ("mm", "100%".into()),
            // Each word in whichever field has it.
            ("sow", "true".into()),
        ]);
        let mut filters: Vec<String> = ask.scope.iter().map(clause).collect();
        for (facet, chosen) in &ask.chosen {
            filters.push(format!("{{!tag={}}}{}", facet.name(), clause(chosen)));
        }
        let nothing = clause(&Clause::Any(self.key.clone(), Vec::new()));
        if let Some(text) = ask.words {
            match searched(text, ask.searched) {
                None => filters.push(nothing.clone()),
                Some((words, fields)) => {
                    asked.insert("defType".to_owned(), "edismax".into());
                    asked.insert("q".to_owned(), words.into());
                    asked.insert("qf".to_owned(), fields.into());
                }
            }
        }
        if let Some(text) = ask.title {
            match searched(text, ask.titles) {
                None => filters.push(nothing),
                Some((words, fields)) => {
                    asked.insert("t.q".to_owned(), words.into());
                    asked.insert("t.qf".to_owned(), fields.into());
                    let part = "{!edismax qf=$t.qf mm=100% uf='-*' sow=true v=$t.q}";
                    filters.push(part.to_owned());
                }
            }
        }
        if let Some((on, down)) = &ask.sort {
            let order = if *down { "desc" } else { "asc" };
            let sort = format!("{} {order},{} asc", on.name, self.key.name);
            asked.insert("sort".to_owned(), sort.into());
        }
        if !ask.counted.is_empty() {
            let fields: Vec<_> = ask
                .counted
                .iter()
                .map(|(facet, on)| {
                    let name = facet.name();
                    format!("{{!ex={name} key={name}}}{}", on.name)
                })
                .collect();
            asked.insert("facet".to_owned(), "true".into());
            asked.insert("facet.field".to_owned(), fields.into());
            asked.insert("facet.mincount".to_owned(), 1.into());
            asked.insert("facet.limit".to_owned(), ask.facet_size.max(1).into());
        }
        let body = self.put(asked, filters)?;
        let mut found = self.found(&body)?;
        for (facet, _) in &ask.counted {
            found.counts.insert(*facet, counts(&body, facet.name())?);
        }
        Ok(found)
    }

    fn own_key(&self) -> Exact {
        self.key.clone()
    }

    fn keyed(&self, key: &str, scope: &[Clause]) -> Result<Found, Failure> {
        let mut scope = scope.to_vec();
        scope.push(Clause::Any(self.key.clone(), vec![key.to_owned()]));
        self.ask(&Ask {
            scope,
            limit: 2,
            ..Ask::default()
        })
    }
}
