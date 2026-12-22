use super::*;
use axum::{extract::ConnectInfo, http::Method};
use silene_server::{Access, ApiKey, Network, hash_key};
use std::net::SocketAddr;

const ROUTES: [&str; 9] = [
    "/",
    "/records/musee_expo-2019",
    "/robots.txt",
    "/v1/search",
    "/v1/records/musee_expo-2019",
    "/v1/openapi.json",
    "/v1/docs",
    "/oai?verb=Identify",
    "/nowhere",
];

impl App {
    pub(super) fn set(&self, change: impl FnOnce(&mut Settings)) {
        let mut settings = settings();
        change(&mut settings);
        self.state.set_settings(settings);
    }

    async fn from(&self, peer: &str, path: &str, headers: &[(&str, &str)]) -> Reply {
        let peer: SocketAddr = format!("{peer}:4000").parse().unwrap();
        let mut request = Request::get(path).extension(ConnectInfo(peer));
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        self.send(request.body(Body::empty()).unwrap()).await
    }
}

#[tokio::test]
async fn every_answer_is_protected() {
    let app = App::full();
    let others = ["/healthz", "/readyz", "/metrics", "/assets/style.css"];
    for path in ROUTES.into_iter().chain(others) {
        let reply = app.get(path).await;
        let policy = reply.header("content-security-policy");
        assert!(policy.starts_with("default-src 'none'"), "{path}");
        assert!(!policy.contains("unsafe"), "{path}");
        assert_eq!(reply.header("x-content-type-options"), "nosniff", "{path}");
        assert_eq!(reply.header("referrer-policy"), "no-referrer", "{path}");
        assert_eq!(reply.header("x-frame-options"), "DENY", "{path}");
    }
}

#[tokio::test]
async fn nothing_is_served_before_the_publication() {
    let app = App::full();
    app.state.set_published(false).unwrap();
    for path in ROUTES {
        let reply = app.get(path).await;
        if path == "/robots.txt" {
            assert!(reply.text().ends_with("Disallow: /\n"));
            continue;
        }
        assert_eq!(reply.status, StatusCode::SERVICE_UNAVAILABLE, "{path}");
        assert!(!reply.text().contains("Regards"), "{path}");
        assert_eq!(reply.header("retry-after"), "3600");
    }
    let page = app.get("/").await;
    assert!(page.text().contains("Catalogue momentanément indisponible"));
    assert_eq!(app.get("/healthz").await.status, StatusCode::OK);
    // Another state on the same store remembers it.
    let again = AppState::new(app.store.clone(), settings()).unwrap();
    assert!(!again.published());
    app.state.set_published(true).unwrap();
    assert_eq!(app.get("/").await.status, StatusCode::OK);
}

#[tokio::test]
async fn unknown_hosts_are_refused() {
    let app = App::full();
    app.set(|s| s.hosts = vec!["catalogue.example.org".into(), "[::1]".into()]);
    for (host, status) in [
        ("catalogue.example.org", 200),
        ("CATALOGUE.example.org:7453", 200),
        ("[::1]:7453", 200),
        ("evil.example", 421),
        ("catalogue.example.org.evil.example", 421),
        ("", 421),
    ] {
        for path in ["/", "/v1/search", "/oai?verb=Identify"] {
            let reply = app.with(path, &[("host", host)]).await;
            assert_eq!(reply.status, status, "{host} {path}");
        }
    }
    assert_eq!(app.get("/").await.status, StatusCode::MISDIRECTED_REQUEST);
    assert_eq!(app.get("/healthz").await.status, StatusCode::OK);
}

/// How many requests go through at once, out of twelve.
async fn accepted(app: &App, peer: &str, headers: &[(&str, &str)]) -> usize {
    for n in 0..12 {
        let reply = app.from(peer, "/v1/search", headers).await;
        if reply.status == StatusCode::TOO_MANY_REQUESTS {
            assert!(reply.header("retry-after").parse::<u64>().unwrap() >= 1);
            return n;
        }
    }
    12
}

#[tokio::test]
async fn each_client_has_its_share() {
    let app = App::full();
    // Half a minute's worth at once.
    app.set(|s| {
        s.per_minute = 6;
        s.trusted_proxies = vec![Network::parse("10.0.0.0/8").unwrap()];
        s.keys = vec![ApiKey {
            name: "partner".into(),
            hash: hash_key("a long random key"),
            per_minute: 10,
        }];
    });
    assert_eq!(accepted(&app, "192.0.2.1", &[]).await, 3);
    assert_eq!(accepted(&app, "192.0.2.2", &[]).await, 3);
    // Only a trusted proxy names its clients, and only by the last hop.
    let named = [("x-forwarded-for", "192.0.2.9")];
    assert_eq!(accepted(&app, "192.0.2.1", &named).await, 0);
    assert_eq!(accepted(&app, "10.0.0.1", &named).await, 3);
    let forged = [("x-forwarded-for", "203.0.113.5, 192.0.2.9")];
    assert_eq!(accepted(&app, "10.0.0.1", &forged).await, 0);
    // A key has its own quota, from wherever it comes.
    let key = [("x-api-key", "a long random key")];
    assert_eq!(accepted(&app, "192.0.2.1", &key).await, 5);
    assert_eq!(accepted(&app, "192.0.2.77", &key).await, 0);
    // An IPv6 client owns a whole /64.
    assert_eq!(accepted(&app, "[2001:db8::1]", &[]).await, 3);
    assert_eq!(accepted(&app, "[2001:db8::2]", &[]).await, 0);
}

#[tokio::test]
async fn keys_open_a_reserved_catalogue() {
    let app = App::full();
    app.set(|s| {
        s.access = Access::KeysOnly;
        s.keys = vec![ApiKey {
            name: "partner".into(),
            hash: hash_key("clé-secrète"),
            per_minute: 10_000,
        }];
    });
    for path in ROUTES {
        let refused = app.get(path).await;
        assert_eq!(refused.status, StatusCode::UNAUTHORIZED, "{path}");
        assert!(refused.header("www-authenticate").starts_with("Basic"));
        for value in [
            // "visiteur:clé-secrète"
            "Basic dmlzaXRldXI6Y2zDqS1zZWNyw6h0ZQ==",
            "basic dmlzaXRldXI6Y2zDqS1zZWNyw6h0ZQ",
        ] {
            let reply = app.with(path, &[("authorization", value)]).await;
            assert_ne!(reply.status, StatusCode::UNAUTHORIZED, "{path}");
            assert_eq!(reply.header("cache-control"), "private, no-cache");
        }
        for (name, value) in [
            ("x-api-key", "wrong"),
            ("authorization", "Bearer wrong"),
            ("authorization", "Basic !!!"),
            ("authorization", "Basic"),
        ] {
            let reply = app.with(path, &[(name, value)]).await;
            assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{path} {value}");
        }
    }
    // The page of a refusal needs its style.
    let style = app.get("/assets/style.css").await;
    assert_eq!(style.status, StatusCode::OK);
}

#[tokio::test]
async fn other_sites_may_read_the_api_only() {
    let app = App::full();
    for path in ["/v1/search", "/v1/search?bad=1", "/oai?verb=Identify"] {
        let reply = app.get(path).await;
        assert_eq!(reply.header("access-control-allow-origin"), "*", "{path}");
        assert_eq!(reply.header("access-control-allow-credentials"), "");
    }
    let page = app.get("/").await;
    assert_eq!(page.header("access-control-allow-origin"), "");
    let asked = Request::options("/v1/search").body(Body::empty()).unwrap();
    let reply = app.send(asked).await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    let allowed = reply.header("access-control-allow-headers");
    assert!(allowed.contains("x-api-key"));
}

#[tokio::test]
async fn only_reads() {
    let app = App::full();
    for path in ["/", "/v1/search", "/records/musee_expo-2019"] {
        for method in [Method::POST, Method::PUT, Method::DELETE, Method::PATCH] {
            let request = Request::builder().method(&method).uri(path);
            let reply = app.send(request.body(Body::empty()).unwrap()).await;
            assert_eq!(
                reply.status,
                StatusCode::METHOD_NOT_ALLOWED,
                "{method} {path}"
            );
        }
        let request = Request::head(path).body(Body::empty()).unwrap();
        let reply = app.send(request).await;
        assert!(reply.status == StatusCode::OK && reply.body.is_empty());
    }
    let long = format!("/v1/search?q={}", "a".repeat(9000));
    assert_eq!(app.get(&long).await.status, StatusCode::URI_TOO_LONG);
}

#[tokio::test]
async fn figures_are_for_the_operator() {
    let app = App::full();
    app.set(|s| s.metrics_token = Some(hash_key("figures")));
    app.get("/v1/search?q=un+secret").await;
    app.get("/records/musee_expo-2019").await;
    let far = app.from("192.0.2.1", "/metrics", &[]).await;
    assert_eq!(far.status, StatusCode::NOT_FOUND);
    let bearer = [("authorization", "Bearer figures")];
    let reply = app.from("192.0.2.1", "/metrics", &bearer).await;
    let text = reply.text();
    assert!(
        text.contains("/v1/search") && text.contains("200"),
        "{text}"
    );
    assert!(!text.contains("secret") && !text.contains("expo-2019"));
    // On the machine itself, and not through a proxy that runs on it.
    let own = ("host", "localhost:7453");
    let near = app.from("127.0.0.1", "/metrics", &[own]).await;
    assert_eq!(near.status, StatusCode::OK);
    let proxied = [own, ("x-forwarded-for", "192.0.2.1")];
    let through = app.from("127.0.0.1", "/metrics", &proxied).await;
    assert_eq!(through.status, StatusCode::NOT_FOUND);
}

/// Addresses made of what breaks readers: paths inside identifiers, broken
/// encodings, the grammars behind the search, half a token.
#[tokio::test]
async fn no_address_breaks_silene() {
    const PIECES: [&str; 40] = [
        "ark:/12148/btv1b8449691v",
        "hdl:10.1000/182",
        "musee_expo-2019",
        "musee",
        "_",
        "/",
        "%2F",
        "%252F",
        "..",
        "%2e%2e/",
        "%5C",
        "%00",
        "%FF",
        "%E2%82",
        "%C3%A9",
        "%F0%9F%8F%9B",
        "%E2%80%AE",
        "%20",
        "+",
        "'",
        "%22",
        "%22*",
        "OR%201=1--",
        "NEAR(",
        "*",
        ":",
        "!",
        "!!9999999999!!",
        "-1",
        "99999999999999999999",
        "0",
        "e5",
        ".json",
        ".ead.xml",
        ".ttl",
        "%3Cscript%3E",
        "%26",
        "=",
        "%0D%0A",
        "source.musee",
    ];
    const PLACES: [&str; 22] = [
        "/{}",
        "/records/{}",
        "/records/{}/manifest",
        "/entities/{}",
        "/media/{}/large.jpg",
        "/media/musee_expo-2019/{}",
        "/la/object/{}",
        "/la/{}/x",
        "/v1/{}",
        "/v1/records/{}",
        "/v1/records/{}/parts",
        "/v1/entities/{}",
        "/v1/export/{}",
        "/v1/collections/{}/manifest",
        "/v1/search?q={}",
        "/v1/search?maker={}&sort={}",
        "/v1/search?from={}&page={}",
        "/v1/facets?{}={}",
        "/v1/suggest?q={}",
        "/oai?verb=GetRecord&metadataPrefix={}&identifier={}",
        "/oai?verb=ListRecords&metadataPrefix=oai_dc&set={}&from={}",
        "/oai?verb=ListRecords&resumptionToken={}",
    ];
    let app = App::full();
    let mut seed = 20_261_222_u64;
    let mut below = |most: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % most as u64) as usize
    };
    let mut answered = 0;
    for _ in 0..4_000 {
        let mut path = PLACES[below(PLACES.len())].to_owned();
        while path.contains("{}") {
            let hostile: String = (0..=below(4))
                .map(|_| PIECES[below(PIECES.len())])
                .collect();
            path = path.replacen("{}", &hostile, 1);
        }
        let Ok(request) = Request::get(&path).body(Body::empty()) else {
            continue;
        };
        let reply = app.send(request).await;
        answered += 1;
        assert!(!reply.status.is_server_error(), "{path}: {}", reply.status);
        let kind = reply.header("content-type");
        if reply.status.is_client_error() && path.starts_with("/v1/") {
            assert_eq!(kind, "application/problem+json", "{path}");
        }
        if kind.starts_with("text/html") {
            assert!(!reply.text().contains("<script>"), "{path}");
        }
        if path.starts_with("/oai?") {
            uppsala::parse(reply.text()).unwrap_or_else(|e| panic!("{path}: {e}"));
        }
    }
    assert!(answered > 3_500, "{answered}");
}
