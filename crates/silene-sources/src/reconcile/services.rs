//! One question to one authority. A name goes out, and nothing else: no date,
//! no title, no identifier of a record.

use super::{
    Authority, Slot,
    judge::Entry,
    names::{Years, bare, life, words},
};
use crate::{
    failure::{Code, Failure},
    guard::Perimeter,
    http::{Cancel, Client, Network},
};
use serde_json::{Value, json};
use silene_formats::xml::Element;
use silene_model::{AgentKind, Point};
use url::Url;

/// How the authorities are reached.
#[derive(Debug, Clone, Copy)]
pub struct Online<'a> {
    pub network: &'a Network,
    pub cancel: &'a Cancel,
    /// The name of the operator's free account.
    pub geonames: Option<&'a str>,
    /// The language of the labels wanted: "fr", "en".
    pub lang: &'a str,
    /// Another machine to ask in place of all of them, for the tests.
    #[doc(hidden)]
    pub instead: Option<&'a Url>,
}

/// What is asked: these words leave this computer, and no other.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Question {
    pub authority: Authority,
    pub slot: Slot,
    pub kind: AgentKind,
    pub words: String,
}

pub(super) struct Answers {
    pub entries: Vec<Entry>,
    /// There were more than were asked for.
    pub more: bool,
}

/// Entries looked at, for services that give the likeliest first.
const FEW: usize = 10;
/// For those that give them in no useful order.
const MANY: usize = 50;
/// Other names kept of one entry.
const NAMES: usize = 60;
/// The strictest of them (IdRef) asks for one request a second at most.
const PACE_MS: u64 = 1000;

/// One text or several. What is missing or of another type is skipped.
fn texts(value: &Value) -> impl Iterator<Item = &str> {
    let one = value.as_str();
    let many = value.as_array().into_iter().flatten();
    one.into_iter().chain(many.filter_map(Value::as_str))
}

/// Keeps an answer small whatever the service sends.
fn short(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(300)
        .collect::<String>()
        .trim()
        .to_owned()
}

impl Online<'_> {
    pub(super) fn ask(&self, question: &Question) -> Result<Answers, Failure> {
        let authority = question.authority;
        let address = Url::parse(authority.service())
            .map_err(|_| Failure::new(Code::InvalidAddress, authority.name()))?;
        let address = match self.instead {
            Some(other) => {
                let mut to = other.clone();
                to.set_path(address.path());
                to
            }
            None => address,
        };
        let network = Network {
            pace_ms: match self.instead {
                Some(_) => self.network.pace_ms,
                None => self.network.pace_ms.max(PACE_MS),
            },
            ..self.network.clone()
        };
        let perimeter = Perimeter::new(&address, false);
        let client = Client::new(perimeter, &network, self.cancel)?;
        let mut answers = match authority {
            Authority::Aat | Authority::Ulan => getty(&client, &address, question),
            Authority::Wikidata => wikidata(&client, &address, question, self.lang),
            Authority::Viaf => viaf(&client.accepting("application/json"), &address, question),
            Authority::Idref => idref(&client, &address, question),
            Authority::Gnd => gnd(&client, &address, question),
            Authority::Geonames => {
                let account = self.geonames.map(str::trim).filter(|a| !a.is_empty());
                let account = account
                    .ok_or_else(|| Failure::new(Code::AccessDenied, "GeoNames: no account"))?;
                geonames(&client, &address, question, account, self.lang)
            }
        }?;
        for e in &mut answers.entries {
            e.label = short(&e.label);
            e.names.retain(|n| *n != e.label);
            e.names.truncate(NAMES);
            e.trades.truncate(20);
            let lists = [&mut e.names, &mut e.trades, &mut e.within];
            lists.into_iter().flatten().for_each(|n| *n = short(n));
            e.note = e.note.as_deref().map(short).filter(|n| !n.is_empty());
            e.same = e
                .same
                .iter()
                .filter_map(|s| Authority::of(s).map(|(_, iri)| iri))
                .filter(|iri| *iri != e.iri)
                .collect();
            e.same.sort();
            e.same.dedup();
        }
        answers.entries.retain(|e| !e.label.is_empty());
        Ok(answers)
    }
}

/// A member every right answer has.
fn member<'a>(answer: &'a Value, path: &[&str], of: Authority) -> Result<&'a Value, Failure> {
    path.iter()
        .try_fold(answer, |v, name| v.get(name))
        .ok_or_else(|| Failure::new(Code::NotUnderstood, of.title()))
}

/// The two steps of the W3C reconciliation protocol: the entries a name may
/// mean, then what is known of each.
fn reconcile(
    client: &Client,
    address: &Url,
    question: &Question,
    types: &[&str],
    properties: &[&str],
) -> Result<Vec<(String, String, Value)>, Failure> {
    let queries: serde_json::Map<String, Value> = types
        .iter()
        .enumerate()
        .map(|(i, of)| {
            let query = json!({"query": question.words, "type": of, "limit": FEW});
            (format!("q{i}"), query)
        })
        .collect();
    let queries = Value::Object(queries).to_string();
    let found = client
        .post_form(address, &[("queries", &queries)])?
        .json()?;
    let mut entries: Vec<(String, String)> = Vec::new();
    for i in 0..types.len() {
        let name = format!("q{i}");
        let results = member(&found, &[&name, "result"], question.authority)?;
        for r in results.as_array().into_iter().flatten().take(FEW) {
            let (Some(id), Some(name)) = (r["id"].as_str(), r["name"].as_str()) else {
                continue;
            };
            let note = r["description"].as_str().unwrap_or_default();
            if !entries.iter().any(|(known, _)| known == id) && id.len() < 100 {
                entries.push((id.to_owned(), format!("{name}\n{note}")));
            }
        }
    }
    if entries.is_empty() {
        return Ok(Vec::new());
    }
    let properties: Vec<Value> = properties.iter().map(|p| json!({"id": p})).collect();
    let extend = |ids: &[&str]| -> Result<Value, Failure> {
        let extend = json!({"ids": ids, "properties": properties}).to_string();
        let answer = client.post_form(address, &[("extend", &extend)])?.json()?;
        match member(&answer, &["rows"], question.authority)? {
            rows @ Value::Object(_) => Ok(rows.clone()),
            _ => Err(Failure::new(
                Code::NotUnderstood,
                question.authority.title(),
            )),
        }
    };
    let ids: Vec<&str> = entries.iter().map(|(id, _)| id.as_str()).collect();
    let mut rows = match extend(&ids) {
        // The Getty refuses them all for one entry it cannot write itself.
        Err(failure) if failure.code == Code::ProtocolError => {
            let mut rows = Value::Null;
            for id in &ids {
                match extend(&[id]) {
                    Ok(mut one) => rows[*id] = one[*id].take(),
                    Err(other) if other.code == Code::ProtocolError => {}
                    Err(other) => return Err(other),
                }
            }
            if rows.is_null() {
                return Err(failure);
            }
            rows
        }
        other => other?,
    };
    let with = entries.into_iter().map(|(id, said)| {
        let row = rows[&id].take();
        (id, said, row)
    });
    Ok(with.collect())
}

/// The values of one property of a reconciliation row.
fn values(row: &Value, property: &str) -> Vec<String> {
    let cells = row[property].as_array().into_iter().flatten();
    cells
        .filter_map(|c| {
            ["str", "name", "date"]
                .iter()
                .find_map(|k| c[k].as_str())
                .map(str::to_owned)
        })
        .collect()
}

fn getty(client: &Client, address: &Url, question: &Question) -> Result<Answers, Failure> {
    let ulan = question.authority == Authority::Ulan;
    let (of, properties): (_, &[&str]) = match ulan {
        true => (
            "/ulan",
            &["/ulan_varterms", "/ulan_roles", "/ulan_biographies"],
        ),
        false => ("/aat", &["/aat_varterms", "/aat_hier", "/aat_notes"]),
    };
    let rows = reconcile(client, address, question, &[of], properties)?;
    let more = rows.len() == FEW && !ulan;
    let entries = rows.into_iter().filter_map(|(id, said, row)| {
        let iri = question.authority.of_code(id.rsplit('/').next()?)?;
        let label = said.lines().next()?.to_owned();
        let mut entry = Entry {
            iri,
            label,
            ..Entry::default()
        };
        if ulan {
            entry.names = values(&row, "/ulan_varterms");
            entry.trades = values(&row, "/ulan_roles");
            let lives = values(&row, "/ulan_biographies");
            // The preferred biography is the first that gives years.
            let told = lives.iter().find(|b| life(b) != (None, None));
            (entry.born, entry.died) = told.map(|b| life(b)).unwrap_or_default();
            entry.note = told.or(lives.first()).cloned();
        } else {
            entry.names = values(&row, "/aat_varterms");
            entry.within = values(&row, "/aat_hier");
            // In several languages, which it does not name.
            let notes = values(&row, "/aat_notes");
            entry.note = notes.into_iter().find(|n| n.is_ascii());
        }
        Some(entry)
    });
    Ok(Answers {
        entries: entries.collect(),
        more,
    })
}

fn wikidata(
    client: &Client,
    address: &Url,
    question: &Question,
    lang: &str,
) -> Result<Answers, Failure> {
    const HUMAN: &str = "Q5";
    const ORGANISATION: &str = "Q43229";
    const SETTLEMENT: &str = "Q486972";
    /// Countries, regions, provinces.
    const TERRITORY: &str = "Q56061";
    let lang = match lang.get(..2) {
        Some(l) if l.bytes().all(|b| b.is_ascii_lowercase()) => l,
        _ => "en",
    };
    let mut address = address.clone();
    address.set_path(&format!("/{lang}/api"));
    let types: &[&str] = match (question.slot, question.kind) {
        (Slot::Place, _) => &[SETTLEMENT, TERRITORY],
        (_, AgentKind::Person) => &[HUMAN],
        (_, AgentKind::Group) => &[ORGANISATION],
        (_, AgentKind::Unknown) => &[HUMAN, ORGANISATION],
    };
    let label = format!("L{lang}");
    let mut properties = vec![label.as_str(), "Len", "Lfr", "Lde", "Aen", "Afr", "Ade"];
    properties.extend(match question.slot {
        Slot::Place => ["P17", "P131", "P625", "P1566", "P268"].as_slice(),
        _ => &[
            "P569", "P570", "P571", "P576", "P106", "P214", "P227", "P245", "P269",
        ],
    });
    let rows = reconcile(client, &address, question, types, &properties)?;
    let entries = rows.into_iter().filter_map(|(id, said, row)| {
        let (name, note) = said.split_once('\n')?;
        let mut names = vec![name.to_owned()];
        for of in ["Len", "Lfr", "Lde", "Aen", "Afr", "Ade"] {
            names.extend(values(&row, of));
        }
        // More than one date is a doubt, unless they are of one year.
        let year = |of: &str| -> Option<Years> {
            let dates = row[of].as_array()?.iter();
            let years = dates.filter_map(|d| Point::parse_iso(d["date"].as_str()?.get(..10)?));
            years.map(|p| Years::year(p.year)).reduce(|a, b| Years {
                from: a.from.min(b.from),
                to: a.to.max(b.to),
                about: a.from != b.from || a.about,
            })
        };
        let mut same = Vec::new();
        for (of, authority) in [
            ("P214", Authority::Viaf),
            ("P227", Authority::Gnd),
            ("P245", Authority::Ulan),
            ("P269", Authority::Idref),
            ("P1566", Authority::Geonames),
        ] {
            let codes = values(&row, of);
            same.extend(codes.iter().filter_map(|c| authority.of_code(c)));
        }
        let mut within = values(&row, "P17");
        within.extend(values(&row, "P131"));
        Some(Entry {
            iri: Authority::Wikidata.of_code(&id)?,
            label: values(&row, &label)
                .into_iter()
                .next()
                .unwrap_or_else(|| name.to_owned()),
            names,
            born: year("P569").or(year("P571")),
            died: year("P570").or(year("P576")),
            kind: match row["P569"].as_array().is_some_and(|d| !d.is_empty()) {
                true => AgentKind::Person,
                false => question.kind,
            },
            trades: values(&row, "P106"),
            note: Some(note.to_owned()),
            within,
            point: values(&row, "P625").first().and_then(|p| {
                let (lat, lon) = p.split_once(',')?;
                Some((lat.trim().parse().ok()?, lon.trim().parse().ok()?))
            }),
            same,
        })
    });
    Ok(Answers {
        entries: entries.collect(),
        more: false,
    })
}

fn viaf(client: &Client, address: &Url, question: &Question) -> Result<Answers, Failure> {
    let mut url = address.clone();
    url.query_pairs_mut().append_pair("query", &question.words);
    let answer = client.get(&url)?.json()?;
    let result = member(&answer, &["result"], Authority::Viaf)?;
    let rows = result.as_array().map(Vec::as_slice).unwrap_or_default();
    let mut entries = Vec::new();
    for r in rows.iter().take(MANY) {
        let kind = match r["nametype"].as_str() {
            Some("personal") => AgentKind::Person,
            Some("corporate") => AgentKind::Group,
            _ => continue,
        };
        let Some(iri) = r["viafid"]
            .as_str()
            .and_then(|c| Authority::Viaf.of_code(c))
        else {
            continue;
        };
        let label = r["displayForm"].as_str().unwrap_or_default().to_owned();
        let (born, died) = life(&bare(&label).1);
        let mut same = Vec::new();
        for (of, authority) in [
            ("dnb", Authority::Gnd),
            ("jpg", Authority::Ulan),
            ("sudoc", Authority::Idref),
            ("wkp", Authority::Wikidata),
        ] {
            let code = r[of].as_str().map(str::to_uppercase);
            same.extend(code.and_then(|c| authority.of_code(&c)));
        }
        entries.push(Entry {
            iri,
            label,
            kind,
            born,
            died,
            same,
            ..Entry::default()
        });
    }
    // Works take most of the ten places it answers.
    Ok(Answers {
        entries,
        more: rows.len() >= FEW,
    })
}

fn idref(client: &Client, address: &Url, question: &Question) -> Result<Answers, Failure> {
    // Folded words only: nothing left that Solr would read as an operator.
    let folded = words(&question.words);
    if folded.is_empty() {
        return Ok(Answers {
            entries: Vec::new(),
            more: false,
        });
    }
    let all = folded.join(" AND ");
    let query = match (question.slot, question.kind) {
        (Slot::Place, _) => format!("geogname_t:({all})"),
        (Slot::Agent, AgentKind::Person) => format!("persname_t:({all})"),
        (Slot::Agent, AgentKind::Group) => format!("corpname_t:({all})"),
        (Slot::Agent, AgentKind::Unknown) => format!("persname_t:({all}) OR corpname_t:({all})"),
        // "Épopées", "Dessin d'anatomie": what a work is, not what it is about.
        _ => format!("subjectheading_t:({all}) OR formgenreheading_t:({all})"),
    };
    let mut url = address.clone();
    url.query_pairs_mut()
        .append_pair("q", &query)
        .append_pair("fl", "ppn_z,recordtype_z,affcourt_z,affcourt_r")
        .append_pair("rows", &MANY.to_string())
        .append_pair("sort", "score desc")
        .append_pair("wt", "json");
    let answer = client.get(&url)?.json()?;
    let docs = member(&answer, &["response", "docs"], Authority::Idref)?;
    let total = answer["response"]["numFound"].as_u64().unwrap_or(0);
    let entries = docs.as_array().into_iter().flatten().filter_map(|d| {
        let label = d["affcourt_z"].as_str()?.to_owned();
        let (born, died) = life(&bare(&label).1);
        Some(Entry {
            iri: Authority::Idref.of_code(d["ppn_z"].as_str()?)?,
            names: texts(&d["affcourt_r"]).map(str::to_owned).collect(),
            kind: match d["recordtype_z"].as_str() {
                Some("a") => AgentKind::Person,
                Some("b") => AgentKind::Group,
                _ => AgentKind::Unknown,
            },
            label,
            born,
            died,
            ..Entry::default()
        })
    });
    Ok(Answers {
        entries: entries.take(MANY).collect(),
        more: total > MANY as u64,
    })
}

fn gnd(client: &Client, address: &Url, question: &Question) -> Result<Answers, Failure> {
    // Words in quotes: neither quotes nor wildcards may stay in it.
    let plain = |c: char| c.is_alphanumeric() || matches!(c, '-' | '\'' | '’');
    let name = question.words.replace(|c| !plain(c), " ");
    let said = name
        .split(' ')
        .filter(|w| w.contains(char::is_alphanumeric));
    let name = said.collect::<Vec<_>>().join(" ");
    // All the words, in any order: as one phrase it misses "Hogenberg, Frans".
    let of = |index: &str, kind: &str| format!("({index} all \"{name}\" and BBG={kind}*)");
    let query = match (question.slot, question.kind) {
        (Slot::Agent, AgentKind::Person) => of("PER", "Tp"),
        (Slot::Agent, AgentKind::Group) => of("KOE", "Tb"),
        (Slot::Agent, AgentKind::Unknown) => {
            format!("{} or {}", of("PER", "Tp"), of("KOE", "Tb"))
        }
        _ => of("SW", "Ts"),
    };
    let mut url = address.clone();
    url.query_pairs_mut()
        .append_pair("version", "1.1")
        .append_pair("operation", "searchRetrieve")
        .append_pair("query", &query)
        .append_pair("recordSchema", "RDFxml")
        .append_pair("maximumRecords", &MANY.to_string());
    let answer = client.get(&url)?.xml()?;
    let total = answer.first("numberOfRecords").and_then(Element::value);
    let total: usize = total
        .and_then(|t| t.parse().ok())
        .ok_or_else(|| Failure::new(Code::NotUnderstood, Authority::Gnd.title()))?;
    let records = answer.first("records");
    let entries = records
        .into_iter()
        .flat_map(|r| r.all("record"))
        .filter_map(|r| {
            let rdf = r.first("recordData")?.first("RDF")?;
            rdf.all("Description").find_map(gnd_entry)
        })
        .take(MANY);
    Ok(Answers {
        entries: entries.collect(),
        more: total > MANY,
    })
}

fn gnd_entry(d: &Element) -> Option<Entry> {
    let resources = |name: &'static str| {
        let all = d.elements().filter(move |e| e.name == name);
        all.filter_map(|e| e.attr("resource"))
    };
    let starting = |start: &str| -> Vec<String> {
        let all = d.elements().filter(|e| e.name.starts_with(start));
        // "preferredNameEntityForThePerson" holds the same in pieces.
        let named = all.filter(|e| !e.name.contains("Entity"));
        named.filter_map(Element::value).collect()
    };
    let mut entry = Entry {
        iri: Authority::Gnd.iri(d.attr("about")?)?,
        label: starting("preferredName").into_iter().next()?,
        names: starting("variantName"),
        same: resources("sameAs").map(str::to_owned).collect(),
        note: d
            .elements()
            .find(|e| e.name == "biographicalOrHistoricalInformation")
            .and_then(Element::value),
        ..Entry::default()
    };
    for class in resources("type") {
        if class.ends_with("Person") {
            entry.kind = AgentKind::Person;
        } else if ["Body", "Company", "Conference", "Organization"]
            .iter()
            .any(|s| class.ends_with(s))
        {
            entry.kind = AgentKind::Group;
        }
    }
    let year = |name: &str| {
        let value = d.elements().find(|e| e.name == name)?.value()?;
        match Point::parse_iso(&value) {
            Some(point) => Some(Years::year(point.year)),
            // "1450 ca.", "ca. 1450".
            None => {
                let digits = value.split(|c: char| !c.is_ascii_digit());
                let year = digits
                    .filter(|d| d.len() == 4)
                    .find_map(|d| d.parse().ok())?;
                Some(Years {
                    about: true,
                    ..Years::year(year)
                })
            }
        }
    };
    entry.born = year("dateOfBirth").or(year("dateOfEstablishment"));
    entry.died = year("dateOfDeath").or(year("dateOfTermination"));
    Some(entry)
}

fn geonames(
    client: &Client,
    address: &Url,
    question: &Question,
    account: &str,
    lang: &str,
) -> Result<Answers, Failure> {
    let mut url = address.clone();
    url.query_pairs_mut()
        .append_pair("q", &question.words)
        .append_pair("maxRows", &FEW.to_string())
        .append_pair("style", "FULL")
        .append_pair("lang", lang)
        .append_pair("username", account);
    let answer = client.get(&url)?.json()?;
    // An error comes with status 200 and a number.
    if let Some(value) = answer["status"]["value"].as_u64() {
        let code = match value {
            10 => Code::AccessDenied,
            18..=20 | 22 => Code::RateLimited,
            _ => Code::ServerError,
        };
        return Err(Failure::new(code, format!("GeoNames: {value}")));
    }
    let places = member(&answer, &["geonames"], Authority::Geonames)?;
    let entries = places.as_array().into_iter().flatten().filter_map(|p| {
        let text = |name: &str| p[name].as_str().map(str::to_owned);
        let number = |name: &str| match &p[name] {
            Value::String(s) => s.parse().ok(),
            other => other.as_f64(),
        };
        let mut names: Vec<String> = text("toponymName").into_iter().collect();
        let others = p["alternateNames"].as_array().into_iter().flatten();
        names.extend(others.filter_map(|n| n["name"].as_str().map(str::to_owned)));
        let within = ["countryName", "adminName1", "adminName2"];
        Some(Entry {
            iri: Authority::Geonames.of_code(&p["geonameId"].as_u64()?.to_string())?,
            label: text("name")?,
            names,
            note: text("fcodeName"),
            within: within.iter().filter_map(|n| text(n)).collect(),
            point: number("lat").zip(number("lng")),
            ..Entry::default()
        })
    });
    Ok(Answers {
        entries: entries.collect(),
        more: false,
    })
}
