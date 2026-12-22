//! Which software answers at an address, and whether Silene can read it.
//!
//! A few requests to the address a person gave, and nowhere else: no account,
//! no other port, no other host. A page that asks for a person is respected.

use crate::config::{Connection, Kind, under, with_query};
use crate::connector::{Collection, Item, Start};
use crate::failure::{Code, Failure, Lang};
use crate::files::{Files, located};
use crate::guard::parse_address;
use crate::http::{Answer, Client, Network, place, same_site};
use crate::json::{propose_api, text_at};
use crate::profiles::{Access, chooses_format, harvested, open, other_formats, root};
use crate::rows::SAMPLE;
use crate::software::{Account, Software, Way, of_kind, recognise};
use crate::{oai, sru};
use silene_formats::mapping::{Mapping, Proposal, suggest};
use silene_formats::table::Row;
use silene_model::{Domain, Visibility};
use std::path::Path;
use std::time::{Duration, Instant};
use url::Url;

/// Requests of the search itself; reading the first records of what it found
/// takes a few more.
const MAX_REQUESTS: usize = 24;
const MAX_TIME: Duration = Duration::from_secs(20);
/// Reading a few records of what answered takes several requests: a site that
/// answers the same everywhere is not read at each address.
const MAX_TRIES: usize = 3;
/// After so many pages asking for a person, the site has made itself clear.
const MAX_WALLS: usize = 3;
const AT_ONCE: usize = 3;
/// After so many pages without a record that reads, the others will not.
const MAX_BAD_PAGES: usize = 3;

/// What stands between the person and their catalogue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Silene read its first records.
    Ready,
    /// With an account the institution creates.
    NeedsAccount(Account),
    /// Several collections, and no way to read them all: choose one among
    /// [`Findings::collections`] for [`crate::config::Options::sets`].
    Choose,
    /// The address is on the internal network: ask again, confirmed.
    ConfirmInternal,
    /// Recognised, without an interface Silene can read:
    /// [`Software::advice`] and [`crate::software::access_request`].
    Closed,
    Nothing(Code),
}

/// Whether the records may be shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Public {
    /// The source says it of each record, or gives only what it shows.
    Yes,
    /// The source does not say: the person must.
    Ask,
    /// It would give records its own catalogue hides.
    No,
}

/// What the first records of a source teach.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Findings {
    pub institution: Option<String>,
    pub domain: Option<Domain>,
    pub records: Option<u64>,
    pub collections: Vec<Collection>,
    /// It says of each record whether it is public.
    pub says_public: bool,
    /// Its fields are its own: what they may mean, for a person to confirm.
    pub mapping: Option<Proposal>,
    /// The rows it was proposed from.
    pub rows: Vec<Row>,
    /// The format to name in the connection, when the one Silene would choose
    /// does not read.
    pub format: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Detection {
    pub address: String,
    pub software: Option<&'static Software>,
    pub version: Option<String>,
    /// Of files: "MARC", "LIDO"…
    pub form: Option<&'static str>,
    pub state: State,
    pub public: Public,
    /// To put in a source, for `Ready` and `NeedsAccount`; and, for
    /// `Nothing(UnsafeVersion)`, the reading that looks at the public page of
    /// each record first, if the person accepts it.
    pub connection: Option<Connection>,
    pub findings: Findings,
    /// The address leads to a catalogue on another host, not visited: see
    /// [`Detection::question`].
    pub elsewhere: Option<Url>,
    /// What told the software, for the expert mode.
    pub evidence: Vec<String>,
    pub failures: Vec<Failure>,
    pub requests: usize,
}

impl Detection {
    /// The other host is only looked at once the person says it is theirs:
    /// then, ask again with `elsewhere`.
    pub fn question(&self, lang: Lang) -> Option<String> {
        let host = self.elsewhere.as_ref()?.host_str()?;
        (self.state == State::Nothing(Code::Moved)).then(|| match lang {
            Lang::Fr => {
                format!("Votre catalogue semble avoir déménagé vers {host}. Est-ce bien le vôtre ?")
            }
            Lang::En => format!("Your catalogue seems to have moved to {host}. Is it yours?"),
        })
    }
}

/// Opens a connection and looks at its first records. With an account, this
/// is where it is tried. The richest format a server announces is not always
/// one Silene can read: unless all of its first page reads, the others are
/// tried. If one reads a larger part of its own, it is in
/// [`Findings::format`], for [`crate::config::Options::format`].
pub fn examine(
    connection: &Connection,
    mapping: Option<&Mapping>,
    access: &Access<'_>,
) -> Result<Findings, Failure> {
    let whole = chooses_format(connection);
    let mut best = match look(connection, mapping, access, whole) {
        Ok((findings, page)) if page.failed == 0 => return Ok(findings),
        Err(f)
            if !matches!(
                f.code,
                Code::NothingFound | Code::NotUnderstood | Code::ProtocolError
            ) =>
        {
            return Err(f);
        }
        first => first,
    };
    for format in other_formats(connection, access).unwrap_or_default() {
        let mut other = connection.clone();
        other.options.format = Some(format.clone());
        let Ok((mut findings, page)) = look(&other, mapping, access, whole) else {
            continue;
        };
        if best.as_ref().is_ok_and(|(_, most)| !page.beats(most)) {
            continue;
        }
        findings.format = Some(format);
        best = Ok((findings, page));
        if page.failed == 0 {
            break;
        }
    }
    best.map(|(findings, _)| findings)
}

/// How a first page read.
#[derive(Debug, Clone, Copy, Default)]
struct Page {
    read: usize,
    failed: usize,
}

impl Page {
    /// Whether a larger part of it reads: two formats may cut their pages
    /// differently.
    fn beats(&self, other: &Self) -> bool {
        self.read * (other.read + other.failed) > other.read * (self.read + self.failed)
    }
}

/// Reads to the first record, or the whole page that has it.
fn look(
    connection: &Connection,
    mapping: Option<&Mapping>,
    access: &Access<'_>,
    whole: bool,
) -> Result<(Findings, Page), Failure> {
    let source = open(connection, mapping, access)?;
    let mut findings = Findings::default();
    let mut page = Page::default();
    let mut failed = None;
    let mut bad_pages = 0;
    let result = source.read(&Start::default(), &mut |item| {
        match item {
            Item::Announced(n) => findings.records = findings.records.or(Some(n)),
            Item::Record(record) => {
                page.read += 1;
                let says = record.visibility != Visibility::Unknown;
                findings.says_public = says && (page.read == 1 || findings.says_public);
                let domain = Some(record.record.domain).filter(|d| *d != Domain::General);
                findings.domain = findings.domain.or(domain);
                // To propose a mapping, more rows are looked at.
                let rows = source.unmapped().len();
                if !whole && (rows == 0 || rows >= SAMPLE) {
                    return Err(Code::Cancelled.into());
                }
            }
            Item::Failed { reason, .. } => {
                page.failed += 1;
                failed = failed.take().or(Some(reason));
            }
            Item::Checkpoint(_) if page.read > 0 => return Err(Code::Cancelled.into()),
            Item::Checkpoint(_) if failed.is_some() => {
                bad_pages += 1;
                if bad_pages == MAX_BAD_PAGES {
                    return Err(Code::NothingFound.into());
                }
            }
            // One page of deletions says nothing: the next one is asked for.
            Item::Gone(_) | Item::Checkpoint(_) => {}
        }
        Ok(())
    });
    match result {
        Err(f) if page.read == 0 && bad_pages < MAX_BAD_PAGES => return Err(f),
        _ if page.read == 0 => {
            let reason = failed.unwrap_or_else(|| "no record".to_owned());
            return Err(Failure::new(Code::NothingFound, reason));
        }
        _ => {}
    }
    let software = of_kind(connection.kind);
    findings.domain = findings.domain.or(software.and_then(|s| s.domain));
    findings.rows = source.unmapped();
    if !findings.rows.is_empty() {
        let proposal = suggest(&findings.rows, findings.domain);
        findings.domain = Some(proposal.domain).filter(|d| *d != Domain::General);
        findings.mapping = Some(proposal);
    }
    // Useful, never decisive.
    findings.collections = source.collections().unwrap_or_default();
    findings.institution = source.institution().unwrap_or_default();
    Ok((findings, page))
}

/// Finds what is at `typed`: a web address, or the path of a file or a folder
/// of this computer. `internal`: the person confirmed that the address is on
/// their own network.
pub fn detect(typed: &str, internal: bool, access: &Access<'_>) -> Detection {
    let typed = typed.trim();
    let mut found = Detection {
        address: typed.to_owned(),
        software: None,
        version: None,
        form: None,
        state: State::Nothing(Code::NothingFound),
        public: Public::Ask,
        connection: None,
        findings: Findings::default(),
        elsewhere: None,
        evidence: Vec::new(),
        failures: Vec::new(),
        requests: 0,
    };
    let path = Path::new(typed);
    let outcome = if path.is_absolute() {
        local(path, access, &mut found)
    } else {
        // One try and short waits: a person is watching.
        let network = Network {
            retries: 0,
            timeout_s: access.network.timeout_s.min(12),
            answer_s: access.network.answer_s.min(20),
            ..access.network.clone()
        };
        let access = Access {
            network: &network,
            ..*access
        };
        remote(typed, internal, &access, &mut found)
    };
    if let Err(failure) = outcome {
        found.state = match failure.code {
            Code::InternalAddress => State::ConfirmInternal,
            code => State::Nothing(code),
        };
        found.failures.push(failure);
    }
    found
}

fn local(path: &Path, access: &Access<'_>, found: &mut Detection) -> Result<(), Failure> {
    located(path, access.folders)?;
    let kind = if path.is_dir() {
        Kind::Folder
    } else {
        Kind::File
    };
    let connection = Connection::new(kind, found.address.clone());
    found.form = Some(Files::new(&connection, None, access)?.form()?);
    found.ready(examine(&connection, None, access)?, connection);
    Ok(())
}

impl Detection {
    fn ready(&mut self, findings: Findings, mut connection: Connection) {
        if findings.format.is_some() {
            connection.options.format.clone_from(&findings.format);
        }
        self.state = State::Ready;
        self.software = self.software.or(of_kind(connection.kind));
        self.public = if findings.says_public {
            Public::Yes
        } else {
            Public::Ask
        };
        self.findings = findings;
        self.connection = Some(connection);
    }

    fn try_one(&mut self, connection: Connection, access: &Access<'_>) -> bool {
        match examine(&connection, None, access) {
            Ok(findings) => {
                self.ready(findings, connection);
                true
            }
            Err(failure) if failure.code == Code::ChooseCollection => {
                let source = open(&connection, None, access);
                let all = source.and_then(|s| s.collections());
                self.findings.collections = all.unwrap_or_default();
                self.connection = Some(connection);
                self.state = State::Choose;
                true
            }
            Err(failure) => {
                let hides = failure.code == Code::UnsafeVersion;
                self.failures.push(failure);
                if hides {
                    // What the person can still choose: to look at each page.
                    self.public = Public::No;
                    let mut careful = connection;
                    careful.options.check_pages = true;
                    match examine(&careful, None, access) {
                        Ok(findings) => {
                            careful.options.format.clone_from(&findings.format);
                            self.findings = findings;
                            self.connection = Some(careful);
                        }
                        Err(failure) => self.failures.push(failure),
                    }
                }
                false
            }
        }
    }

    fn walls(&self) -> usize {
        let wall = |f: &&Failure| f.code == Code::BotProtection;
        self.failures.iter().filter(wall).count()
    }
}

/// Where OAI-PMH servers are, the most common first, and what is there when
/// only one software has it.
const OAI_PATHS: [(&str, Kind); 14] = [
    ("oai", Kind::OaiPmh),
    ("cgi-bin/koha/oai.pl", Kind::Koha),
    (";oai", Kind::Atom),
    ("server/oai/request", Kind::Dspace),
    ("oai/request", Kind::OaiPmh),
    ("oai/oai.php", Kind::OaiPmh),
    ("oai-pmh-repository/request", Kind::OmekaClassic),
    ("oai.ashx", Kind::OaiPmh),
    ("OAI/Server", Kind::OaiPmh),
    ("cgi/oai2", Kind::OaiPmh),
    ("oai2", Kind::OaiPmh),
    ("oai-pmh", Kind::OaiPmh),
    ("oai.php", Kind::OaiPmh),
    ("oai2d", Kind::OaiPmh),
];

const SRU_PATHS: [&str; 2] = ["sru", "SRU"];

#[derive(Debug, Clone, Copy)]
enum Protocol {
    Oai(Kind),
    Sru,
    Json(Kind),
}

fn remote(
    typed: &str,
    internal: bool,
    access: &Access<'_>,
    found: &mut Detection,
) -> Result<(), Failure> {
    let started = Instant::now();
    let make = |kind, address: &Url| Connection {
        internal,
        ..Connection::new(kind, address.as_str())
    };
    let mut address = parse_address(typed)?;
    let client = access.client(&make(Kind::OaiPmh, &address))?.staying();
    found.requests = 1;
    if let Some((software, mark)) = recognise(&address.as_str().to_lowercase()) {
        // Known even if nothing answers.
        found.software = Some(software);
        found.evidence.push(mark.to_owned());
    }
    let page = match client.ask(&address) {
        // Typed without "https://", it may be a site that has none, behind a
        // firewall that refuses or says nothing.
        Err(f) if matches!(f.code, Code::Unreachable | Code::Timeout) && !typed.contains("://") => {
            address = parse_address(&format!("http://{typed}"))?;
            client.ask(&address)?
        }
        page => page?,
    };
    found.address = address.to_string();
    if !same_site(&address, &page.url) {
        found.elsewhere = Some(page.url.clone());
        let host = page.url.host_str().unwrap_or_default();
        return Err(Failure::new(Code::Moved, host));
    }

    // The address may be the interface's own.
    let mut tried = String::new();
    if let Some(connection) = interface(&page, &address, make) {
        tried.clone_from(&connection.address);
        found.evidence.push("the address itself".to_owned());
        found.version = told_version(&page);
        if found.try_one(connection, access) {
            return Ok(());
        }
    }

    if wants_password(&page) {
        let mut kind = found.software.and_then(Software::kind);
        if is_file(&address) {
            kind = Some(Kind::File);
        }
        let bare = without_request(&address);
        let connection = make(kind.unwrap_or_else(|| kind_of_oai(&bare)), &bare);
        found.connection = Some(connection);
        found.state = State::NeedsAccount(Account::Password);
        return Ok(());
    }
    if is_file(&address) && page.status == 200 && found.try_one(make(Kind::File, &address), access)
    {
        return Ok(());
    }

    if found.software.is_none()
        && let Some((software, mark)) = recognise(&seen(&address, &page))
    {
        found.software = Some(software);
        found.evidence.push(mark.to_owned());
    }
    found.version = found.software.and_then(|s| version(&page, s));
    let walled = page.is_bot_wall();
    if walled {
        let wall = Failure::new(Code::BotProtection, place(&page.url));
        found.failures.push(wall);
    } else {
        found.elsewhere = lead(&page);
    }

    let bases = bases(&address, &page.url, found.software);
    match found.software.map(|s| s.way) {
        Some(Way::WithAccount(kind, account)) => {
            found.connection = Some(make(kind, &bases[0]));
            found.state = State::NeedsAccount(account);
            return Ok(());
        }
        Some(Way::Open(kind)) => {
            for base in own_addresses(kind, &address, &bases) {
                if started.elapsed() > MAX_TIME || found.walls() >= MAX_WALLS {
                    break;
                }
                found.requests += 1;
                let mut connection = make(kind, &base);
                if kind == Kind::MuseumDigital {
                    connection.options.sets.extend(museum(&address));
                }
                if found.try_one(connection, access) {
                    return Ok(());
                }
                if found.public == Public::No {
                    found.state = State::Nothing(Code::UnsafeVersion);
                    return Ok(());
                }
            }
        }
        _ => {}
    }
    if found.software.is_none() {
        // This gateway has no page and names nobody: only its address tells.
        let kind = Kind::Collectionspace;
        for base in own_addresses(kind, &address, &bases) {
            found.requests += 1;
            if found.try_one(make(kind, &base), access) {
                found.software = of_kind(kind);
                found.evidence.push(place(&base));
                return Ok(());
            }
        }
    }

    let mut left = probes(&bases, found.software);
    left.truncate(MAX_REQUESTS.saturating_sub(found.requests));
    let mut tries = 0;
    'probes: for batch in left.chunks(AT_ONCE) {
        if started.elapsed() > MAX_TIME || found.walls() >= MAX_WALLS {
            break;
        }
        access.cancel.check()?;
        found.requests += batch.len();
        for (url, protocol, answer) in ask_all(&client, batch) {
            let answer = match answer {
                Ok(answer) if answer.is_bot_wall() => {
                    Err(Failure::new(Code::BotProtection, place(&answer.url)))
                }
                answer => answer,
            };
            let answer = match answer {
                Ok(answer) => answer,
                Err(failure) => {
                    found.failures.push(failure);
                    continue;
                }
            };
            let connection = hit(&answer, &url, protocol, found.software, make);
            let Some(connection) = connection.filter(|c| c.address != tried) else {
                continue;
            };
            if tries == MAX_TRIES {
                break 'probes;
            }
            tries += 1;
            found.evidence.push(place(&url));
            found.version = found.version.take().or_else(|| told_version(&answer));
            if found.try_one(connection, access) {
                // Its own path, even when it is read as any other server.
                if let Protocol::Oai(kind) = protocol {
                    found.software = found.software.or(of_kind(kind));
                }
                return Ok(());
            }
        }
    }

    if let Some(software) = found.software {
        // A wall in front of a software that is otherwise open is what to
        // solve; for a closed one it changes nothing.
        found.state = match software.way {
            Way::Closed => State::Closed,
            _ if found.walls() > 0 => State::Nothing(Code::BotProtection),
            _ => State::Nothing(Code::InterfaceClosed),
        };
    } else if walled {
        found.state = State::Nothing(Code::BotProtection);
    } else {
        page.ok()?;
        if let Some(url) = &found.elsewhere {
            found.state = State::Nothing(Code::Moved);
            let host = url.host_str().unwrap_or_default();
            found.failures.push(Failure::new(Code::Moved, host));
        }
    }
    Ok(())
}

fn site(url: &Url) -> Url {
    let mut url = url.clone();
    url.set_path("/");
    url.set_query(None);
    url
}

/// Pages inside an installation, when nothing tells which software it is.
const USUAL_PAGES: [&str; 8] = [
    "/s/",
    "/index.php",
    "/search",
    "/items",
    "/collections",
    "/objects",
    "/handle/",
    "/browse",
];

/// Where the installation may be: the page's address without what is inside
/// the software, then the root of the site.
fn bases(typed: &Url, page: &Url, software: Option<&Software>) -> Vec<Url> {
    let inside = software.map_or(&USUAL_PAGES[..], |s| s.inside);
    let mut bases = Vec::new();
    for mut url in [root(page, inside), root(typed, inside), site(page)] {
        let path = url.path().to_owned();
        if let Some((folder, last)) = path.rsplit_once('/')
            && last.contains('.')
        {
            // The name of a page.
            url.set_path(&format!("{folder}/"));
        }
        let known = |b: &Url| b.path().trim_end_matches('/') == url.path().trim_end_matches('/');
        if !bases.iter().any(known) {
            bases.push(url);
        }
    }
    bases
}

/// Address, cookies and page, in lower case. Of the links to other sites only
/// the host stays: the site of a university names its library's catalogue.
fn seen(typed: &Url, page: &Answer) -> String {
    let own = page.url.host_str().unwrap_or_default();
    let mut out = format!("{typed}\n{}\n{}\n", page.url, page.header("set-cookie"));
    let text = page.text();
    let mut pieces = text.split("://");
    out.push_str(pieces.next().unwrap_or_default());
    for piece in pieces {
        let host = piece.find(|c: char| !(c.is_alphanumeric() || "-.:".contains(c)));
        let (host, rest) = piece.split_at(host.unwrap_or(piece.len()));
        let end = |c: char| c.is_whitespace() || "\"'<>)".contains(c);
        let foreign = !host.eq_ignore_ascii_case(own);
        let skipped = rest.find(end).filter(|_| foreign).unwrap_or(0);
        out.extend(["://", host, &rest[skipped..]]);
    }
    out.to_lowercase()
}

/// What an interface says of itself.
fn told_version(answer: &Answer) -> Option<String> {
    let header = answer.header("omeka-s-version");
    if !header.is_empty() {
        return Some(header.to_owned());
    }
    let body = answer.json().ok()?;
    [
        "version.number",
        "lucene.solr-spec-version",
        "dspaceVersion",
    ]
    .iter()
    .find_map(|path| text_at(&body, path))
}

/// What a page says made it: `<meta name="generator" content="Koha 25.11">`.
fn version(page: &Answer, software: &Software) -> Option<String> {
    if let Some(told) = told_version(page) {
        return Some(told);
    }
    let text = page.text();
    let lower = text.to_ascii_lowercase();
    let at = ["name=\"generator\"", "name='generator'"]
        .iter()
        .find_map(|m| lower.find(m))?;
    let from = lower[..at].rfind('<')?;
    let tag = &text[from..from + lower[from..].find('>')?];
    let value = tag.split_once("content=\"")?.1.split('"').next()?;
    let name = software.name.split(' ').next()?;
    value.strip_prefix(name)?;
    let number = value
        .split_whitespace()
        .find(|w| w.starts_with(|c: char| c.is_ascii_digit()))?;
    Some(number.chars().take(40).collect())
}

/// A link of the page to the catalogue of a software, on another host.
fn lead(page: &Answer) -> Option<Url> {
    const PATHS: [&str; 4] = ["/cgi-bin/koha/", "/opac_css", "/xmlui", "/primo-explore/"];
    page.text().split("href=\"").skip(1).find_map(|rest| {
        let link = rest.split('"').next()?;
        if !link.starts_with("http") || !PATHS.iter().any(|p| link.contains(p)) {
            return None;
        }
        let url = parse_address(&link.replace("&amp;", "&")).ok()?;
        (!same_site(&url, &page.url)).then_some(url)
    })
}

/// Whether the server itself asks who is there, as for a folder behind a
/// password.
fn wants_password(answer: &Answer) -> bool {
    let asked = answer.headers.get("www-authenticate");
    answer.status == 401 && asked.is_some_and(|h| h.to_ascii_lowercase().contains("basic"))
}

/// An export left at an address, by the end of its name.
fn is_file(address: &Url) -> bool {
    const ENDS: [&str; 11] = [
        "csv", "tsv", "txt", "xlsx", "xls", "ods", "xml", "json", "mrc", "marc", "iso2709",
    ];
    let end = address.path().rsplit_once('.').map(|(_, end)| end);
    end.is_some_and(|e| ENDS.contains(&e.to_ascii_lowercase().as_str()))
}

/// The address of an OAI-PMH server, from the one of an answer it gives. Its
/// own parameters stay, as PMB's "source_id".
fn without_request(typed: &Url) -> Url {
    let mut bare = typed.clone();
    bare.set_query(None);
    let own: Vec<_> = typed
        .query_pairs()
        .filter(|(k, _)| !["verb", "metadataPrefix", "set"].contains(&k.as_ref()))
        .collect();
    if !own.is_empty() {
        bare.query_pairs_mut().extend_pairs(own);
    }
    bare
}

/// The connection of an address that is an interface already.
fn interface(
    answer: &Answer,
    typed: &Url,
    make: impl Fn(Kind, &Url) -> Connection,
) -> Option<Connection> {
    let mut bare = typed.clone();
    bare.set_query(None);
    if let Ok(root) = answer.xml() {
        if root.name == "OAI-PMH" {
            let bare = without_request(typed);
            return Some(make(kind_of_oai(&bare), &bare));
        }
        let sru = root.name == "searchRetrieveResponse" || sru::explain_of(&root).is_some();
        return sru.then(|| make(Kind::Sru, &bare));
    }
    let body = answer.json().ok()?;
    if let Some(kind) = search_engine(&body) {
        return Some(make(kind, &site(typed)));
    }
    if answer.headers.keys().any(|h| h.starts_with("omeka-s")) {
        return Some(make(Kind::OmekaS, typed));
    }
    if text_at(&body, "dspaceVersion").is_some() {
        return Some(make(Kind::Dspace, typed));
    }
    let mut connection = make(Kind::JsonApi, typed);
    connection.options.api = Some(propose_api(answer)?.api);
    Some(connection)
}

fn kind_of_oai(base: &Url) -> Kind {
    let path = base.path().trim_end_matches('/');
    if path.ends_with("/connector_out.php") {
        return Kind::Pmb;
    }
    let host = base.host_str().unwrap_or_default();
    if host.contains(".museum-digital.") {
        return Kind::MuseumDigital;
    }
    OAI_PATHS
        .iter()
        .find(|(p, kind)| *kind != Kind::OaiPmh && path.ends_with(p))
        .map_or(Kind::OaiPmh, |(_, kind)| *kind)
}

/// What the root of a search engine, or the status page of Solr, says.
fn search_engine(body: &serde_json::Value) -> Option<Kind> {
    if text_at(body, "lucene.solr-spec-version").is_some() {
        return Some(Kind::Solr);
    }
    text_at(body, "version.number")?;
    if text_at(body, "version.distribution").as_deref() == Some("opensearch") {
        return Some(Kind::Opensearch);
    }
    text_at(body, "cluster_name").map(|_| Kind::Elasticsearch)
}

/// The page of one museum in a portal of hundreds: only that one is meant.
fn museum(typed: &Url) -> Option<String> {
    let page = typed.path().split_once("/institution/").map(|(_, n)| n);
    let query = typed.query_pairs().find(|(k, _)| k == "instnr");
    let number = page.map(str::to_owned).or(query.map(|(_, n)| n.into()))?;
    let number = number.split('/').next()?;
    let whole = !number.is_empty() && number.chars().all(|c| c.is_ascii_digit());
    whole.then(|| format!("institution:{number}"))
}

/// Where a recognised software may have its own interface.
fn own_addresses(kind: Kind, typed: &Url, bases: &[Url]) -> Vec<Url> {
    match kind {
        // The address of its connector holds a number only the librarian has.
        Kind::Pmb => Vec::new(),
        Kind::Collectionspace => {
            // "/cspace/core" is the museum's side of "/gateway/core".
            let mut parts = typed.path().split('/').filter(|p| !p.is_empty());
            let name = parts.find(|p| *p == "gateway" || *p == "cspace");
            let name = name.and_then(|_| parts.next());
            name.map(|n| under(&site(typed), &format!("gateway/{n}")))
                .into_iter()
                .collect()
        }
        _ => bases[..bases.len().min(2)].to_vec(),
    }
}

fn probes(bases: &[Url], software: Option<&Software>) -> Vec<(Url, Protocol)> {
    let own = software.and_then(Software::kind);
    let first = &bases[0];
    let mut list: Vec<(Url, Protocol)> = Vec::new();
    let mut add = |url: Url, protocol| {
        if !list.iter().any(|(u, _)| *u == url) {
            list.push((url, protocol));
        }
    };
    if software.is_some_and(|s| s.id == "emuseum") {
        let json = Protocol::Json(Kind::JsonApi);
        add(under(first, "objects/json"), json);
    }
    if software.is_none() {
        // These cost little and leave no doubt.
        for base in bases {
            let omeka = under(base, "api/items?per_page=1");
            add(omeka, Protocol::Json(Kind::OmekaS));
        }
        add(under(first, "server/api"), Protocol::Json(Kind::Dspace));
        let solr = under(&site(first), "solr/admin/info/system?wt=json");
        add(solr, Protocol::Json(Kind::Solr));
        let explain = [("operation", "explain"), ("version", "1.2")];
        for path in SRU_PATHS {
            add(with_query(&under(first, path), &explain), Protocol::Sru);
        }
    }
    for (n, (path, kind)) in OAI_PATHS.iter().enumerate() {
        // Another software's own path, when this one is known.
        if software.is_some() && *kind != Kind::OaiPmh && Some(*kind) != own {
            continue;
        }
        let folders = if n < 5 { bases.len() } else { 1 };
        for base in &bases[..folders] {
            let url = under(base, &format!("{path}?verb=Identify"));
            add(url, Protocol::Oai(*kind));
        }
    }
    list
}

type Asked = (Url, Protocol, Result<Answer, Failure>);

fn ask_all(client: &Client, batch: &[(Url, Protocol)]) -> Vec<Asked> {
    std::thread::scope(|scope| {
        let threads: Vec<_> = batch
            .iter()
            .map(|(url, protocol)| (url, protocol, scope.spawn(move || client.ask(url))))
            .collect();
        threads
            .into_iter()
            .map(|(url, protocol, thread)| {
                let answer = thread.join().unwrap_or(Err(Code::Unreachable.into()));
                (url.clone(), *protocol, answer)
            })
            .collect()
    })
}

/// The connection to try when an answer is what the protocol promises.
fn hit(
    answer: &Answer,
    url: &Url,
    protocol: Protocol,
    software: Option<&Software>,
    make: impl Fn(Kind, &Url) -> Connection,
) -> Option<Connection> {
    // A probe that is sent to another site is another site's answer.
    if !same_site(url, &answer.url) {
        return None;
    }
    let mut base = answer.url.clone();
    base.set_query(None);
    match protocol {
        Protocol::Oai(kind) => {
            oai::identity(&answer.xml().ok()?)?;
            // An open software found by its page, and not where it should be.
            let own = software.and_then(Software::kind);
            let kind = own
                .filter(|k| harvested::server(*k).is_some())
                .unwrap_or(kind);
            // These two are read by their own interface, which did not answer.
            let kind = match kind {
                Kind::Dspace | Kind::OmekaClassic => Kind::OaiPmh,
                other => other,
            };
            Some(make(kind, &base))
        }
        Protocol::Sru => {
            sru::explain_of(&answer.xml().ok()?)?;
            Some(make(Kind::Sru, &base))
        }
        Protocol::Json(Kind::OmekaS) => {
            let body = answer.json().ok()?;
            let item = body.as_array()?.first()?;
            if item.get("element_texts").is_some() {
                Some(make(Kind::OmekaClassic, &base))
            } else {
                item.get("o:id").map(|_| make(Kind::OmekaS, &base))
            }
        }
        Protocol::Json(Kind::Dspace) => {
            text_at(&answer.json().ok()?, "dspaceVersion")?;
            Some(make(Kind::Dspace, &base))
        }
        Protocol::Json(Kind::Solr) => {
            let kind = search_engine(&answer.json().ok()?)?;
            Some(make(kind, &root(&base, &["/admin/"])))
        }
        Protocol::Json(_) => {
            let mut connection = make(Kind::JsonApi, url);
            connection.options.api = Some(propose_api(answer)?.api);
            Some(connection)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_museum_of_a_portal() {
        let of = |url: &str| museum(&Url::parse(url).unwrap());
        let one = Some("institution:43".to_owned());
        assert_eq!(of("https://a.museum-digital.de/institution/43"), one);
        assert_eq!(of("https://a.museum-digital.de/objects?instnr=43"), one);
        assert_eq!(of("https://a.museum-digital.de/objects?instnr=4%26x"), None);
        assert_eq!(of("https://a.museum-digital.de/"), None);
    }
}
