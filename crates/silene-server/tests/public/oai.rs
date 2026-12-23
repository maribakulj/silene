use super::*;
use silene_formats::xml::{Element, parse};
use std::{collections::BTreeMap, path::Path};

/// A schema that knows both what OAI-PMH says and what it carries.
fn validator() -> uppsala::XsdValidator {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/xsd");
    let both = r#"<schema xmlns="http://www.w3.org/2001/XMLSchema"
        targetNamespace="urn:silene:test">
      <import namespace="http://www.openarchives.org/OAI/2.0/" schemaLocation="OAI-PMH.xsd"/>
      <import namespace="http://www.openarchives.org/OAI/2.0/oai_dc/" schemaLocation="oai_dc.xsd"/>
      <import namespace="http://purl.org/dc/elements/1.1/" schemaLocation="simpledc20021212.xsd"/>
      <import namespace="http://www.w3.org/XML/1998/namespace" schemaLocation="xml.xsd"/>
      <import namespace="http://www.lido-schema.org" schemaLocation="lido-as-is.xsd"/>
      <import namespace="urn:isbn:1-931666-22-9" schemaLocation="ead-as-is.xsd"/>
    </schema>"#;
    let schema = uppsala::parse(both).unwrap();
    uppsala::XsdValidator::from_schema_with_base_path(&schema, Some(&folder)).unwrap()
}

async fn ask(app: &App, query: &str) -> Element {
    let reply = app.get(&format!("/oai?{query}")).await;
    assert_eq!(reply.status, StatusCode::OK, "{query}");
    assert_eq!(reply.header("content-type"), "text/xml; charset=utf-8");
    parse(reply.body.as_slice()).unwrap()
}

fn code(answer: &Element) -> &str {
    answer
        .first("error")
        .map_or("", |e| e.attr("code").unwrap())
}

#[tokio::test]
async fn follows_the_schema() {
    let app = App::full();
    catalogue::incremental(&app.store, "musee", &[], &["1990.4"], 1);
    app.wait(5);
    let validator = validator();
    let errors = |text: &str| validator.validate(&uppsala::parse(text).unwrap());
    let id = format!(
        "oai:catalogue.example.org:{}",
        public_id("musee", "1987.12.3")
    );
    for query in [
        "verb=Identify",
        "verb=ListMetadataFormats",
        &format!("verb=ListMetadataFormats&identifier={id}"),
        "verb=ListSets",
        "verb=ListIdentifiers&metadataPrefix=oai_dc",
        "verb=ListRecords&metadataPrefix=oai_dc",
        "verb=ListRecords&metadataPrefix=oai_dc&set=source.archives&from=2026-12-01&until=2026-12-31",
        &format!("verb=GetRecord&metadataPrefix=oai_dc&identifier={id}"),
        "verb=Nothing",
        "verb=ListRecords&metadataPrefix=marc",
        "verb=ListRecords&metadataPrefix=lido",
        "verb=ListIdentifiers&metadataPrefix=ead",
        "verb=ListRecords&metadataPrefix=ead",
        "",
    ] {
        let reply = app.get(&format!("/oai?{query}")).await;
        let found = errors(reply.text());
        assert!(
            found.is_empty(),
            "{query}: {found:?}\n{:.600}",
            reply.text()
        );
    }
    // What stands in a LIDO answer, by its own schema.
    let lido = app.get("/oai?verb=ListRecords&metadataPrefix=lido").await;
    let records = lido.text().split("<metadata>").skip(1);
    let records: Vec<&str> = records
        .map(|r| r.split("</metadata>").next().unwrap())
        .collect();
    assert!(records.len() > 3);
    for record in records {
        assert_eq!(silene_formats::lido::validate(record), [""; 0]);
    }
    // The validator does refuse something, outside and inside a record.
    let identify = app.get("/oai?verb=Identify").await;
    let wrong = identify.text().replace("persistent", "sometimes");
    assert!(!errors(&wrong).is_empty());
    let record = app
        .get(&format!(
            "/oai?verb=GetRecord&metadataPrefix=oai_dc&identifier={id}"
        ))
        .await;
    let wrong = record.text().replace("dc:creator", "dc:painter");
    assert!(!errors(&wrong).is_empty());
}

#[tokio::test]
async fn answers_the_six_verbs() {
    let app = App::full();
    let answer = ask(&app, "verb=Identify").await;
    let identify = answer.first("Identify").unwrap();
    for (name, value) in [
        ("repositoryName", "Musée & archives"),
        ("baseURL", "https://catalogue.example.org/oai"),
        ("adminEmail", "no-contact-given@silene.invalid"),
        ("earliestDatestamp", "2026-12-23T12:00:01Z"),
        ("deletedRecord", "persistent"),
    ] {
        assert_eq!(identify.first(name).unwrap().text(), value);
    }
    let sets = ask(&app, "verb=ListSets").await;
    let sets = sets.descendants("setSpec");
    let sets: Vec<String> = sets.into_iter().map(Element::text).collect();
    for (set, count) in [
        ("source.archives", 28),
        ("collection.fonds-local", 1),
        ("source.musee", 3),
    ] {
        assert!(sets.contains(&set.to_owned()));
        let query = format!("verb=ListIdentifiers&metadataPrefix=oai_dc&set={set}");
        let list = ask(&app, &query).await;
        assert_eq!(list.descendants("header").len(), count, "{set}");
    }

    let get = "verb=GetRecord&metadataPrefix=oai_dc\
               &identifier=oai:catalogue.example.org:musee_expo-2019";
    let record = ask(&app, get).await;
    let dc = record
        .at(&["GetRecord", "record", "metadata", "dc"])
        .unwrap();
    assert_eq!(dc.first("title").unwrap().text(), "Regards sur le port");
    let request = record.first("request").unwrap();
    assert_eq!(request.attr("metadataPrefix"), Some("oai_dc"));
    catalogue::incremental(&app.store, "musee", &[], &["expo-2019"], 1);
    let gone = ask(&app, get).await;
    let header = gone.at(&["GetRecord", "record", "header"]).unwrap();
    assert_eq!(header.attr("status"), Some("deleted"));
    assert!(gone.descendants("metadata").is_empty());
}

#[tokio::test]
async fn says_what_is_wrong() {
    let app = App::full();
    const LIST: &str = "verb=ListRecords&metadataPrefix=oai_dc";
    const ID: &str = "identifier=oai:catalogue.example.org";
    for (query, expected) in [
        ("", "badVerb"),
        ("verb=", "badVerb"),
        ("verb=identify", "badVerb"),
        ("verb=Identify&verb=Identify", "badVerb"),
        ("verb=Identify&set=x", "badArgument"),
        ("verb=ListRecords", "badArgument"),
        (&format!("{LIST}&metadataPrefix=oai_dc"), "badArgument"),
        (&format!("{LIST}&resumptionToken=x"), "badArgument"),
        (&format!("{LIST}&from=2026-13-01"), "badArgument"),
        (&format!("{LIST}&from=2026"), "badArgument"),
        (
            &format!("{LIST}&from=2026-12-01&until=2026-12-02T00:00:00Z"),
            "badArgument",
        ),
        (
            &format!("{LIST}&from=2027-01-01&until=2026-01-01"),
            "badArgument",
        ),
        ("verb=ListRecords&metadataPrefix=", "badArgument"),
        ("verb=ListRecords&metadataPrefix=a+b%3C", "badArgument"),
        (
            "verb=ListRecords&metadataPrefix=marc",
            "cannotDisseminateFormat",
        ),
        (&format!("{LIST}&until=2001-01-01"), "noRecordsMatch"),
        (&format!("{LIST}&set=source.nothing"), "noRecordsMatch"),
        (&format!("{LIST}&set=nonsense"), "noRecordsMatch"),
        (
            "verb=ListRecords&resumptionToken=nonsense",
            "badResumptionToken",
        ),
        (
            "verb=ListRecords&resumptionToken=oai_dc!!9999999999!!1.r.1",
            "badResumptionToken",
        ),
        (
            "verb=ListRecords&resumptionToken=marc!!1!!",
            "badResumptionToken",
        ),
        ("verb=ListSets&resumptionToken=x", "badResumptionToken"),
        (
            &format!("verb=GetRecord&metadataPrefix=oai_dc&{ID}:none"),
            "idDoesNotExist",
        ),
        ("verb=ListMetadataFormats&identifier=none", "idDoesNotExist"),
        (
            &format!("verb=GetRecord&metadataPrefix=lido&{ID}:musee_expo-2019"),
            "cannotDisseminateFormat",
        ),
    ] {
        let answer = ask(&app, query).await;
        assert_eq!(code(&answer), expected, "{query}");
        // The arguments are repeated only when they were understood.
        let repeated = !answer.first("request").unwrap().attrs.is_empty();
        let understood = !matches!(expected, "badVerb" | "badArgument");
        assert_eq!(repeated, understood, "{query}");
    }
    let empty = App::empty();
    assert_eq!(code(&ask(&empty, "verb=ListSets").await), "noSetHierarchy");
    assert_eq!(code(&ask(&empty, LIST).await), "noRecordsMatch");
}

#[tokio::test]
async fn takes_a_post_like_a_get() {
    let app = App::full();
    let post = |mime: &str, body: String| {
        Request::post("/oai")
            .header("content-type", mime)
            .body(Body::from(body))
            .unwrap()
    };
    let form = "application/x-www-form-urlencoded";
    let query = "verb=ListRecords&metadataPrefix=oai_dc&set=source.musee";
    let posted = app.send(post(form, query.into())).await;
    assert_eq!(posted.body, app.get(&format!("/oai?{query}")).await.body);
    let refused = app.send(post("text/plain", query.into())).await;
    assert_eq!(refused.status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    let large = app.send(post(form, "a".repeat(20_000))).await;
    assert_eq!(large.status, StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn bounds_include_their_seconds() {
    let app = App::empty();
    // Dated 12:00:01 and 12:00:11.
    catalogue::full(&app.store, "a", [catalogue::simple("1", "Un")]);
    app.wait(10);
    catalogue::full(&app.store, "b", [catalogue::simple("2", "Deux")]);
    app.wait(10);
    for (bounds, count) in [
        ("", 2),
        ("&from=2026-12-23T12:00:01Z&until=2026-12-23T12:00:01Z", 1),
        ("&from=2026-12-23T12:00:02Z", 1),
        ("&until=2026-12-23T12:00:10Z", 1),
        ("&from=2026-12-23&until=2026-12-23", 2),
        ("&from=2026-12-24", 0),
    ] {
        let query = format!("verb=ListIdentifiers&metadataPrefix=oai_dc{bounds}");
        let list = ask(&app, &query).await;
        assert_eq!(list.descendants("header").len(), count, "{bounds}");
    }
}

/// What a harvester keeps: the title, or nothing when deleted.
type Copy = BTreeMap<String, Option<String>>;

/// Takes a whole list; `meanwhile` is called between pages. Gives the number
/// of pages and the date the harvester goes on from.
async fn harvest(
    app: &App,
    first: &str,
    copy: &mut Copy,
    mut meanwhile: impl FnMut(),
) -> (usize, String) {
    let mut query = first.to_owned();
    let (mut pages, mut started) = (0, String::new());
    loop {
        let answer = ask(app, &query).await;
        if pages == 0 {
            started = answer.first("responseDate").unwrap().text();
            if code(&answer) == "noRecordsMatch" {
                return (0, started);
            }
        }
        assert_eq!(code(&answer), "", "page {pages}");
        let list = answer.first("ListRecords").unwrap();
        for record in list.all("record") {
            let header = record.first("header").unwrap();
            let title = record.at(&["metadata", "dc", "title"]).map(Element::text);
            assert_eq!(title.is_none(), header.attr("status") == Some("deleted"));
            copy.insert(header.first("identifier").unwrap().text(), title);
        }
        pages += 1;
        match list.first("resumptionToken").map(Element::text) {
            Some(token) if !token.is_empty() => {
                query = format!("verb=ListRecords&resumptionToken={token}");
            }
            _ => return (pages, started),
        }
        meanwhile();
    }
}

#[tokio::test]
async fn a_harvest_misses_nothing_while_records_change() {
    const COUNT: usize = 5_000;
    let app = App::empty();
    let title = |n: usize, version: usize| format!("Notice {n}, version {version}");
    let named = |n: usize, version| catalogue::simple(&n.to_string(), &title(n, version));
    catalogue::full(&app.store, "a", (0..COUNT).map(|n| named(n, 0)));
    app.wait(3600);
    let mut copy = Copy::new();
    let mut truth: BTreeMap<usize, Option<usize>> = (0..COUNT).map(|n| (n, Some(0))).collect();
    // Between two pages, some records change, some go, some come, some come back.
    let mut step = 0;
    let mut change = || {
        step += 1;
        app.wait(1);
        let (mut changed, mut gone) = (Vec::new(), Vec::new());
        for i in 0..12 {
            let n = (step * 7919 + i * 613) % (COUNT + 400);
            if i % 4 == 0 && truth.get(&n).is_some_and(Option::is_some) {
                truth.insert(n, None);
                gone.push(n.to_string());
            } else {
                truth.insert(n, Some(step));
                changed.push(named(n, step));
            }
        }
        let gone: Vec<&str> = gone.iter().map(String::as_str).collect();
        catalogue::incremental(&app.store, "a", &changed, &gone, 1);
    };
    let first = "verb=ListRecords&metadataPrefix=oai_dc";
    let (pages, mut started) = harvest(&app, first, &mut copy, &mut change).await;
    assert!(pages > 40, "{pages} pages");
    // Then what changed since, as portals do; at the end, nothing moves.
    for moving in [true, true, false] {
        app.wait(2);
        let query = format!("{first}&from={started}");
        let round = harvest(&app, &query, &mut copy, || {
            if moving {
                change();
            }
        });
        started = round.await.1;
    }
    let mut missed = Vec::new();
    for (n, version) in &truth {
        let id = format!("oai:catalogue.example.org:a_{n}");
        // What went before the harvester ever saw it may be unknown to it.
        let held = copy.remove(&id).unwrap_or_default();
        let wanted = version.map(|v| title(*n, v));
        if held != wanted {
            missed.push((id, held, wanted));
        }
    }
    assert!(
        missed.is_empty(),
        "{} missed: {:?}",
        missed.len(),
        missed.first()
    );
    assert!(copy.is_empty(), "{copy:?}");
}

/// Two answers exactly full: the second is the last, and says so.
#[tokio::test]
async fn a_list_of_whole_pages_ends_without_an_empty_one() {
    let app = App::empty();
    let named = |n: usize| catalogue::simple(&n.to_string(), "Notice");
    catalogue::full(&app.store, "a", (0..200).map(named));
    app.wait(60);
    let first = ask(&app, "verb=ListRecords&metadataPrefix=oai_dc").await;
    let list = first.first("ListRecords").unwrap();
    assert_eq!(list.all("record").count(), 100);
    let token = list.first("resumptionToken").unwrap().text();
    let last = ask(&app, &format!("verb=ListRecords&resumptionToken={token}")).await;
    let list = last.first("ListRecords").unwrap();
    assert_eq!(list.all("record").count(), 100);
    assert_eq!(list.first("resumptionToken").unwrap().text(), "");
}

/// A harvester gives up on an error, and starts all over the next time.
#[tokio::test]
async fn a_list_whose_rest_changed_goes_on_with_what_it_became() {
    let app = App::empty();
    let named = |n: usize, title: &str| catalogue::simple(&n.to_string(), title);
    catalogue::full(&app.store, "a", (0..150).map(|n| named(n, "Avant")));
    app.wait(60);
    let first = "verb=ListRecords&metadataPrefix=oai_dc";
    let mut copy = Copy::new();
    let (pages, _) = harvest(&app, first, &mut copy, || {
        let rest: Vec<_> = (100..149).map(|n| named(n, "Après")).collect();
        catalogue::incremental(&app.store, "a", &rest, &["149"], 1);
        app.wait(60);
    })
    .await;
    assert_eq!(pages, 2);
    let count = |title: Option<&str>| copy.values().filter(|t| t.as_deref() == title).count();
    assert_eq!(
        (count(Some("Avant")), count(Some("Après")), count(None)),
        (100, 49, 1)
    );
}

#[tokio::test]
async fn a_token_made_up_by_a_visitor_leads_nowhere() {
    let app = App::full();
    catalogue::incremental(&app.store, "musee", &[], &["1990.4"], 1);
    app.wait(5);
    let now = app.store.now();
    for resume in [
        "9223372036854775807.d.x",
        "9223372036854775807.r.0",
        "9223372036854775807.r.9223372036854775807",
    ] {
        for from in ["", "-9223372036854775808"] {
            let token = format!("oai_dc!{from}!{now}!!{resume}");
            let list = "/oai?verb=ListIdentifiers&resumptionToken=";
            let reply = app.get(&format!("{list}{token}")).await;
            assert_eq!(reply.status, StatusCode::OK, "{token}");
            assert!(
                !reply.text().contains("<header"),
                "{token}: {}",
                reply.text()
            );
        }
    }
}
