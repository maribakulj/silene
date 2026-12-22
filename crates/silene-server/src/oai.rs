//! OAI-PMH 2.0: the change list, for portals.
//!
//! A list keeps no state here. Its resumption token holds everything it needs
//! and is checked like any parameter; the end of the list is fixed when it
//! starts, so changes made meanwhile belong to the next harvest.

use crate::{
    AppState, Settings,
    answer::{self, Problem, ask},
    download,
    formats::{Format, OaiFormat, Writer, write_tree},
    guard::Who,
    params::Params,
};
use axum::{
    Extension,
    extract::{RawQuery, Request, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use silene_formats::xml::XmlWriter;
use silene_policy::Published;
use silene_store::{Among, Change, Set, Store, parse_rfc3339, rfc3339};
use std::io;

const PAGE: u32 = 100;
const MAX_BODY: usize = 16 * 1024;
const NAMESPACE: &str = "http://www.openarchives.org/OAI/2.0/";

pub(crate) async fn get(
    State(state): State<AppState>,
    Extension(who): Extension<Who>,
    RawQuery(query): RawQuery,
    asked: HeaderMap,
) -> Response {
    respond(state, who, asked, query.unwrap_or_default()).await
}

pub(crate) async fn post(
    State(state): State<AppState>,
    Extension(who): Extension<Who>,
    request: Request,
) -> Response {
    let asked = request.headers().clone();
    let form = asked
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("application/x-www-form-urlencoded"));
    if !form {
        return Problem::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "Unsupported media type",
            "OAI-PMH arguments are sent as application/x-www-form-urlencoded.",
        )
        .into_response();
    }
    let Ok(body) = axum::body::to_bytes(request.into_body(), MAX_BODY).await else {
        return Problem::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "Too large",
            "OAI-PMH arguments are short.",
        )
        .into_response();
    };
    let query = String::from_utf8_lossy(&body).into_owned();
    // The answer to a POST has no condition to meet.
    respond(state, who, HeaderMap::new(), query).await
}

/// A protocol error: its code and a sentence for the harvester's operator.
type Refusal = (&'static str, String);

fn refuse<T>(code: &'static str, why: impl Into<String>) -> Result<T, Refusal> {
    Err((code, why.into()))
}

/// Either the protocol says no, or the store could not answer.
enum Failure {
    Protocol(Refusal),
    Store(Problem),
}

impl From<Refusal> for Failure {
    fn from(refusal: Refusal) -> Self {
        Self::Protocol(refusal)
    }
}

impl From<silene_store::Error> for Failure {
    fn from(error: silene_store::Error) -> Self {
        Self::Store(error.into())
    }
}

const MIME: &str = "text/xml; charset=utf-8";

/// Stands in an answer where the document of a tree goes. No text holds it:
/// XML has no such character.
const HERE: &str = "\0";

/// The document to write at [`HERE`]: what is below this record, in this format.
type Long = (Format, Published);

async fn respond(state: AppState, who: Who, asked: HeaderMap, query: String) -> Response {
    let settings = state.settings();
    let given = settings.clone();
    let made = ask(&state, move |store| {
        let now = store.now();
        let arguments = Arguments::read(&query);
        let answered = arguments
            .as_ref()
            .map_err(|e| Failure::Protocol(e.clone()))
            .and_then(|a| answer(store, &given, a, now));
        let mut w = XmlWriter::document();
        w.open("OAI-PMH")
            .attr("xmlns", NAMESPACE)
            .attr("xmlns:xsi", "http://www.w3.org/2001/XMLSchema-instance")
            .attr(
                "xsi:schemaLocation",
                "http://www.openarchives.org/OAI/2.0/ \
                 http://www.openarchives.org/OAI/2.0/OAI-PMH.xsd",
            )
            .leaf("responseDate", &rfc3339(now));
        w.open("request");
        // The arguments are repeated only when they were understood.
        let understood = !matches!(
            &answered,
            Err(Failure::Protocol(("badVerb" | "badArgument", _)))
        );
        if understood && let Ok(arguments) = &arguments {
            w.attr("verb", arguments.verb);
            for (name, value) in &arguments.given.0 {
                w.attr(name, value);
            }
        }
        w.text(&given.url("/oai")).close();
        let mut long = None;
        match answered {
            Ok((body, found)) => {
                w.fragment(body);
                long = found;
            }
            Err(Failure::Protocol((code, why))) => {
                w.open("error").attr("code", code).text(&why).close();
            }
            Err(Failure::Store(problem)) => return Err(problem),
        }
        Ok((w.finish(), long))
    })
    .await;
    match made {
        Ok((text, None)) => answer::body(&asked, MIME, text, None),
        Ok((text, Some((format, item)))) => {
            let store = state.store().clone();
            download::stream(&state, who, MIME, move |out| {
                let (before, after) = text.split_once(HERE).unwrap_or((&text, ""));
                out.write_all(before.as_bytes())?;
                if let Writer::Tree(write) = format.writer {
                    let mut out = Undeclared { out, begun: false };
                    write_tree(write, store.tree(item), &settings, &mut out)?;
                }
                out.write_all(after.as_bytes())
            })
            .unwrap_or_else(Problem::into_response)
        }
        Err(problem) => problem.into_response(),
    }
}

/// Leaves out the XML declaration, which stands at the start of a file only.
struct Undeclared<'a> {
    out: &'a mut dyn io::Write,
    begun: bool,
}

impl io::Write for Undeclared<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let text = match std::str::from_utf8(bytes) {
            // An exporter writes it with what follows.
            Ok(text) if !self.begun => without_declaration(text).as_bytes(),
            _ => bytes,
        };
        self.begun = true;
        self.out.write_all(text)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

struct Arguments {
    verb: &'static str,
    /// Without the verb.
    given: Params,
}

/// Each verb, what it needs and what it also takes.
const VERBS: [(&str, &[&str], &[&str]); 6] = [
    ("Identify", &[], &[]),
    ("ListMetadataFormats", &[], &["identifier"]),
    ("ListSets", &[], &["resumptionToken"]),
    ("GetRecord", &["identifier", "metadataPrefix"], &[]),
    ("ListIdentifiers", &["metadataPrefix"], &LIST),
    ("ListRecords", &["metadataPrefix"], &LIST),
];
const LIST: [&str; 4] = ["from", "until", "set", "resumptionToken"];

impl Arguments {
    fn read(query: &str) -> Result<Self, Refusal> {
        let mut pairs: Vec<(String, String)> = form_urlencoded::parse(query.as_bytes())
            .map(|(n, v)| (n.into_owned(), v.into_owned()))
            .collect();
        let verbs: Vec<String> = pairs
            .extract_if(.., |p| p.0 == "verb")
            .map(|p| p.1)
            .collect();
        let known = match &verbs[..] {
            [verb] => VERBS.into_iter().find(|v| v.0 == verb),
            [] => return refuse("badVerb", "The argument verb is missing."),
            _ => return refuse("badVerb", "The argument verb is repeated."),
        };
        let Some((verb, needed, optional)) = known else {
            return refuse("badVerb", "This is not a verb of OAI-PMH 2.0.");
        };
        for (i, (name, value)) in pairs.iter().enumerate() {
            if !needed.contains(&name.as_str()) && !optional.contains(&name.as_str()) {
                return refuse("badArgument", format!("{verb} takes no such argument."));
            }
            if pairs[..i].iter().any(|p| p.0 == *name) {
                return refuse("badArgument", format!("{name} is repeated."));
            }
            if value.is_empty() || value.len() > 1024 {
                return refuse("badArgument", format!("{name} is empty or too long."));
            }
            let legal = |b: u8| match name.as_str() {
                "identifier" => b.is_ascii_graphic() && !b"<>\"{}|\\^`".contains(&b),
                // The mark characters of a set or a prefix, and ":" between sets.
                _ => b.is_ascii_alphanumeric() || b"-_.!~*'():".contains(&b),
            };
            if !value.bytes().all(legal) {
                return refuse("badArgument", format!("{name} holds illegal characters."));
            }
        }
        let given = Params(pairs);
        if given.all("resumptionToken").next().is_some() {
            if given.0.len() > 1 {
                return refuse("badArgument", "resumptionToken goes alone.");
            }
        } else if let Some(name) = needed.iter().find(|n| given.all(n).next().is_none()) {
            return refuse("badArgument", format!("{name} is missing."));
        }
        Ok(Self { verb, given })
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.given.0.iter().find(|p| p.0 == name).map(|p| &*p.1)
    }
}

fn answer(
    store: &Store,
    settings: &Settings,
    arguments: &Arguments,
    now: i64,
) -> Result<(XmlWriter, Option<Long>), Failure> {
    let mut w = XmlWriter::default();
    let mut long = None;
    match arguments.verb {
        "Identify" => {
            let earliest = store.earliest_change()?.unwrap_or_else(|| rfc3339(now));
            w.open("Identify")
                .leaf("repositoryName", &settings.site.name)
                .leaf("baseURL", &settings.url("/oai"))
                .leaf("protocolVersion", "2.0")
                .leaf("adminEmail", contact(settings))
                .leaf("earliestDatestamp", &earliest)
                .leaf("deletedRecord", "persistent")
                .leaf("granularity", "YYYY-MM-DDThh:mm:ssZ")
                .close();
        }
        "ListMetadataFormats" => {
            let item = match arguments.get("identifier") {
                None => None,
                Some(identifier) => Some(find(store, settings, identifier)?),
            };
            w.open("ListMetadataFormats");
            for (format, oai) in harvested(settings) {
                let offered = match &item {
                    Some(Change::Present(item)) => format.fits(item),
                    _ => true,
                };
                if offered {
                    w.open("metadataFormat")
                        .leaf("metadataPrefix", oai.prefix)
                        .leaf("schema", oai.schema)
                        .leaf("metadataNamespace", oai.namespace)
                        .close();
                }
            }
            w.close();
        }
        "ListSets" => list_sets(store, settings, arguments, &mut w)?,
        "GetRecord" => {
            let prefix = arguments.get("metadataPrefix").unwrap_or_default();
            let format = format_of(settings, prefix)?;
            let identifier = arguments.get("identifier").unwrap_or_default();
            let change = find(store, settings, identifier)?;
            if let Change::Present(item) = &change
                && !format.fits(item)
            {
                return Err(no_format(prefix).into());
            }
            w.open("GetRecord");
            long = write_record(&mut w, settings, &format, &change);
            w.close();
        }
        "ListRecords" => long = list(store, settings, arguments, now, &mut w, true)?,
        _ => long = list(store, settings, arguments, now, &mut w, false)?,
    }
    Ok((w, long))
}

fn no_format(prefix: &str) -> Refusal {
    (
        "cannotDisseminateFormat",
        format!("{} is not available here.", prefix.escape_debug()),
    )
}

fn harvested(settings: &Settings) -> impl Iterator<Item = (Format, OaiFormat)> {
    settings.formats.iter().filter_map(|f| Some((*f, f.oai?)))
}

fn format_of(settings: &Settings, prefix: &str) -> Result<Format, Refusal> {
    harvested(settings)
        .find(|(_, oai)| oai.prefix == prefix)
        .map(|(format, _)| format)
        .ok_or_else(|| no_format(prefix))
}

/// A set is a source or a collection.
fn read_set(spec: &str) -> Option<Set> {
    match spec.split_once('.')? {
        ("source", key) => Some(Set::Source(key.to_owned())),
        ("collection", slug) => Some(Set::Collection(slug.to_owned())),
        _ => None,
    }
}

fn list_sets(
    store: &Store,
    settings: &Settings,
    arguments: &Arguments,
    w: &mut XmlWriter,
) -> Result<(), Failure> {
    if arguments.get("resumptionToken").is_some() {
        // The list of sets is given at once: no such token was ever issued.
        return Err(("badResumptionToken", "Not a token of this list.".to_owned()).into());
    }
    let sources = store.sources()?;
    if sources.is_empty() {
        return Err(("noSetHierarchy", "Nothing is published yet.".to_owned()).into());
    }
    w.open("ListSets");
    for (key, _) in &sources {
        w.open("set")
            .leaf("setSpec", &format!("source.{key}"))
            .leaf("setName", settings.source_label(key))
            .close();
    }
    for c in store.collections()? {
        w.open("set")
            .leaf("setSpec", &format!("collection.{}", c.slug))
            .leaf("setName", &c.label)
            .close();
    }
    w.close();
    Ok(())
}

/// The domain name in our identifiers (`oai:catalogue.example.org:koha_12`).
fn domain(settings: &Settings) -> &str {
    let address = &settings.site.base_url;
    let host = address
        .split_once("://")
        .map_or(address.as_str(), |(_, rest)| rest)
        .split(['/', ':'])
        .next()
        .unwrap_or_default();
    let named = host.contains('.')
        && host
            .split('.')
            .all(|p| p.starts_with(|c: char| c.is_ascii_alphabetic()));
    // An address without a name, on a personal computer.
    if named { host } else { "localhost.localdomain" }
}

/// OAI-PMH wants an address to write to. Without one, an address that says so
/// and that nobody can own (RFC 2606): see [`crate::Warning::NoContact`].
fn contact(settings: &Settings) -> &str {
    settings
        .mailbox()
        .unwrap_or("no-contact-given@silene.invalid")
}

fn find(store: &Store, settings: &Settings, identifier: &str) -> Result<Change, Failure> {
    let id = identifier
        .strip_prefix("oai:")
        .and_then(|rest| rest.strip_prefix(domain(settings)))
        .and_then(|rest| rest.strip_prefix(':'));
    let found = match id {
        Some(id) => store.change(id)?,
        None => None,
    };
    let found = found.ok_or_else(|| {
        Failure::Protocol((
            "idDoesNotExist",
            "No record has this identifier.".to_owned(),
        ))
    })?;
    Ok(sent(settings, found))
}

/// A line of the change list as others receive it.
fn sent(settings: &Settings, change: Change) -> Change {
    match change {
        Change::Present(item) => Change::Present(Box::new(item.absolute(&settings.site.base_url))),
        gone => gone,
    }
}

fn write_header(w: &mut XmlWriter, settings: &Settings, change: &Change) {
    let (id, date, source, collections) = match change {
        Change::Present(item) => (
            &item.id,
            &item.updated,
            &item.source,
            Store::collections_of(item),
        ),
        Change::Deleted {
            id,
            source,
            collections,
            at,
        } => (id, at, source, collections.clone()),
    };
    w.open("header");
    if matches!(change, Change::Deleted { .. }) {
        w.attr("status", "deleted");
    }
    w.leaf("identifier", &format!("oai:{}:{id}", domain(settings)))
        .leaf("datestamp", date)
        .leaf("setSpec", &format!("source.{source}"));
    for slug in collections {
        w.leaf("setSpec", &format!("collection.{slug}"));
    }
    w.close();
}

/// Gives what is left to write at [`HERE`], if the document is a long one.
fn write_record(
    w: &mut XmlWriter,
    settings: &Settings,
    format: &Format,
    change: &Change,
) -> Option<Long> {
    let mut long = None;
    w.open("record");
    write_header(w, settings, change);
    if let Change::Present(item) = change {
        w.open("metadata");
        match format.writer {
            Writer::One(write) => {
                w.raw(without_declaration(&write(item, &settings.site)));
            }
            Writer::Tree(_) => {
                w.raw(HERE);
                long = Some((*format, (**item).clone()));
            }
        }
        w.close();
    }
    w.close();
    long
}

fn without_declaration(xml: &str) -> &str {
    match xml.strip_prefix("<?xml") {
        Some(rest) => rest
            .split_once("?>")
            .map_or(xml, |(_, body)| body.trim_start()),
        None => xml,
    }
}

/// What a list asks for, whether from arguments or from a token.
struct Span {
    prefix: String,
    from: Option<i64>,
    until: i64,
    set: Option<String>,
    resume: Option<String>,
}

impl Span {
    /// `!` stands in none of the parts, and in no need of encoding.
    fn token(&self, resume: &str) -> String {
        format!(
            "{}!{}!{}!{}!{resume}",
            self.prefix,
            self.from.map(|f| f.to_string()).unwrap_or_default(),
            self.until,
            self.set.as_deref().unwrap_or_default(),
        )
    }

    fn from_token(token: &str) -> Option<Self> {
        let parts: Vec<&str> = token.split('!').collect();
        let [prefix, from, until, set, resume] = parts[..] else {
            return None;
        };
        Some(Self {
            prefix: prefix.to_owned(),
            from: match from {
                "" => None,
                text => Some(text.parse().ok()?),
            },
            until: until.parse().ok()?,
            set: (!set.is_empty()).then(|| set.to_owned()),
            resume: Some(resume.to_owned()),
        })
    }

    fn from_arguments(arguments: &Arguments, now: i64) -> Result<Self, Refusal> {
        let (from, until) = (arguments.get("from"), arguments.get("until"));
        if let (Some(from), Some(until)) = (from, until)
            && from.len() != until.len()
        {
            return refuse("badArgument", "from and until have not the same precision.");
        }
        let read = |name: &str, text: Option<&str>, day_end: &str| match text {
            None => Ok(None),
            Some(t) => parse_rfc3339(t)
                .or_else(|| parse_rfc3339(&format!("{t}T{day_end}Z")))
                .map(Some)
                .ok_or_else(|| {
                    (
                        "badArgument",
                        format!("{name} is not YYYY-MM-DD or YYYY-MM-DDThh:mm:ssZ."),
                    )
                }),
        };
        let from = read("from", from, "00:00:00")?;
        let until = read("until", until, "23:59:59")?;
        if let (Some(from), Some(until)) = (from, until)
            && from > until
        {
            return refuse("badArgument", "from is later than until.");
        }
        Ok(Self {
            prefix: arguments
                .get("metadataPrefix")
                .unwrap_or_default()
                .to_owned(),
            from,
            until: until.map_or(now, |u| u.min(now)),
            set: arguments.get("set").map(str::to_owned),
            resume: None,
        })
    }
}

fn list(
    store: &Store,
    settings: &Settings,
    arguments: &Arguments,
    now: i64,
    w: &mut XmlWriter,
    records: bool,
) -> Result<Option<Long>, Failure> {
    let bad_token = || {
        Failure::Protocol((
            "badResumptionToken",
            "Not a token of this list. Start it again.".to_owned(),
        ))
    };
    let mut span = match arguments.get("resumptionToken") {
        Some(token) => Span::from_token(token)
            .filter(|s| s.until <= now)
            .ok_or_else(bad_token)?,
        None => Span::from_arguments(arguments, now)?,
    };
    let resumed = span.resume.is_some();
    let format = format_of(settings, &span.prefix).map_err(|e| {
        if resumed {
            bad_token()
        } else {
            Failure::Protocol(e)
        }
    })?;
    let set = match &span.set {
        None => None,
        Some(spec) => match read_set(spec) {
            Some(set) => Some(set),
            None if resumed => return Err(bad_token()),
            None => return Err(("noRecordsMatch", "There is no such set.".to_owned()).into()),
        },
    };
    let from = span.from.map(rfc3339);
    let trees = matches!(format.writer, Writer::Tree(_));
    let among = Among {
        set: set.as_ref(),
        kinds: format.kinds,
        tops: trees,
    };
    let read = |until, limit| {
        store
            .changes(
                from.as_deref(),
                Some(&rfc3339(until)),
                &among,
                span.resume.as_deref(),
                limit,
            )
            .map_err(|e| match e {
                silene_store::Error::BadRequest(_) if resumed => bad_token(),
                e => e.into(),
            })
    };
    let mut page = read(span.until, PAGE)?;
    if resumed && page.changes.is_empty() {
        // All the rest changed since the list began. It is not an error, and a
        // list may not be empty: it goes on with what the rest became.
        span.until = now;
        page = read(now, PAGE)?;
    }
    // A tree may be very long: one in an answer.
    let present = |c: &Change| matches!(c, Change::Present(_));
    if records
        && trees
        && let Some(first) = page.changes.iter().position(present)
        && let Some(next) = page.changes[first + 1..].iter().position(present)
    {
        page = read(span.until, (first + 1 + next) as u32)?;
    }
    let changes = page.changes;
    span.resume = page.next;
    if changes.is_empty() {
        return Err((
            "noRecordsMatch",
            "Nothing changed in these bounds.".to_owned(),
        )
            .into());
    }
    w.open(if records {
        "ListRecords"
    } else {
        "ListIdentifiers"
    });
    let mut long = None;
    for change in changes {
        if records {
            let change = sent(settings, change);
            long = write_record(w, settings, &format, &change).or(long);
        } else {
            write_header(w, settings, &change);
        }
    }
    match &span.resume {
        Some(resume) => {
            w.leaf("resumptionToken", &span.token(resume));
        }
        // The last page of a resumed list says so with an empty token.
        None if resumed => {
            w.open("resumptionToken").close();
        }
        None => {}
    }
    w.close();
    Ok(long)
}
