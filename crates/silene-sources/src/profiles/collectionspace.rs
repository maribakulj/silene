//! CollectionSpace, through the gateway of its public browser: only the
//! objects the museum published there. A newer gateway answers at
//! `…/es/_search`, an older one at `…/es/doc/_search`.

use super::{Access, media, note, number, root};
use crate::config::{Connection, under};
use crate::connector::{Connector, Cursor, Item, Paging, Sink, Start};
use crate::failure::{Code, Failure};
use crate::fields::Fields;
use crate::http::Client;
use crate::json::{at, scalar, server_time, text_at};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use silene_model::{
    Agent, AgentKind, Attribution, Certainty, Concept, DateSpan, Dimension, EventKind,
    IdentifierKind, MediaKind, NoteKind, Participation, Place, Point, Record, Right, RightScope,
    Role, SensitiveKind, SourceRecord, Subject, SubjectKind, Text, Title, TitleKind, Visibility,
};
use url::Url;

const PAGE: usize = 100;
const PATHS: [&str; 2] = ["es/_search", "es/doc/_search"];

pub struct CollectionSpace {
    client: Client,
    /// "https://core.example.org/gateway/core".
    gateway: Url,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Position {
    after: Option<Value>,
    began: Option<String>,
}

impl CollectionSpace {
    pub fn new(connection: &Connection, access: &Access<'_>) -> Result<Self, Failure> {
        Ok(Self {
            client: access.client(connection)?,
            gateway: root(&connection.url()?, &["/es/", "/cspace-services"]),
        })
    }

    fn convert(&self, row: &Value) -> SourceRecord {
        convert(row, |image, size| {
            let path = format!("cspace-services/media/{image}/blob/derivatives/{size}/content");
            under(&self.gateway, &path).into()
        })
    }
}

/// The words of a value, which may be a reference to an authority:
/// "urn:cspace:…:item:name(Mexico17)'Mexico'".
fn words(value: &Value) -> Option<String> {
    let text = scalar(value)?;
    if !text.starts_with("urn:cspace:") {
        return Some(text);
    }
    let quoted = text.split_once('\'')?.1.strip_suffix('\'')?;
    Some(quoted.replace("''", "'").trim().to_owned()).filter(|t| !t.is_empty())
}

fn each(fields: &Fields<'_>, key: &str, part: &str) -> Vec<String> {
    let of = |v: &Value| words(if part.is_empty() { v } else { v.get(part)? });
    fields.list(key).into_iter().filter_map(of).collect()
}

/// A role as cataloguers write it, with their doubt: "creator (uncertain)".
fn maker(name: String, kind: AgentKind, role: Option<String>) -> Participation {
    let label = role.unwrap_or_default();
    let low = label.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| low.contains(w));
    let known = if low.is_empty() {
        Role::Creator
    } else if has(&["photograph"]) {
        Role::Photographer
    } else if has(&["publisher"]) {
        Role::Publisher
    } else if has(&["printer"]) {
        Role::Printer
    } else if has(&["patron", "commission"]) {
        Role::Commissioner
    } else if has(&[
        "artist",
        "creator",
        "maker",
        "painter",
        "sculptor",
        "author",
        "architect",
        "designer",
        "potter",
        "weaver",
        "carver",
        "draftsman",
    ]) {
        Role::Creator
    } else {
        Role::Contributor
    };
    let words: Vec<&str> = low.split(|c: char| !c.is_alphanumeric()).collect();
    let spaced = format!(" {} ", words.join(" "));
    let attribution = [
        ("attributed", Attribution::AttributedTo),
        ("workshop", Attribution::WorkshopOf),
        ("studio of", Attribution::WorkshopOf),
        ("circle", Attribution::CircleOf),
        ("follower", Attribution::FollowerOf),
        ("manner", Attribution::MannerOf),
        (" after ", Attribution::After),
        (" copy ", Attribution::After),
    ]
    .into_iter()
    // Neither a crafter nor a copyist.
    .find(|(word, _)| spaced.contains(word))
    .map_or(Attribution::Direct, |(_, a)| a);
    Participation {
        agent: Agent {
            kind,
            ..Agent::named(name)
        },
        role: known,
        attribution_label: (!attribution.is_direct()).then(|| Text::new(&label)),
        role_label: (!label.is_empty()).then(|| Concept::label(&label)),
        attribution,
        certainty: if has(&["uncertain", "probabl", "possibl", "?"]) {
            Certainty::Uncertain
        } else {
            Certainty::Stated
        },
        extent: None,
    }
}

fn date(group: &Value) -> Option<DateSpan> {
    let display = text_at(group, "dateDisplayDate").map(Text::new);
    let point = |prefix: &str| {
        let part = |name: &str| at(group, &format!("{prefix}{name}")).and_then(Value::as_i64);
        let year = i32::try_from(part("Year")?).ok()?;
        let before = at(group, &format!("{prefix}Era"))
            .and_then(words)
            .is_some_and(|e| e.to_lowercase().starts_with("b"));
        let year = if before { 1 - year } else { year };
        let small = |n: Option<i64>| n.and_then(|n| u8::try_from(n).ok());
        Point::new(year, small(part("Month")), small(part("Day")))
    };
    // "after", "circa": what the source says of a bound besides its day.
    let said = |prefix: &str| {
        let word = at(group, &format!("{prefix}Certainty")).and_then(words);
        word.map(|w| w.to_lowercase()).unwrap_or_default()
    };
    let (begin, end) = (point("dateEarliestSingle"), point("dateLatest"));
    let (first, last) = (said("dateEarliestSingle"), said("dateLatest"));
    if display.is_none() && begin.is_none() && end.is_none() {
        return None;
    }
    // Its bounds are whole years with a month and a day filled in.
    let year = |p: Option<Point>, first: bool| {
        p.map(|p| match (p.month, p.day, first) {
            (Some(1), Some(1), true) | (Some(12), Some(31), false) => Point::year(p.year),
            _ => p,
        })
    };
    let mut out = DateSpan::stated(
        display,
        year(begin, true),
        year(end.or(begin), end.is_none()),
    );
    match (first.as_str(), last.as_str()) {
        ("after", _) if end.is_none() => out.end = None,
        ("before", _) if end.is_none() => out.begin = None,
        ("" | "after" | "before", "" | "after" | "before") => {}
        _ => out.approximate = true,
    }
    Some(out)
}

fn convert(row: &Value, image: impl Fn(&str, &str) -> String) -> SourceRecord {
    let fields = Fields::of(row);
    let common = |name: &str| format!("collectionobjects_common:{name}");
    let shared = |name: &str| format!("collectionspace_denorm:{name}");
    let mut record = Record {
        id: fields.text("ecm:name").unwrap_or_default(),
        modified: fields.text("collectionspace_core:updatedAt"),
        ..Record::default()
    };

    for title in fields.list(&common("titleGroupList")) {
        let first = record.titles.is_empty();
        if let Some(text) = text_at(title, "title") {
            record.titles.push(Title {
                text: Text::new(text),
                kind: if first {
                    TitleKind::Preferred
                } else {
                    TitleKind::Alternative
                },
            });
        }
        for other in title
            .get("titleTranslationSubGroupList")
            .into_iter()
            .flat_map(rows)
        {
            if let Some(text) = text_at(other, "titleTranslation") {
                record.titles.push(Title {
                    text: Text::new(text),
                    kind: TitleKind::Translated,
                });
            }
        }
    }
    let names = {
        let mut names = each(&fields, &shared("objectNameList"), "objectName");
        for part in ["objectNameControlled", "objectName"] {
            names.extend(each(&fields, &common("objectNameList"), part));
        }
        let mut seen = std::collections::BTreeSet::new();
        names.retain(|n| seen.insert(n.to_lowercase()));
        names
    };
    record.types.extend(names.into_iter().map(Concept::label));
    if let Some(value) = fields.text(&common("objectNumber")) {
        record
            .identifiers
            .push(number(value, IdentifierKind::Inventory));
    }
    for other in fields.list(&common("otherNumberList")) {
        if let Some(value) = text_at(other, "numberValue") {
            let mut one = number(value, IdentifierKind::Other);
            one.source = at(other, "numberType").and_then(words);
            record.identifiers.push(one);
        }
    }
    for (key, kind) in [
        ("briefDescriptions", NoteKind::Description),
        ("contentDescription", NoteKind::Description),
        ("physicalDescription", NoteKind::Description),
    ] {
        let notes = each(&fields, &common(key), "");
        record
            .notes
            .extend(notes.into_iter().map(|t| note(kind, t)));
    }

    for (group, name, kind) in [
        (
            "objectProductionPersonGroupList",
            "objectProductionPerson",
            AgentKind::Person,
        ),
        (
            "objectProductionOrganizationGroupList",
            "objectProductionOrganization",
            AgentKind::Group,
        ),
    ] {
        for one in fields.list(&common(group)) {
            let role = one.get(format!("{name}Role").as_str()).and_then(words);
            if let Some(who) = one.get(name).and_then(words) {
                let made = record.event_mut(EventKind::Production);
                made.participations.push(maker(who, kind, role));
            }
        }
    }
    let peoples = each(
        &fields,
        &common("objectProductionPeopleGroupList"),
        "objectProductionPeople",
    );
    let places = each(
        &fields,
        &common("objectProductionPlaceGroupList"),
        "objectProductionPlace",
    );
    let techniques = each(&fields, &common("techniqueGroupList"), "technique");
    let mut dates = fields
        .list(&common("objectProductionDateGroupList"))
        .into_iter()
        .filter_map(date);
    if let Some(day) = dates.next() {
        record.event_mut(EventKind::Production).date = Some(day);
    }
    if !peoples.is_empty() || !places.is_empty() {
        let made = record.event_mut(EventKind::Production);
        made.cultures
            .extend(peoples.into_iter().map(Concept::label));
        made.places.extend(places.into_iter().map(Place::named));
    }
    record
        .techniques
        .extend(techniques.into_iter().map(Concept::label));
    let materials = each(&fields, &shared("materialGroupList"), "material");
    record
        .materials
        .extend(materials.into_iter().map(Concept::label));

    for part in fields.list(&common("measuredPartGroupList")) {
        let of = text_at(part, "measuredPart");
        let summary = text_at(part, "dimensionSummary");
        let before = record.dimensions.len();
        for one in part.get("dimensionSubGroupList").into_iter().flat_map(rows) {
            let (Some(kind), Some(value)) = (
                text_at(one, "dimension"),
                one.get("value").and_then(Value::as_f64),
            ) else {
                continue;
            };
            record.dimensions.push(Dimension {
                kind: Concept::label(kind),
                value: Some(value),
                unit: at(one, "measurementUnit").and_then(words),
                part: of.clone(),
                display: None,
            });
        }
        if let Some(text) = summary {
            match record.dimensions.get_mut(before) {
                Some(first) => first.display = Some(Text::new(text)),
                None => record.dimensions.push(Dimension {
                    part: of,
                    display: Some(Text::new(text)),
                    ..Dimension::default()
                }),
            }
        }
    }

    let mut named = std::collections::BTreeSet::new();
    let mut about = |record: &mut Record, name: String, kind: SubjectKind| {
        if named.insert(name) {
            record.subjects.push(Subject {
                kind,
                depicted: false,
            });
        }
    };
    for (key, agent) in [
        ("contentPersons", AgentKind::Person),
        ("contentOrganizations", AgentKind::Group),
    ] {
        for name in each(&fields, &common(key), "") {
            let agent = Agent {
                kind: agent,
                ..Agent::named(&name)
            };
            about(&mut record, name, SubjectKind::Agent { agent });
        }
    }
    for name in each(&fields, &common("contentPlaces"), "") {
        let place = Place::named(&name);
        about(&mut record, name, SubjectKind::Place { place });
    }
    let concepts = [
        each(&fields, &common("contentConcepts"), ""),
        each(&fields, &common("contentEvents"), ""),
        // Everything above again, and what has no list of its own.
        each(&fields, &shared("contentSubjectList"), "subject"),
    ];
    for name in concepts.concat() {
        let concept = Concept::label(&name);
        about(&mut record, name, SubjectKind::Concept { concept });
    }

    for (key, part, scope) in [
        ("rightsGroupList", "rightStatement", RightScope::Work),
        (
            "rightsGroupList",
            "standardizedRightStatement",
            RightScope::Work,
        ),
        (
            "rightsInGroupList",
            "rightReproductionStatement",
            RightScope::Image,
        ),
    ] {
        for statement in each(&fields, &common(key), part) {
            record.rights.push(Right {
                scope,
                statement: Some(Text::new(statement)),
                ..Right::default()
            });
        }
    }
    for credit in each(&fields, &shared("creditLine"), "") {
        record.rights.push(Right {
            credit: Some(Text::new(credit)),
            ..Right::default()
        });
    }
    let found = each(&fields, &common("fieldCollectors"), "");
    if !found.is_empty() {
        let find = record.event_mut(EventKind::Find);
        find.participations
            .extend(found.into_iter().map(|name| Participation {
                agent: Agent::named(name),
                role: Role::Finder,
                ..Participation::default()
            }));
    }
    if let Some(day) = fields
        .get(&common("fieldCollectionDateGroup"))
        .and_then(date)
    {
        record.event_mut(EventKind::Find).date = Some(day);
    }
    for show in fields.list(&shared("exhibition")) {
        if let Some(name) = text_at(show, "title") {
            let mut event = silene_model::Event::new(EventKind::Exhibition);
            event.label = Some(Concept::label(name));
            record.events.push(event);
        }
    }
    for department in each(&fields, &common("responsibleDepartments"), "") {
        // A code of its option list: "decorative-arts".
        record
            .collections
            .push(Concept::label(department.replace('-', " ")));
    }
    for csid in each(&fields, &shared("mediaCsid"), "") {
        // An identifier, and part of an address.
        if csid.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
            record
                .media
                .push(media(image(&csid, "OriginalJpeg"), MediaKind::Image));
            record
                .media
                .push(media(image(&csid, "Small"), MediaKind::Thumbnail));
        }
    }
    for link in fields.list(&common("publishedRelatedLinkGroupList")) {
        record.relations.push(silene_model::Relation::Related {
            link: silene_model::Link {
                label: text_at(link, "descriptiveTitle").map(Text::new),
                record_id: None,
                uri: text_at(link, "relatedLink"),
            },
            label: None,
        });
    }

    // The gateway only answers with what the museum published.
    let mut out = SourceRecord::new(record, Visibility::Public);
    // It answers with these too.
    fields.withhold(
        &mut out,
        SensitiveKind::Storage,
        &common("computedCurrentLocation"),
    );
    fields.withhold(
        &mut out,
        SensitiveKind::Storage,
        "collectionspace_denorm:currentLocation",
    );
    fields.skip(&[
        "ecm:primaryType",
        "ecm:currentLifeCycleState",
        "collectionspace_core:uri",
        "collectionspace_core:refName",
        "collectionspace_core:updatedBy",
        "collectionspace_core:createdBy",
        "collectionspace_core:createdAt",
        "collectionspace_core:tenantId",
        "collectionspace_denorm:title",
        "collectionspace_denorm:hasMedia",
        "collectionspace_denorm:prodYears",
        "collectionspace_denorm:collectionYears",
        "collectionobjects_common:publishToList",
        "collectionobjects_common:materialGroupList",
        "collectionobjects_common:collection",
    ]);
    fields.finish(&mut out, "");
    out
}

fn rows(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

impl Connector for CollectionSpace {
    fn read(&self, start: &Start, sink: Sink<'_>) -> Result<Cursor, Failure> {
        let mut here: Position = start
            .resume
            .as_deref()
            .and_then(|c| serde_json::from_str(c).ok())
            .unwrap_or_default();
        // Each profile of CollectionSpace adds its number to the type.
        let mut wanted = vec![json!({"prefix": {"ecm:primaryType": "CollectionObject"}})];
        if let Some(since) = &start.since {
            // The one form its dates are read in: with milliseconds.
            let since = since.trim_end_matches('Z');
            let changed =
                json!({"collectionspace_core:updatedAt": {"gte": format!("{since}.000Z")}});
            wanted.push(json!({"range": changed}));
        }
        let mut path = None;
        let mut paging = Paging::new();
        loop {
            let mut ask = json!({
                "size": PAGE,
                "track_total_hits": true,
                "query": {"bool": {"filter": wanted}},
                "sort": [{"ecm:name": "asc"}],
            });
            if let Some(after) = &here.after {
                ask["search_after"] = after.clone();
            }
            paging.next(&ask.to_string())?;
            let post = |p: &str| self.client.post_json(&under(&self.gateway, p), &ask);
            let answer = match path {
                Some(p) => post(p)?,
                None => {
                    let first = post(PATHS[0]);
                    let gone = |f: &Failure| matches!(f.code, Code::NotFound | Code::AccessDenied);
                    match first {
                        Err(f) if gone(&f) => {
                            path = Some(PATHS[1]);
                            post(PATHS[1])?
                        }
                        first => {
                            path = Some(PATHS[0]);
                            first?
                        }
                    }
                }
            };
            here.began = here.began.or_else(|| server_time(&answer));
            let body = answer.json()?;
            let Some(hits) = at(&body, "hits.hits").and_then(Value::as_array) else {
                return Err(Failure::new(Code::NotUnderstood, "no hits"));
            };
            let total = at(&body, "hits.total.value")
                .or_else(|| at(&body, "hits.total"))
                .and_then(Value::as_u64);
            if let Some(total) = total {
                sink(Item::Announced(total))?;
            }
            paging.got(hits.iter().filter_map(|h| text_at(h, "_id")))?;
            for hit in hits {
                let source = hit.get("_source").unwrap_or(&Value::Null);
                sink(self.convert(source).into())?;
            }
            here.after = hits.last().and_then(|h| h.get("sort")).cloned();
            if hits.len() < PAGE || here.after.is_none() {
                break;
            }
            let point = serde_json::to_string(&here).unwrap_or_default();
            sink(Item::Checkpoint(point))?;
        }
        Ok(here.began)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crafter_is_no_copy_after_someone() {
        for (role, want) in [
            ("crafter", Attribution::Direct),
            ("copyist", Attribution::Direct),
            ("after", Attribution::After),
            ("copy after", Attribution::After),
            ("artist (attributed to)", Attribution::AttributedTo),
        ] {
            let made = maker("X".into(), AgentKind::Person, Some(role.into()));
            assert_eq!(made.attribution, want, "{role}");
        }
    }

    #[test]
    fn a_bound_is_as_sure_as_the_source_says() {
        let of = |certainty: &str| {
            let certainty = format!("urn:cspace:x:item:name({certainty})'{certainty}'");
            let group = json!({"dateEarliestSingleYear": 1850, "dateEarliestSingleMonth": 1,
                "dateEarliestSingleDay": 1, "dateEarliestSingleCertainty": certainty});
            let read = date(&group).unwrap();
            let years = (read.begin.map(|p| p.year), read.end.map(|p| p.year));
            (years, read.approximate)
        };
        assert_eq!(of("After"), ((Some(1850), None), false));
        assert_eq!(of("Before"), ((None, Some(1850)), false));
        assert_eq!(of("Circa"), ((Some(1850), Some(1850)), true));
    }
}
