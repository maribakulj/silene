//! CollectiveAccess (Providence), through its GraphQL services and an account.
//!
//! That account sees private records, and it is the client that asks for the
//! access filter: Silene asks for it, then reads each access code again. What
//! has another code, or none, is private. An object among them means that the
//! filter was not applied: the reading stops.

use super::{Access, note, number, root};
use crate::config::{Connection, Credential, Part, under};
use crate::connector::{Connector, Cursor, Item, Paging, Plan, Sink, Start};
use crate::failure::{Code, Failure};
use crate::fields::plain;
use crate::http::{Client, check_secure};
use crate::json::{at, scalar, text_at};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use silene_model::{
    Agent, Concept, DateSpan, EventKind, IdentifierKind, Link, NoteKind, Participation, Record,
    Relation, Right, RightScope, Role, SensitiveKind, SourceRecord, Text, Tie, Title, Visibility,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use url::Url;

const PAGE: usize = 100;
const LOGIN: &str = "query Login($username: String, $password: String) \
     { login(username: $username, password: $password) { jwt } }";
const OBJECTS: &str = "query Objects($access: [Int], $bundles: [String], $start: Int, $limit: Int) \
     { search(table: \"ca_objects\", search: \"*\", checkAccess: $access, bundles: $bundles, \
     start: $start, limit: $limit) { count result { id bundles { code values { value } } } } }";

/// Codes, not their names; and a separator that no code holds, since the codes
/// of related rows come joined.
const ACCESS: &str = "access%convertCodesToIdno=0&delimiter=|";
const BUNDLES: [&str; 16] = [
    "ca_objects.object_id",
    "ca_objects.idno",
    "ca_objects.type_id%convertCodesToDisplayText=1",
    "ca_objects.preferred_labels.name",
    "ca_objects.description",
    "ca_objects.date.dates_value",
    "ca_objects.credit_line",
    "ca_objects.lastModified%dateFormat=iso8601",
    "ca_objects.related.object_id",
    "ca_objects.related.preferred_labels.name",
    "ca_entities.entity_id",
    "ca_entities.preferred_labels.displayname",
    "ca_objects_x_entities.entity_id",
    "ca_objects_x_entities.type_id%convertCodesToIdno=1&delimiter=|",
    "ca_collections.collection_id",
    "ca_collections.preferred_labels.name",
];
const ACCESSES: [&str; 4] = [
    "ca_objects",
    "ca_objects.related",
    "ca_entities",
    "ca_collections",
];

/// What leads from an object to another.
const OTHERS: [&str; 6] = [
    "related",
    "parent",
    "children",
    "siblings",
    "hierarchy",
    "branch",
];

const LABEL: &str = "preferred_labels.name";

pub struct CollectiveAccess {
    client: Client,
    root: Url,
    credential: Credential,
    public: BTreeSet<u32>,
    own: Vec<String>,
    parts: BTreeMap<String, Part>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Position {
    start: usize,
}

type Bundles = HashMap<String, Vec<String>>;

impl CollectiveAccess {
    pub fn new(connection: &Connection, access: &Access<'_>) -> Result<Self, Failure> {
        let options = &connection.options;
        let codes = match &options.public_when {
            None => BTreeSet::from([1]),
            Some(when) => when.values.iter().filter_map(|v| v.parse().ok()).collect(),
        };
        // 0 is its "not accessible to public".
        if codes.is_empty() || codes.contains(&0) {
            return Err(Failure::new(Code::BadConfiguration, "public_when"));
        }
        // One bundle's code may hold options, which could change what is read;
        // one of another row would name what that row hides.
        let simple = |f: &String| {
            let mut parts = f.split('.');
            parts.next() == Some("ca_objects")
                && !parts.any(|p| OTHERS.contains(&p))
                && f.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "_.".contains(c))
        };
        if !options.fields.iter().all(simple) {
            return Err(Failure::new(Code::BadConfiguration, "fields"));
        }
        let credential = connection
            .secret(access.secrets)?
            .ok_or_else(|| Failure::new(Code::MissingSecret, "CollectiveAccess"))?;
        Ok(Self {
            client: access.client(connection)?,
            root: root(&connection.url()?, &["/service.php", "/index.php"]),
            credential,
            public: codes,
            own: options.fields.clone(),
            parts: options.parts.clone(),
        })
    }

    /// A client that carries a token.
    fn session(&self) -> Result<Client, Failure> {
        let token = match &self.credential {
            Credential::Key { key, .. } => key.clone(),
            Credential::Password { user, password } => {
                // The address must be safe before the password leaves.
                check_secure(&self.root)?;
                let data = ask(
                    &self.client,
                    &under(&self.root, "service.php/Auth"),
                    LOGIN,
                    &json!({"username": user, "password": password}),
                )?;
                text_at(&data, "login.jwt").ok_or_else(|| Failure::from(Code::AccessDenied))?
            }
        };
        let bearer = format!("Bearer {token}");
        self.client
            .clone()
            .with_header(&self.root, "authorization", bearer)
    }

    fn convert(&self, row: &Value) -> Result<Item, Failure> {
        let found = bundles(row);
        let one = |code: &str| {
            let values = found.get(code)?;
            values.iter().find(|v| !v.trim().is_empty()).cloned()
        };
        let id = one("ca_objects.object_id")
            .filter(|id| text_at(row, "id").as_ref() == Some(id))
            .ok_or_else(|| Failure::new(Code::NotUnderstood, "an object without identifier"))?;
        let codes = access_codes(&found, "ca_objects");
        if codes.len() != 1 || !self.is_public(codes[0]) {
            return Err(Failure::new(Code::PrivateServed, "CollectiveAccess"));
        }
        // Better not shown than outside a collection that is excluded.
        let collections = match self.related(&found, "ca_collections", "collection_id", LABEL) {
            Ok(collections) => collections,
            Err(why) => {
                let reason = why.to_string();
                let id = Some(id);
                return Ok(Item::Failed { id, reason });
            }
        };
        let mut record = Record {
            id,
            modified: one("ca_objects.lastModified"),
            ..Record::default()
        };
        if let Some(value) = one("ca_objects.idno") {
            record
                .identifiers
                .push(number(value, IdentifierKind::Inventory));
        }
        // What it writes for an object without a title.
        if let Some(name) = one("ca_objects.preferred_labels.name").filter(|n| n != "[BLANK]") {
            record.titles.push(Title {
                text: Text::new(plain(&name)),
                ..Title::default()
            });
        }
        record
            .types
            .extend(one("ca_objects.type_id").map(Concept::label));
        for text in found.get("ca_objects.description").into_iter().flatten() {
            record.notes.push(note(NoteKind::Description, plain(text)));
        }
        if let Some(day) = one("ca_objects.date.dates_value") {
            record.event_mut(EventKind::Production).date = Some(DateSpan::parse(day.as_str()));
        }
        if let Some(credit) = one("ca_objects.credit_line") {
            record.rights.push(Right {
                scope: RightScope::Work,
                credit: Some(Text::new(plain(&credit))),
                ..Right::default()
            });
        }
        let related = self.related(&found, "ca_objects.related", "object_id", LABEL);
        let (related, unread) = match related {
            Ok(related) => (related, None),
            Err(why) => (Vec::new(), Some(why)),
        };
        for (other, name) in related {
            record.relations.push(Relation::Related {
                link: Link {
                    label: Some(Text::new(name)),
                    record_id: Some(other),
                    uri: None,
                },
                label: None,
            });
        }
        for (_, name) in collections {
            record.collections.push(Concept::label(name));
        }
        for field in &self.own {
            let values = found.get(field).into_iter().flatten();
            let values: Vec<Text> = values.map(|v| Text::new(plain(v))).collect();
            if !values.is_empty() {
                record.extra.insert(field.clone(), values);
            }
        }
        let mut out = SourceRecord::new(record, Visibility::Public);
        if let Some(why) = unread {
            out.not_read("ca_objects.related", why.to_string());
        }
        if let Err(why) = self.people(&found, &mut out) {
            // Better no author than another's.
            out.not_read("ca_entities", why.to_string());
        }
        Ok(out.into())
    }

    /// Adds the public people. Most institutions name their part in a word of
    /// their own: only the person can say that one gave the thing.
    fn people(&self, found: &Bundles, out: &mut SourceRecord) -> Result<(), Failure> {
        let names = self.related(
            found,
            "ca_entities",
            "entity_id",
            "preferred_labels.displayname",
        )?;
        let list = |name: &str| {
            found
                .get(name)
                .into_iter()
                .flatten()
                .flat_map(|v| v.split('|'))
        };
        let ties: Vec<&str> = list("ca_objects_x_entities.entity_id").collect();
        let codes: Vec<&str> = list("ca_objects_x_entities.type_id").collect();
        if ties.len() != codes.len() {
            let detail = "the ties of ca_entities do not line up";
            return Err(Failure::new(Code::NotUnderstood, detail));
        }
        for (id, code) in ties.into_iter().zip(codes) {
            let Some((_, name)) = names.iter().find(|(other, _)| other == id) else {
                continue;
            };
            let agent = Agent::named(name.as_str());
            let (kind, role) = match (self.parts.get(code), part(code)) {
                (Some(Part::Author), _) => (EventKind::Production, Role::Creator),
                (Some(Part::Contributor), _) => (EventKind::Production, Role::Contributor),
                (Some(Part::Publisher), _) => (EventKind::Publication, Role::Publisher),
                (Some(Part::Hidden), _) => {
                    out.withhold(SensitiveKind::Other, format!("ca_entities.{code}"));
                    continue;
                }
                (None, Some(known)) => known,
                (None, None) => {
                    let word = code.to_owned();
                    out.ties.push(Tie { word, agent });
                    continue;
                }
            };
            let event = out.record.event_mut(kind);
            event.participations.push(Participation {
                agent,
                role,
                ..Participation::default()
            });
        }
        Ok(())
    }

    fn is_public(&self, code: Option<u32>) -> bool {
        code.is_some_and(|c| self.public.contains(&c))
    }

    /// The public related rows: identifier and label. Identifiers, codes and
    /// labels come as three lists: unless they line up, nothing is guessed.
    fn related(
        &self,
        found: &Bundles,
        table: &str,
        key: &str,
        label: &str,
    ) -> Result<Vec<(String, String)>, Failure> {
        let list = |name: &str| {
            found
                .get(&format!("{table}.{name}"))
                .cloned()
                .unwrap_or_default()
        };
        let (ids, names) = (list(key), list(label));
        let codes = access_codes(found, table);
        if codes.is_empty() && ids.iter().all(|id| id.trim().is_empty()) {
            return Ok(Vec::new());
        }
        if ids.len() != codes.len() || names.len() != codes.len() {
            let detail = format!("the lists of {table} do not line up");
            return Err(Failure::new(Code::NotUnderstood, detail));
        }
        let rows = ids.into_iter().zip(names).zip(codes);
        Ok(rows
            .filter(|(_, code)| self.is_public(*code))
            .map(|(row, _)| row)
            .collect())
    }
}

/// The part of a person in a thing, by the codes of its usual profiles.
fn part(code: &str) -> Option<(EventKind, Role)> {
    Some(match code {
        "creator" | "author" | "artist" | "maker" | "architect" | "designer" | "documentarian" => {
            (EventKind::Production, Role::Creator)
        }
        "photographer" => (EventKind::Production, Role::Photographer),
        "contributor" | "performer" | "editor" | "illustrator" | "engraver" | "translator" => {
            (EventKind::Production, Role::Contributor)
        }
        "publisher" => (EventKind::Publication, Role::Publisher),
        "printer" => (EventKind::Publication, Role::Printer),
        _ => return None,
    })
}

/// The access codes of a table, `None` for what is not one.
fn access_codes(found: &Bundles, table: &str) -> Vec<Option<u32>> {
    let values = found.get(&format!("{table}.access"));
    values
        .into_iter()
        .flatten()
        .flat_map(|v| v.split('|'))
        .map(|c| c.trim().parse().ok())
        .collect()
}

fn bundles(row: &Value) -> Bundles {
    let list = row.get("bundles").and_then(Value::as_array);
    list.into_iter()
        .flatten()
        .filter_map(|b| {
            let code = text_at(b, "code")?;
            let values = b.get("values")?.as_array()?.iter();
            let values = values.filter_map(|v| v.get("value").and_then(scalar));
            // It gives the code back with or without the options asked for.
            let code = code.split('%').next().unwrap_or(&code).to_owned();
            Some((code, values.collect()))
        })
        .collect()
}

fn ask(client: &Client, url: &Url, query: &str, variables: &Value) -> Result<Value, Failure> {
    let answer = client.post_json(url, &json!({"query": query, "variables": variables}))?;
    let mut body = answer.json()?;
    if body.get("ok") != Some(&Value::Bool(true)) {
        return Err(Failure::new(Code::ProtocolError, "CollectiveAccess"));
    }
    Ok(body.get_mut("data").map(Value::take).unwrap_or_default())
}

impl Connector for CollectiveAccess {
    fn plan(&self, _: Option<&str>) -> Result<Plan, Failure> {
        Ok(Plan::Full)
    }

    fn read(&self, start: &Start, sink: Sink<'_>) -> Result<Cursor, Failure> {
        let mut session = self.session()?;
        let mut here: Position = start
            .resume
            .as_deref()
            .and_then(|c| serde_json::from_str(c).ok())
            .unwrap_or_default();
        let mut asked: Vec<String> = BUNDLES.iter().map(|b| (*b).to_owned()).collect();
        asked.extend(ACCESSES.iter().map(|table| format!("{table}.{ACCESS}")));
        asked.extend(self.own.iter().cloned());
        let url = under(&self.root, "service.php/Search");
        let mut paging = Paging::new();
        loop {
            paging.next(&here.start.to_string())?;
            let variables = json!({
                "access": self.public,
                "bundles": asked,
                "start": here.start,
                "limit": PAGE,
            });
            let data = match ask(&session, &url, OBJECTS, &variables) {
                // The token lasts less than a long reading.
                Err(f) if f.code == Code::AccessDenied => {
                    session = self.session()?;
                    ask(&session, &url, OBJECTS, &variables)?
                }
                data => data?,
            };
            let rows = at(&data, "search.result").and_then(Value::as_array);
            let rows = rows.map(Vec::as_slice).unwrap_or_default();
            let total = at(&data, "search.count")
                .and_then(Value::as_u64)
                .ok_or_else(|| Failure::new(Code::NotUnderstood, "no count"))?;
            sink(Item::Announced(total))?;
            paging.got(rows.iter().filter_map(|r| text_at(r, "id")))?;
            for row in rows {
                sink(self.convert(row)?)?;
            }
            here.start += rows.len();
            if rows.len() < PAGE {
                break;
            }
            let point = serde_json::to_string(&here).unwrap_or_default();
            sink(Item::Checkpoint(point))?;
        }
        // Its search tells neither the changes nor the deletions.
        Ok(None)
    }
}
