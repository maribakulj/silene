//! The only way out to a source.
//!
//! Blocking: a reading runs on its own thread, never inside an async task.
//! Every request is bounded in size, time and number, keeps a polite pace per
//! host, and goes only where [`crate::guard`] allows. TLS certificates are
//! always verified. Credentials go to the origin they were given for, over
//! HTTPS or to this machine, and appear in no message.

use crate::failure::{Code, Failure};
use crate::guard::{Perimeter, is_loopback};
use reqwest::blocking::{Body, Client as Inner};
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};
use url::{Origin, Url};

pub const USER_AGENT: &str = concat!("Silene/", env!("CARGO_PKG_VERSION"));
const MAX_REDIRECTS: usize = 5;
/// The longest wait a server may ask for before Silene gives up for now.
const MAX_WAIT: Duration = Duration::from_secs(120);

/// How Silene reaches the network: for the IT service, the same for all
/// sources.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Network {
    /// `http://proxy.example.org:3128`. Machines of the internal network are
    /// reached directly. Never read from the environment.
    pub proxy: Option<String>,
    /// PEM certificates trusted in addition to the system's.
    pub ca_file: Option<PathBuf>,
    /// The least time between two requests to one host.
    pub pace_ms: u64,
    /// For the connection, then for each silence of the server.
    pub timeout_s: u64,
    /// For one whole answer.
    pub answer_s: u64,
    pub max_answer_bytes: u64,
    pub retries: u32,
    /// Before the first retry; doubled at each one.
    pub backoff_ms: u64,
}

impl Default for Network {
    fn default() -> Self {
        Self {
            proxy: None,
            ca_file: None,
            pace_ms: 100,
            timeout_s: 60,
            answer_s: 300,
            max_answer_bytes: 32 * 1024 * 1024,
            retries: 4,
            backoff_ms: 1000,
        }
    }
}

/// The proxy's address may hold a password.
impl std::fmt::Debug for Network {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Network")
            .field("proxy", &self.proxy.is_some())
            .field("ca_file", &self.ca_file)
            .field("pace_ms", &self.pace_ms)
            .finish_non_exhaustive()
    }
}

/// Stops a reading from another thread.
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn check(&self) -> Result<(), Failure> {
        if self.0.load(Ordering::Relaxed) {
            return Err(Code::Cancelled.into());
        }
        Ok(())
    }

    /// Waits, but not past a cancellation.
    pub fn sleep(&self, total: Duration) -> Result<(), Failure> {
        let end = Instant::now() + total;
        loop {
            self.check()?;
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            std::thread::sleep(left.min(Duration::from_millis(100)));
        }
    }
}

/// How to sign in, for one origin.
#[derive(Clone)]
enum Auth {
    Basic(String, String),
    Header(&'static str, String),
}

/// An answer, whatever its status.
#[derive(Debug, Clone)]
pub struct Answer {
    /// Where it came from, after redirections.
    pub url: Url,
    pub status: u16,
    /// Lower-case names.
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

impl Answer {
    pub fn header(&self, name: &str) -> &str {
        self.headers.get(name).map_or("", String::as_str)
    }

    pub fn text(&self) -> std::borrow::Cow<'_, str> {
        String::from_utf8_lossy(&self.body)
    }

    pub fn json(&self) -> Result<serde_json::Value, Failure> {
        serde_json::from_slice(self.bare_body()).map_err(|_| self.not("JSON"))
    }

    pub fn xml(&self) -> Result<silene_formats::xml::Element, Failure> {
        silene_formats::xml::parse(self.bare_body()).map_err(|e| {
            let looks = self.bare_body().starts_with(b"<") && !self.is_html();
            if looks { e.into() } else { self.not("XML") }
        })
    }

    /// Without the byte order mark or the blank lines some servers put first.
    fn bare_body(&self) -> &[u8] {
        let body = self.body.trim_ascii_start();
        body.strip_prefix(b"\xEF\xBB\xBF")
            .unwrap_or(body)
            .trim_ascii_start()
    }

    pub fn is_html(&self) -> bool {
        let head = String::from_utf8_lossy(&self.body[..self.body.len().min(512)]).to_lowercase();
        head.contains("<!doctype html") || head.contains("<html")
    }

    fn not(&self, what: &str) -> Failure {
        if self.is_bot_wall() {
            return Failure::new(Code::BotProtection, host(&self.url));
        }
        let kind = self.header("content-type").split(';').next().unwrap_or("");
        Failure::new(
            Code::NotUnderstood,
            format!("{} answered {kind:?}, not {what}", place(&self.url)),
        )
    }

    /// A page that asks the visitor to prove they are a person.
    pub fn is_bot_wall(&self) -> bool {
        if self.header("cf-mitigated") == "challenge"
            || !self.header("x-amzn-waf-action").is_empty()
        {
            return true;
        }
        if !self.is_html() {
            return false;
        }
        let page = self.text();
        [
            "/orchestrate/chl_page",
            "<title>Bot Detection</title>",
            "<title>Verifying your browser",
            "rification de votre navigateur",
            "This website requires JS enabled and cookies",
            "Making sure you&#39;re not a bot",
            "within.website/x/cmd/anubis",
            "_Incapsula_Resource",
            "awsWafCookieDomainList",
            "go-away challenge",
            "<title>Just a moment...</title>",
            "atom_challenge",
            "/bot-challenge",
        ]
        .iter()
        .any(|mark| page.contains(mark))
    }

    /// The answer if its status is a success, the reason otherwise.
    pub fn ok(self) -> Result<Self, Failure> {
        let code = match self.status {
            200..=299 => return Ok(self),
            _ if self.is_bot_wall() => Code::BotProtection,
            300..=399 => Code::Moved,
            401 | 403 | 407 => Code::AccessDenied,
            404 | 410 => Code::NotFound,
            429 => Code::RateLimited,
            500..=599 => Code::ServerError,
            _ => Code::ProtocolError,
        };
        Err(Failure::new(
            code,
            format!("{} answered {}", place(&self.url), self.status),
        ))
    }
}

fn host(url: &Url) -> &str {
    url.host_str().unwrap_or_default()
}

/// Host and path: a query may hold a key.
pub fn place(url: &Url) -> String {
    format!("{}{}", host(url), url.path())
}

/// Checks each name at the moment of connecting to it.
struct GuardedDns {
    perimeter: Perimeter,
    proxy_host: Option<String>,
}

impl Resolve for GuardedDns {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        let perimeter = match &self.proxy_host {
            // The operator gave the proxy: it is theirs, wherever it is.
            Some(proxy) if *proxy == host => Perimeter::trusting(&host),
            _ => self.perimeter.clone(),
        };
        // The system resolver blocks: it gets a thread, for as long as it
        // needs; the connection's own timeout stops waiting for it.
        let (send, receive) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            let _ = send.send(perimeter.resolve(&host));
        });
        Box::pin(async move {
            let found = receive
                .await
                .unwrap_or_else(|_| Err(Code::NameNotFound.into()))?;
            Ok(Box::new(found.into_iter()) as Addrs)
        })
    }
}

/// When each host may next be asked. One for the whole program: two sources on
/// one host share its patience.
static PACE: LazyLock<Mutex<HashMap<String, Instant>>> = LazyLock::new(Mutex::default);

/// Whether a password may be sent there without anyone reading it.
pub fn check_secure(address: &Url) -> Result<(), Failure> {
    if address.scheme() != "https" && !is_loopback(address) {
        return Err(Failure::new(Code::InsecureCredentials, host(address)));
    }
    Ok(())
}

/// A client for one source.
#[derive(Clone)]
pub struct Client {
    inner: Inner,
    perimeter: Perimeter,
    network: Network,
    cancel: Cancel,
    auth: Option<(Origin, Auth)>,
    accept: Option<&'static str>,
    stays: bool,
}

enum Payload<'a> {
    None,
    Json(&'a serde_json::Value),
    Form(String),
}

impl Client {
    pub fn new(perimeter: Perimeter, network: &Network, cancel: &Cancel) -> Result<Self, Failure> {
        let config = |what: &str| Failure::new(Code::BadConfiguration, what);
        let mut builder = Inner::builder()
            .user_agent(USER_AGENT)
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(network.timeout_s.min(30)))
            .timeout(Duration::from_secs(network.timeout_s))
            .pool_max_idle_per_host(4)
            .pool_idle_timeout(Duration::from_secs(30))
            .no_proxy();
        let mut proxy_host = None;
        if let Some(address) = &network.proxy {
            let proxy = Url::parse(address).map_err(|_| config("proxy"))?;
            proxy_host = proxy.host_str().map(str::to_owned);
            let perimeter = perimeter.clone();
            builder = builder.proxy(reqwest::Proxy::custom(move |url| {
                let name = url.host_str().unwrap_or_default();
                let direct = perimeter.allows_internal(name) || is_loopback(url);
                (!direct).then(|| proxy.clone())
            }));
        }
        if let Some(path) = &network.ca_file {
            let pem = std::fs::read(path).map_err(|_| config("ca_file"))?;
            let certificates =
                reqwest::Certificate::from_pem_bundle(&pem).map_err(|_| config("ca_file"))?;
            builder = builder.tls_certs_merge(certificates);
        }
        let dns = GuardedDns {
            perimeter: perimeter.clone(),
            proxy_host,
        };
        let inner = builder
            .dns_resolver(Arc::new(dns))
            .build()
            .map_err(|_| config("network"))?;
        Ok(Self {
            inner,
            perimeter,
            network: network.clone(),
            cancel: cancel.clone(),
            auth: None,
            accept: None,
            stays: false,
        })
    }

    fn with_auth(mut self, address: &Url, auth: Auth) -> Result<Self, Failure> {
        check_secure(address)?;
        self.auth = Some((address.origin(), auth));
        Ok(self)
    }

    /// Signs the requests to the origin of `address`, and no other.
    pub fn with_basic(self, address: &Url, user: &str, password: &str) -> Result<Self, Failure> {
        self.with_auth(address, Auth::Basic(user.to_owned(), password.to_owned()))
    }

    pub fn with_header(
        self,
        address: &Url,
        name: &'static str,
        value: String,
    ) -> Result<Self, Failure> {
        self.with_auth(address, Auth::Header(name, value))
    }

    /// For an interface that gives more to who names the form wanted.
    pub fn accepting(mut self, form: &'static str) -> Self {
        self.accept = Some(form);
        self
    }

    /// Does not go to another site: a redirection to one is given as the
    /// answer, with the address it leads to, which nobody asked anything.
    pub fn staying(mut self) -> Self {
        self.stays = true;
        self
    }

    pub fn cancel(&self) -> &Cancel {
        &self.cancel
    }

    /// The answer of a successful GET.
    pub fn get(&self, url: &Url) -> Result<Answer, Failure> {
        self.ask(url)?.ok()
    }

    /// The answer of a GET, whatever its status.
    pub fn ask(&self, url: &Url) -> Result<Answer, Failure> {
        self.send(url, &Payload::None)
    }

    /// A question put as JSON: Silene only sends searches, never a change.
    pub fn post_json(&self, url: &Url, body: &serde_json::Value) -> Result<Answer, Failure> {
        self.send(url, &Payload::Json(body))?.ok()
    }

    pub fn post_form(&self, url: &Url, fields: &[(&str, &str)]) -> Result<Answer, Failure> {
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(fields)
            .finish();
        self.send(url, &Payload::Form(body))?.ok()
    }

    fn send(&self, url: &Url, payload: &Payload<'_>) -> Result<Answer, Failure> {
        let mut attempt = 0;
        loop {
            self.cancel.check()?;
            let result = self.follow(url, payload);
            let last = attempt >= self.network.retries;
            let backoff = Duration::from_millis(self.network.backoff_ms) * 2u32.pow(attempt.min(8));
            let wait = match &result {
                Ok(a) if matches!(a.status, 429 | 502 | 503 | 504) && !a.is_bot_wall() => {
                    match retry_after(a.header("retry-after")) {
                        Some(asked) if asked > MAX_WAIT => return result,
                        Some(asked) => asked.max(backoff),
                        None => backoff,
                    }
                }
                Err(f) if matches!(f.code, Code::Unreachable | Code::Timeout) => backoff,
                _ => return result,
            };
            if last {
                return result;
            }
            attempt += 1;
            let (wait, address) = (wait.min(MAX_WAIT), place(url));
            tracing::info!(
                address,
                attempt,
                ?wait,
                "the source did not answer and is asked again"
            );
            self.cancel.sleep(wait)?;
        }
    }

    fn follow(&self, url: &Url, payload: &Payload<'_>) -> Result<Answer, Failure> {
        let asked = url;
        let mut url = url.clone();
        for _ in 0..=MAX_REDIRECTS {
            let mut response = self.once(&url, payload)?;
            let next = response
                .headers()
                .get("location")
                .filter(|_| response.status().is_redirection())
                .and_then(|l| l.to_str().ok())
                .and_then(|l| url.join(l).ok());
            match next {
                // A question sent by POST is not sent again elsewhere.
                Some(next) if matches!(payload, Payload::None) => {
                    stays_secure(&url, &next)?;
                    if self.stays && !same_site(asked, &next) {
                        return Ok(Answer {
                            status: response.status().as_u16(),
                            headers: HashMap::new(),
                            url: next,
                            body: Vec::new(),
                        });
                    }
                    url = next;
                }
                _ => {
                    let limit = self.network.max_answer_bytes;
                    let body = self.read_body(&mut response, limit)?;
                    let mut headers = HashMap::<String, String>::new();
                    for (name, value) in response.headers() {
                        let value = String::from_utf8_lossy(value.as_bytes()).into_owned();
                        match headers.get_mut(name.as_str()) {
                            // These two say something else each time.
                            Some(told) if ["set-cookie", "link"].contains(&name.as_str()) => {
                                told.push_str(", ");
                                told.push_str(&value);
                            }
                            _ => {
                                headers.insert(name.as_str().to_owned(), value);
                            }
                        }
                    }
                    return Ok(Answer {
                        status: response.status().as_u16(),
                        headers,
                        url,
                        body,
                    });
                }
            }
        }
        Err(Failure::new(Code::Moved, "too many redirections"))
    }

    fn once(
        &self,
        url: &Url,
        payload: &Payload<'_>,
    ) -> Result<reqwest::blocking::Response, Failure> {
        self.perimeter.check_url(url)?;
        if self.network.proxy.is_some()
            && let Some(url::Host::Domain(name)) = url.host()
        {
            // The proxy resolves the name itself. What this machine can see of
            // it is still checked; a name it cannot resolve is the proxy's.
            match self.perimeter.resolve(name) {
                Err(f) if f.code != Code::NameNotFound => return Err(f),
                _ => {}
            }
        }
        self.keep_pace(url)?;
        let mut request = match payload {
            Payload::None => self.inner.get(url.clone()),
            Payload::Json(value) => self
                .inner
                .post(url.clone())
                .header("content-type", "application/json")
                .body(Body::from(value.to_string())),
            Payload::Form(body) => self
                .inner
                .post(url.clone())
                .header("content-type", "application/x-www-form-urlencoded")
                .body(body.clone()),
        };
        if let Some(form) = self.accept {
            request = request.header("accept", form);
        }
        if let Some((origin, auth)) = &self.auth
            && *origin == url.origin()
        {
            request = match auth {
                Auth::Basic(user, password) => request.basic_auth(user, Some(password)),
                Auth::Header(name, value) => request.header(*name, value),
            };
        }
        request.send().map_err(|e| failure_of(&e, url))
    }

    fn keep_pace(&self, url: &Url) -> Result<(), Failure> {
        let gap = Duration::from_millis(self.network.pace_ms);
        let turn = {
            let mut pace = PACE.lock().unwrap_or_else(PoisonError::into_inner);
            let now = Instant::now();
            pace.retain(|_, at| *at > now);
            let next = pace.entry(host(url).to_owned()).or_insert(now);
            let turn = (*next).max(now);
            *next = turn + gap;
            turn
        };
        self.cancel
            .sleep(turn.saturating_duration_since(Instant::now()))
    }

    /// Reads at most `limit` bytes once decompressed: a small answer that
    /// unfolds into a huge one stops here too.
    fn read_body(&self, from: &mut impl Read, limit: u64) -> Result<Vec<u8>, Failure> {
        let mut body = Vec::new();
        Bounded::new(from, limit, self)
            .read_to_end(&mut body)
            .map_err(failure_of_io)?;
        Ok(body)
    }

    /// A file of any size, read as it comes, up to `limit` bytes.
    pub fn download(&self, url: &Url, limit: u64) -> Result<impl Read + use<>, Failure> {
        let mut url = url.clone();
        for _ in 0..=MAX_REDIRECTS {
            let response = self.once(&url, &Payload::None)?;
            let status = response.status();
            let next = response.headers().get("location").and_then(|l| {
                let l = l.to_str().ok().filter(|_| status.is_redirection())?;
                url.join(l).ok()
            });
            match next {
                Some(next) => {
                    stays_secure(&url, &next)?;
                    url = next;
                }
                None if status.is_success() => {
                    let mut bounded = Bounded::new(response, limit, self);
                    bounded.deadline = Instant::now() + Duration::from_secs(6 * 3600);
                    return Ok(bounded);
                }
                None => {
                    let empty = Answer {
                        url,
                        status: status.as_u16(),
                        headers: HashMap::new(),
                        body: Vec::new(),
                    };
                    return Err(empty.ok().err().unwrap_or(Code::ProtocolError.into()));
                }
            }
        }
        Err(Failure::new(Code::Moved, "too many redirections"))
    }
}

/// Someone on the way could answer in the place of the server.
fn stays_secure(from: &Url, to: &Url) -> Result<(), Failure> {
    if from.scheme() == "https" && to.scheme() != "https" {
        return Err(Failure::new(Code::Moved, "from HTTPS to HTTP"));
    }
    Ok(())
}

struct Bounded<R> {
    from: R,
    left: u64,
    deadline: Instant,
    cancel: Cancel,
}

impl<R: Read> Bounded<R> {
    fn new(from: R, limit: u64, client: &Client) -> Self {
        Self {
            from,
            left: limit,
            deadline: Instant::now() + Duration::from_secs(client.network.answer_s),
            cancel: client.cancel.clone(),
        }
    }
}

impl<R: Read> Read for Bounded<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.cancel.check().map_err(std::io::Error::other)?;
        if Instant::now() > self.deadline {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        let n = self.from.read(buf)?;
        if n as u64 > self.left {
            return Err(std::io::Error::other(Failure::from(Code::TooLarge)));
        }
        self.left -= n as u64;
        Ok(n)
    }
}

/// The failure an error carries through a reader, or the closest code.
pub fn failure_of_io(error: std::io::Error) -> Failure {
    if let Some(ours) = error
        .get_ref()
        .and_then(|e| e.downcast_ref::<Failure>().cloned())
    {
        return ours;
    }
    match error.kind() {
        std::io::ErrorKind::TimedOut => Code::Timeout.into(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied => {
            Code::FileMissing.into()
        }
        kind => Failure::new(Code::Unreachable, kind.to_string()),
    }
}

fn failure_of(error: &reqwest::Error, url: &Url) -> Failure {
    let mut source: Option<&dyn std::error::Error> = Some(error);
    let (mut chain, mut last) = (String::new(), String::new());
    while let Some(e) = source {
        if let Some(ours) = e.downcast_ref::<Failure>() {
            return ours.clone();
        }
        last = e.to_string();
        chain.push_str(&last.to_lowercase());
        source = e.source();
    }
    let code = if error.is_timeout() {
        Code::Timeout
    } else if chain.contains("certificate") || chain.contains("tls handshake") {
        // Expired, another name, an unknown authority: what to correct.
        let why: String = last.chars().take(300).collect();
        return Failure::new(Code::TlsInvalid, format!("{}: {why}", host(url)));
    } else {
        Code::Unreachable
    };
    Failure::new(code, host(url))
}

/// Seconds, or a date.
fn retry_after(value: &str) -> Option<Duration> {
    let value = value.trim();
    if let Ok(seconds) = value.parse() {
        return Some(Duration::from_secs(seconds));
    }
    let at = httpdate::parse_http_date(value).ok()?;
    Some(at.duration_since(SystemTime::now()).unwrap_or_default())
}

/// The same host, give or take "www.".
pub(crate) fn same_site(a: &Url, b: &Url) -> bool {
    let name = |u: &Url| {
        let host = u.host_str().unwrap_or_default().to_lowercase();
        host.strip_prefix("www.").map(str::to_owned).unwrap_or(host)
    };
    name(a) == name(b)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_redirection_never_leaves_https() {
        let at = |text: &str| Url::parse(text).unwrap();
        for (from, to, allowed) in [
            ("https://a.example/1", "http://a.example/2", false),
            ("https://a.example/1", "https://b.example/", true),
            ("http://a.example/1", "https://a.example/", true),
            ("http://a.example/1", "http://a.example/2", true),
        ] {
            assert_eq!(
                stays_secure(&at(from), &at(to)).is_ok(),
                allowed,
                "{from} {to}"
            );
        }
    }
}
