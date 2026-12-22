//! What stands before every route: who asks, how often, under which name, and
//! whether anything is published at all.

use crate::{
    Access, ApiKey, AppState, Settings,
    answer::{self, Problem, ask},
    hash_key, is_read, page,
};
use axum::{
    extract::{ConnectInfo, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use std::{
    collections::HashMap,
    fmt::Write as _,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::{PoisonError, atomic::Ordering},
    time::{Duration, Instant},
};

const MAX_ADDRESS: usize = 8 * 1024;
/// Pictures allowed for one request of another kind.
const PICTURES: u32 = 20;
const MAX_TIME: Duration = Duration::from_secs(30);
const REQUEST_ID: header::HeaderName = header::HeaderName::from_static("x-request-id");

/// Scripts are never needed; pictures are where the institution keeps them.
const POLICY: &str = "default-src 'none'; style-src 'self'; img-src 'self' https: http:; \
     form-action 'self'; base-uri 'none'; frame-ancestors 'none'";

const HEADERS: [(header::HeaderName, &str); 5] = [
    (header::CONTENT_SECURITY_POLICY, POLICY),
    (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    (header::REFERRER_POLICY, "no-referrer"),
    (header::X_FRAME_OPTIONS, "DENY"),
    (
        header::HeaderName::from_static("permissions-policy"),
        "camera=(), geolocation=(), microphone=()",
    ),
];

/// A closed list: figures and logs never hold what a visitor looked for.
fn route_name(path: &str) -> &'static str {
    const NAMES: [&str; 16] = [
        "/v1/records",
        "/v1/search",
        "/v1/facets",
        "/v1/suggest",
        "/v1/collections",
        "/v1/entities",
        "/v1/docs",
        "/v1/export",
        "/la",
        "/v1/openapi.json",
        "/oai",
        "/records",
        "/entities",
        "/assets",
        "/media",
        "/healthz",
    ];
    if path == "/" {
        return "/";
    }
    NAMES
        .into_iter()
        .find(|n| {
            path.strip_prefix(n)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        })
        .unwrap_or("other")
}

pub(crate) async fn outer(state: State<AppState>, request: Request, next: Next) -> Response {
    let id = answer::new_request();
    let mut response = answer::REQUEST
        .scope(id.clone(), watched(state, request, next, &id))
        .await;
    if let Ok(id) = HeaderValue::from_str(&id) {
        response.headers_mut().insert(REQUEST_ID, id);
    }
    response
}

async fn watched(
    State(state): State<AppState>,
    request: Request,
    next: Next,
    id: &str,
) -> Response {
    let started = Instant::now();
    let settings = state.settings();
    let route = route_name(request.uri().path());
    let method = request.method().clone();
    let head = Head::of(&request);
    let probe = matches!(request.uri().path(), "/healthz" | "/readyz");
    let long = request
        .uri()
        .path_and_query()
        .is_some_and(|p| p.as_str().len() > MAX_ADDRESS);
    let named = host(request.uri(), request.headers()).is_some_and(|h| known_host(&settings, h));
    let refused = if !named && !probe {
        // Not a word: a hostile page may have its name lead here to read us.
        Some(StatusCode::MISDIRECTED_REQUEST.into_response())
    } else if long {
        let problem = Problem::new(
            StatusCode::URI_TOO_LONG,
            "Address too long",
            "The address holds too many parameters.",
        );
        Some(problem.into_response())
    } else {
        None
    };
    let mut response = match refused {
        Some(refusal) => refusal,
        None => match tokio::time::timeout(MAX_TIME, next.run(request)).await {
            Ok(response) => response,
            Err(_) => head.refuse(&state, Problem::busy()),
        },
    };
    for (name, value) in HEADERS {
        response
            .headers_mut()
            .entry(name)
            .or_insert(HeaderValue::from_static(value));
    }
    let status = response.status().as_u16();
    let spent = started.elapsed().as_millis() as u64;
    *state
        .0
        .counters
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry((route, status))
        .or_default() += 1;
    state.0.spent.fetch_add(spent, Ordering::Relaxed);
    tracing::info!(target: "silene::access", %method, route, status, milliseconds = spent, request = id);
    response
}

/// A number cannot be made to lead elsewhere; a name can, unless it is ours.
fn known_host(settings: &Settings, asked: &str) -> bool {
    let asked = asked.strip_suffix('.').unwrap_or(asked);
    let bare = asked.trim_start_matches('[').trim_end_matches(']');
    if bare.parse::<IpAddr>().is_ok() {
        return true;
    }
    let same = |name: &str| name.eq_ignore_ascii_case(asked);
    let public = settings.site.base_url.parse::<Uri>().ok();
    let public = public.as_ref().and_then(Uri::host);
    same("localhost")
        || public.is_some_and(same)
        || settings
            .hosts
            .iter()
            .any(|h| same(h) || same(&format!("{h}.local")))
}

/// The host name asked for, without its port.
fn host<'a>(uri: &'a Uri, headers: &'a HeaderMap) -> Option<&'a str> {
    let full = match uri.host() {
        Some(host) => host,
        None => headers.get(header::HOST)?.to_str().ok()?,
    };
    if full.starts_with('[') {
        return full.split_inclusive(']').next();
    }
    full.split(':').next()
}

/// What an error page needs of a request already consumed.
pub(crate) struct Head {
    pub path: String,
    pub query: String,
    pub headers: HeaderMap,
}

impl Head {
    pub fn of(request: &Request) -> Self {
        Self {
            path: request.uri().path().to_owned(),
            query: request.uri().query().unwrap_or_default().to_owned(),
            headers: request.headers().clone(),
        }
    }

    /// An error in the form the route speaks: JSON for programs, a page for people.
    pub fn refuse(&self, state: &AppState, problem: Problem) -> Response {
        if is_api(&self.path) || self.path == "/v1" {
            return problem.into_response();
        }
        page::error(state, self, problem)
    }
}

/// What only programs read.
fn is_api(path: &str) -> bool {
    path.starts_with("/v1/")
        || path == "/oai"
        || path.starts_with("/media/")
        || path.starts_with("/la/")
        || path.starts_with("/records/") && path.ends_with("/manifest")
}

/// What a page of any site may read. The addresses of records and entities
/// are among them: they also give Linked Art.
fn is_open(path: &str) -> bool {
    is_api(path) || path.starts_with("/records/") || path.starts_with("/entities/")
}

pub(crate) async fn not_found(State(state): State<AppState>, request: Request) -> Response {
    Head::of(&request).refuse(&state, Problem::not_found())
}

pub(crate) async fn wrong_method() -> Problem {
    Problem::new(
        StatusCode::METHOD_NOT_ALLOWED,
        "Method not allowed",
        "This address is only read.",
    )
}

pub(crate) async fn gate(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    let since = state.withdrawals();
    let settings = state.settings();
    let head = Head::of(&request);
    // On a network of the institution, any site its staff visits could read us.
    let open = settings.open_to_sites && is_open(&head.path);
    let mut response = if open && request.method() == Method::OPTIONS {
        preflight()
    } else {
        match admit(&state, &settings, &request) {
            Err(problem) => head.refuse(&state, problem),
            Ok(who) => {
                request.extensions_mut().insert(who);
                let response = next.run(request).await;
                // It was read before something was withdrawn.
                if state.withdrawals() == since {
                    response
                } else {
                    head.refuse(&state, Problem::busy())
                }
            }
        }
    };
    if open {
        response.headers_mut().insert(
            header::ACCESS_CONTROL_ALLOW_ORIGIN,
            HeaderValue::from_static("*"),
        );
        response.headers_mut().insert(
            header::ACCESS_CONTROL_EXPOSE_HEADERS,
            HeaderValue::from_static("etag, last-modified, link, retry-after, x-request-id"),
        );
    }
    if !settings.open_to_sites {
        response.headers_mut().insert(
            header::HeaderName::from_static("cross-origin-resource-policy"),
            HeaderValue::from_static("same-origin"),
        );
    }
    if settings.access == Access::KeysOnly {
        if response.status() == StatusCode::UNAUTHORIZED {
            // Browsers and harvesters ask for the key: it is the password.
            response.headers_mut().insert(
                header::WWW_AUTHENTICATE,
                HeaderValue::from_static("Basic realm=\"Silene\", charset=\"UTF-8\""),
            );
        }
        response.headers_mut().insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, no-cache"),
        );
    }
    response
}

fn preflight() -> Response {
    (
        StatusCode::NO_CONTENT,
        [
            (header::ACCESS_CONTROL_ALLOW_METHODS, "GET, HEAD, POST"),
            (
                header::ACCESS_CONTROL_ALLOW_HEADERS,
                "accept, authorization, x-api-key, if-none-match",
            ),
            (header::ACCESS_CONTROL_MAX_AGE, "86400"),
        ],
    )
        .into_response()
}

fn admit(state: &AppState, settings: &Settings, request: &Request) -> Result<Who, Problem> {
    let path = request.uri().path();
    let address = Who::of(client(settings, request));
    if path.starts_with("/assets/") && is_read(request.method()) {
        return Ok(address);
    }
    let given = given_key(request.headers());
    let key = given
        .as_deref()
        .and_then(|k| holder(&settings.keys, &hash_key(k)));
    let (who, per_minute) = match key {
        Some((number, key)) => (Who::Key(number), key.per_minute),
        None => (address, settings.per_minute),
    };
    // A page of results shows twenty pictures, cheap to give: they count apart.
    let pictures = path.starts_with("/media/");
    let allowed = if pictures {
        per_minute.saturating_mul(PICTURES)
    } else {
        per_minute
    };
    let wait = state
        .0
        .buckets
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take((who, pictures), allowed, Instant::now());
    if let Some(seconds) = wait {
        return Err(Problem {
            retry_after: Some(seconds),
            ..Problem::new(
                StatusCode::TOO_MANY_REQUESTS,
                "Too many requests",
                format!("At most {allowed} requests a minute."),
            )
        });
    }
    // No address of ours is written so, and the router would answer in its way.
    if percent_encoding::percent_decode_str(path)
        .decode_utf8()
        .is_err()
    {
        return Err(Problem::not_found());
    }
    if !state.published() && path != "/robots.txt" {
        return Err(Problem {
            retry_after: Some(3600),
            ..Problem::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "Not published",
                "This catalogue is not open to the public yet.",
            )
        });
    }
    let refused = key.is_none() && (given.is_some() || settings.access == Access::KeysOnly);
    if refused {
        return Err(Problem::new(
            StatusCode::UNAUTHORIZED,
            "Key needed",
            if given.is_some() {
                "This key is not known."
            } else {
                "This catalogue is open to holders of a key."
            },
        ));
    }
    Ok(who)
}

/// The key given in `X-Api-Key`, as a bearer token, or as a Basic password.
fn given_key(headers: &HeaderMap) -> Option<String> {
    if let Some(key) = headers.get("x-api-key") {
        return key.to_str().ok().map(str::to_owned);
    }
    let (scheme, value) = headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .split_once(' ')?;
    match scheme.to_ascii_lowercase().as_str() {
        "bearer" => Some(value.trim().to_owned()),
        "basic" => {
            let pair = String::from_utf8(base64(value.trim())?).ok()?;
            pair.split_once(':').map(|(_, key)| key.to_owned())
        }
        _ => None,
    }
}

fn base64(text: &str) -> Option<Vec<u8>> {
    let (mut held, mut bits, mut out) = (0u32, 0, Vec::new());
    for b in text.trim_end_matches('=').bytes() {
        let six = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        held = held << 6 | u32::from(six);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
            held &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// Compares digests: how long it takes says nothing of a key.
fn holder<'a>(keys: &'a [ApiKey], hash: &str) -> Option<(usize, &'a ApiKey)> {
    keys.iter().enumerate().find(|(_, k)| k.hash == hash)
}

fn peer(request: &Request) -> Option<IpAddr> {
    request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip().to_canonical())
}

/// The visitor's address: the last one that a trusted proxy did not write.
fn client(settings: &Settings, request: &Request) -> IpAddr {
    let trusted = |ip: IpAddr| settings.trusted_proxies.iter().any(|n| n.contains(ip));
    let peer = peer(request).unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    if !trusted(peer) {
        return peer;
    }
    let forwarded: Vec<&str> = request
        .headers()
        .get_all("x-forwarded-for")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .collect();
    let mut last = peer;
    for hop in forwarded.into_iter().rev() {
        let Ok(ip) = hop.trim().parse::<IpAddr>() else {
            break;
        };
        last = ip.to_canonical();
        if !trusted(last) {
            break;
        }
    }
    last
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Who {
    Address(IpAddr),
    Key(usize),
}

impl Who {
    /// One subscriber holds a whole /64 in IPv6.
    pub(crate) fn of(ip: IpAddr) -> Self {
        Self::Address(match ip {
            IpAddr::V4(_) => ip,
            IpAddr::V6(v6) => IpAddr::V6(Ipv6Addr::from_bits(v6.to_bits() >> 64 << 64)),
        })
    }

    /// The /24 in IPv4, where one hand holds many addresses.
    pub fn network(self) -> Self {
        match self {
            Self::Address(IpAddr::V4(v4)) => {
                Self::Address(Ipv4Addr::from_bits(v4.to_bits() & 0xffff_ff00).into())
            }
            other => other,
        }
    }
}

/// What each client may still ask: refilled with time, half a minute's worth
/// at most.
#[derive(Default)]
pub(crate) struct Buckets(HashMap<(Who, bool), (f64, Instant)>);

impl Buckets {
    const MOST: usize = 50_000;

    /// `None` when the request is allowed, else how many seconds to wait.
    fn take(&mut self, who: (Who, bool), per_minute: u32, now: Instant) -> Option<u64> {
        if per_minute == 0 {
            return None;
        }
        let rate = f64::from(per_minute) / 60.0;
        let most = (f64::from(per_minute) / 2.0).max(1.0);
        if self.0.len() >= Self::MOST && !self.0.contains_key(&who) {
            // Whoever was quiet for a minute has a full bucket again.
            self.0
                .retain(|_, (_, seen)| now.duration_since(*seen) < Duration::from_secs(60));
            if self.0.len() >= Self::MOST {
                self.0.clear();
            }
        }
        let (left, seen) = self.0.entry(who).or_insert((most, now));
        *left = (*left + now.duration_since(*seen).as_secs_f64() * rate).min(most);
        *seen = now;
        if *left >= 1.0 {
            *left -= 1.0;
            return None;
        }
        Some(((1.0 - *left) / rate).ceil() as u64)
    }
}

pub(crate) async fn healthz() -> &'static str {
    "ok\n"
}

/// Whether the catalogue can be read. A closed publication is still ready: the
/// operator has to reach it to open it.
pub(crate) async fn readyz(State(state): State<AppState>) -> Response {
    match ask(&state, |s| Ok(s.serving()?)).await {
        Ok(_) => "ready\n".into_response(),
        Err(_) => (StatusCode::SERVICE_UNAVAILABLE, "not ready\n").into_response(),
    }
}

pub(crate) async fn metrics(State(state): State<AppState>, request: Request) -> Response {
    let settings = state.settings();
    let key = given_key(request.headers()).map(|k| hash_key(&k));
    let by_key = key.is_some() && key == settings.metrics_key;
    if !by_key {
        return Problem::not_found().into_response();
    }
    let sources = match ask(&state, |s| Ok(s.sources()?)).await {
        Ok(sources) => sources,
        Err(problem) => return problem.into_response(),
    };
    let mut out = String::from("# TYPE silene_requests_total counter\n");
    let counters = state
        .0
        .counters
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    for ((route, status), n) in counters {
        let _ = writeln!(
            out,
            "silene_requests_total{{route=\"{route}\",status=\"{status}\"}} {n}"
        );
    }
    let _ = write!(
        out,
        "# TYPE silene_answer_seconds_total counter\nsilene_answer_seconds_total {}\n\
         # TYPE silene_published gauge\nsilene_published {}\n# TYPE silene_records gauge\n",
        state.0.spent.load(Ordering::Relaxed) as f64 / 1e3,
        u8::from(state.published()),
    );
    for (source, records) in sources {
        let _ = writeln!(out, "silene_records{{source=\"{source}\"}} {records}");
    }
    ([(header::CONTENT_TYPE, "text/plain; version=0.0.4")], out).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buckets_refill() {
        let mut b = Buckets::default();
        let who = (Who::Key(1), false);
        let start = Instant::now();
        for _ in 0..30 {
            assert_eq!(b.take(who, 60, start), None);
        }
        assert_eq!(b.take(who, 60, start), Some(1));
        assert_eq!(b.take((Who::Key(2), false), 60, start), None);
        assert_eq!(b.take(who, 60, start + Duration::from_secs(2)), None);
        assert_eq!(b.take(who, 0, start), None);
    }

    #[test]
    fn basic_passwords() {
        assert_eq!(base64("YTpiYw=="), Some(b"a:bc".to_vec()));
        assert_eq!(base64("a b"), None);
    }

    #[test]
    fn hosts() {
        let of = |text: &'static str| {
            let mut h = HeaderMap::new();
            h.insert(header::HOST, HeaderValue::from_static(text));
            host(&Uri::from_static("/x"), &h).map(str::to_owned)
        };
        assert_eq!(of("a.example:80").as_deref(), Some("a.example"));
        assert_eq!(of("[::1]:80").as_deref(), Some("[::1]"));
    }
}
