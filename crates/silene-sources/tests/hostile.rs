//! Servers that do harm, on purpose or not.

mod common;
use common::{Reply, Request as Asked, Server, client, ok, only_reads, quick, quietly, status};
use silene_sources::config::{Kind, NoSecrets};
use silene_sources::connector::{Item, Start};
use silene_sources::detect::detect;
use silene_sources::failure::{Code, Failure};
use silene_sources::http::Network;
use silene_sources::json::{Api, PageStyle, Size};
use silene_sources::oai::Oai;
use std::collections::HashSet;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

fn code<T>(result: Result<T, Failure>) -> Code {
    result.err().expect("a failure").code
}

#[test]
fn a_redirection_never_leads_inside() {
    let other = Server::start(|_| ok("text/plain", "private"));
    let port = other.address.rsplit(':').next().unwrap().to_owned();
    for (to, expected) in [
        (
            "http://169.254.169.254/latest/meta-data/".to_owned(),
            Code::ForbiddenAddress,
        ),
        (
            "http://[::ffff:169.254.169.254]/".to_owned(),
            Code::ForbiddenAddress,
        ),
        (
            "http://metadata.google.internal/".to_owned(),
            Code::ForbiddenAddress,
        ),
        // This machine, by another name than the operator's.
        (format!("http://localhost:{port}/"), Code::InternalAddress),
        (format!("http://127.0.0.2:{port}/"), Code::InternalAddress),
        ("file:///etc/passwd".to_owned(), Code::InvalidAddress),
    ] {
        let server =
            Server::start(move |_| Reply::Full(302, vec![("location", to.clone())], Vec::new()));
        assert_eq!(code(server.client().get(&server.url("/"))), expected);
    }
    assert!(other.requests().is_empty(), "the inside was asked");
}

#[test]
fn redirections_end() {
    let server = Server::start(|_| Reply::Full(302, vec![("location", "/again".into())], vec![]));
    assert_eq!(code(server.client().get(&server.url("/"))), Code::Moved);
    assert!(server.requests().len() < 10);
}

#[test]
fn credentials_stay_with_their_origin() {
    let other = Server::start(|_| ok("application/json", "[]"));
    let to = other.address.clone();
    let server = Server::start(move |r| match r.path() {
        "/away" => Reply::Full(302, vec![("location", to.clone())], vec![]),
        _ => ok("application/json", "[]"),
    });
    let ours = server.url("/");
    let client = server
        .client()
        .with_basic(&ours, "reader", "s3cret")
        .unwrap();
    client.get(&ours).unwrap();
    client.get(&server.url("/away")).unwrap();
    assert!(server.requests()[0].header("authorization").is_some());
    assert_eq!(other.requests()[0].header("authorization"), None);

    // Nor in clear over the network.
    let far = "http://catalogue.example.org".parse().unwrap();
    let refused = client_for("http://catalogue.example.org").with_basic(&far, "a", "b");
    assert_eq!(code(refused.map(|_| ())), Code::InsecureCredentials);
}

fn client_for(address: &str) -> silene_sources::http::Client {
    client(address, &quick())
}

#[test]
fn answers_are_bounded() {
    let huge = Server::start(|_| {
        Reply::Raw(Box::new(|s| {
            let _ = s.write_all(b"HTTP/1.1 200 X\r\nconnection: close\r\n\r\n");
            while s.write_all(&[b'a'; 65536]).is_ok() {}
        }))
    });
    assert_eq!(code(huge.client().get(&huge.url("/"))), Code::TooLarge);

    // 100 MB of zeros in 100 kB.
    let bomb = include_bytes!("fixtures/zeros.gz");
    assert!(bomb.len() < 200_000);
    let server = Server::start(|_| {
        Reply::Full(
            200,
            vec![("content-encoding", "gzip".into())],
            bomb.to_vec(),
        )
    });
    assert_eq!(code(server.client().get(&server.url("/"))), Code::TooLarge);
}

#[test]
fn slow_servers_do_not_hold_silene() {
    let mute = Server::start(|_| {
        Reply::Raw(Box::new(|s| {
            let _ = s.read(&mut [0; 1]);
            std::thread::sleep(Duration::from_secs(20));
        }))
    });
    let once = Network {
        retries: 0,
        ..quick()
    };
    let began = Instant::now();
    assert_eq!(
        code(client(&mute.address, &once).get(&mute.url("/"))),
        Code::Timeout
    );

    // One byte at a time: never silent, never done.
    let drip = Server::start(|_| {
        Reply::Raw(Box::new(|s| {
            let _ = s.write_all(b"HTTP/1.1 200 X\r\n\r\n");
            while s.write_all(b" ").is_ok() {
                std::thread::sleep(Duration::from_millis(50));
            }
        }))
    });
    assert_eq!(
        code(client(&drip.address, &once).get(&drip.url("/"))),
        Code::Timeout
    );
    assert!(began.elapsed() < Duration::from_secs(8));
}

#[test]
fn retries_wait_as_asked_and_give_up() {
    let count = AtomicUsize::new(0);
    let server = Server::start(move |_| match count.fetch_add(1, Ordering::SeqCst) {
        0 => Reply::Full(503, vec![("retry-after", "1".into())], vec![]),
        1 => status(502),
        _ => ok("text/plain", "ready"),
    });
    let began = Instant::now();
    assert_eq!(
        server.client().get(&server.url("/")).unwrap().body,
        b"ready"
    );
    assert!(began.elapsed() >= Duration::from_secs(1));

    let busy = Server::start(|_| Reply::Full(429, vec![("retry-after", "86400".into())], vec![]));
    assert_eq!(code(busy.client().get(&busy.url("/"))), Code::RateLimited);
    assert_eq!(busy.requests().len(), 1, "a day is not waited for");
    let down = Server::start(|_| status(503));
    assert_eq!(code(down.client().get(&down.url("/"))), Code::ServerError);
    assert_eq!(down.requests().len(), 3);
}

#[test]
fn one_host_is_asked_at_a_polite_pace() {
    let server = Server::start(|_| ok("text/plain", "x"));
    let polite = Network {
        pace_ms: 100,
        ..quick()
    };
    let client = client(&server.address, &polite);
    let began = Instant::now();
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| client.get(&server.url("/")).unwrap());
        }
    });
    assert!(began.elapsed() >= Duration::from_millis(300));
}

#[test]
fn what_is_not_the_protocol_is_said_plainly() {
    let challenge = "<!doctype html><html><script src=\"/cdn-cgi/challenge-platform/h/g/orchestrate/chl_page/v1\"></script></html>";
    for (reply, expected) in [
        (
            "<!DOCTYPE html><html><body>Catalogue</body></html>",
            Code::NotUnderstood,
        ),
        (challenge, Code::BotProtection),
        ("{\"a\": 1}", Code::NotUnderstood),
        ("", Code::NotUnderstood),
        ("<OAI-PMH><Identify>", Code::NotUnderstood),
        (
            "<!DOCTYPE x [<!ENTITY a \"b\">]><OAI-PMH/>",
            Code::NotUnderstood,
        ),
    ] {
        let server = Server::start(move |_| ok("text/xml", reply));
        let client = server.client();
        let oai = Oai {
            client: &client,
            base: server.url("/oai"),
            overlap: 300,
        };
        assert_eq!(code(oai.identify()), expected, "{reply}");
    }
}

fn page(ids: &[String], token: &str) -> Reply {
    let records: String = ids
        .iter()
        .map(|id| {
            format!("<record><header><identifier>{id}</identifier></header><metadata><a/></metadata></record>")
        })
        .collect();
    ok(
        "text/xml",
        format!(
            "<OAI-PMH><responseDate>2026-12-22T00:00:00Z</responseDate><ListRecords>{records}\
             <resumptionToken>{token}</resumptionToken></ListRecords></OAI-PMH>"
        ),
    )
}

fn harvest(server: &Server) -> (usize, Result<(), Failure>) {
    let client = server.client();
    let oai = Oai {
        client: &client,
        base: server.url("/oai"),
        overlap: 300,
    };
    let mut read = 0;
    let result = oai.harvest(
        "x",
        None,
        &Start::default(),
        |h| Ok(vec![Item::Gone(h.id.clone())]),
        &mut |item| {
            read += usize::from(matches!(item, Item::Gone(_)));
            Ok(())
        },
    );
    (read, result.map(|_| ()))
}

#[test]
fn endless_lists_are_noticed() {
    // The same token again.
    let same = Server::start(|_| page(&["a".into()], "t"));
    assert_eq!(code(harvest(&same).1), Code::EndlessPaging);
    // Another token each time, for the same page.
    let n = AtomicUsize::new(0);
    let fresh = Server::start(move |_| {
        page(
            &["a".into(), "b".into()],
            &n.fetch_add(1, Ordering::SeqCst).to_string(),
        )
    });
    assert_eq!(code(harvest(&fresh).1), Code::EndlessPaging);
    // Another token each time, for nothing.
    let n = AtomicUsize::new(0);
    let empty = Server::start(move |_| page(&[], &n.fetch_add(1, Ordering::SeqCst).to_string()));
    assert_eq!(code(harvest(&empty).1), Code::EndlessPaging);
    assert!(empty.requests().len() < 500);

    // An interface that ignores its page number.
    let stuck = Server::start(|_| ok("application/json", "[{\"id\":1},{\"id\":2}]"));
    let api = Api {
        id: "id".into(),
        paging: PageStyle::Page {
            param: "page".into(),
            first: 1,
            size: None,
        },
        ..Api::default()
    };
    let read = api.read(
        &stuck.client(),
        &stuck.url("/items"),
        &Start::default(),
        |_| Ok(vec![]),
        &mut |_| Ok(()),
    );
    assert_eq!(code(read), Code::EndlessPaging);
}

#[test]
fn a_list_goes_on_after_an_expired_token() {
    let expired = AtomicUsize::new(0);
    let server = Server::start(move |r| match r.param("resumptionToken").as_deref() {
        None => page(&["a".into()], "2"),
        Some("2") if expired.fetch_add(1, Ordering::SeqCst) == 0 => ok(
            "text/xml",
            "<OAI-PMH><error code=\"badResumptionToken\">expired</error></OAI-PMH>",
        ),
        Some(_) => page(&["b".into()], ""),
    });
    let (read, result) = harvest(&server);
    result.unwrap();
    assert_eq!(read, 3, "a, then a and b again");
}

#[test]
fn a_server_that_gives_shorter_pages_than_asked_is_read_to_its_end() {
    let page = |url: &Asked| {
        let n: usize = url.param("page").unwrap().parse().unwrap();
        let rows: Vec<String> = (n * 10..25.min(n * 10 + 10))
            .map(|i| format!("{{\"id\":{i}}}"))
            .collect();
        ok("application/json", format!("[{}]", rows.join(",")))
    };
    // One that ends well, one that refuses the page after the last, and one
    // that has a single page whatever it is asked.
    let capped = Server::start(move |r| page(r));
    let strict = Server::start(move |r| match r.param("page").as_deref() {
        Some("0" | "1") => page(r),
        _ => status(400),
    });
    let single = Server::start(|_| ok("application/json", "[{\"id\":1},{\"id\":2}]"));
    let api = Api {
        id: "id".into(),
        paging: PageStyle::Page {
            param: "page".into(),
            first: 0,
            size: Size::new("size", 500),
        },
        ..Api::default()
    };
    for (server, expected) in [(capped, 25), (strict, 20), (single, 2)] {
        let mut read = 0;
        api.read(
            &server.client(),
            &server.url("/items"),
            &Start::default(),
            |_| Ok(vec![Item::Gone("x".into())]),
            &mut |item| {
                read += usize::from(matches!(item, Item::Gone(_)));
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(read, expected);
    }
}

#[test]
fn a_site_that_answers_the_same_everywhere_is_left_soon() {
    let named =
        "<Identify><repositoryName>A</repositoryName><baseURL>http://x/</baseURL></Identify>";
    let formats = "<ListMetadataFormats><metadataFormat><metadataPrefix>oai_dc</metadataPrefix>\
        <metadataNamespace>http://www.openarchives.org/OAI/2.0/oai_dc/</metadataNamespace>\
        </metadataFormat></ListMetadataFormats>";
    for held in [named.to_owned(), format!("{named}{formats}<ListRecords/>")] {
        let page = format!("<OAI-PMH>{held}</OAI-PMH>");
        let server = Server::start(move |_| ok("text/xml", page.clone()));
        let found = quietly(&NoSecrets, |access| {
            detect(&format!("{}/catalogue/", server.address), false, access)
        });
        assert!(found.connection.is_none() && !found.failures.is_empty());
        let requests = server.requests();
        let read = requests
            .iter()
            .filter(|r| r.target.ends_with("verb=ListMetadataFormats"))
            .map(|r| &r.target);
        // The address typed, then three others.
        assert_eq!(read.collect::<HashSet<_>>().len(), 4);
        // Reading at every address that answers takes 46 and 102.
        assert!(requests.len() < 40, "{} requests", requests.len());
    }
}

/// Every test server refuses these when it stops.
#[test]
fn a_request_that_writes_is_told_from_one_that_reads() {
    let ask = |kind, method: &str, target: &str, body: &str| {
        let request = Asked {
            method: method.to_owned(),
            target: target.to_owned(),
            headers: Vec::new(),
            body: body.to_owned(),
        };
        only_reads(kind, &request)
    };
    for kind in [None, Some(Kind::Elasticsearch), Some(Kind::Solr)] {
        for method in ["PUT", "DELETE", "PATCH", "MOVE"] {
            assert!(!ask(kind, method, "/books/_search", ""), "{method}");
        }
        assert!(!ask(kind, "POST", "/books/_delete_by_query", "{}"));
        assert!(!ask(kind, "POST", "/solr/books/update", "<delete/>"));
        assert!(ask(kind, "GET", "/api/items?page=2", ""));
    }
    let of = |kind, target: &str| ask(Some(kind), "GET", target, "");
    assert!(of(Kind::Piwigo, "/ws.php?method=pwg.images.getInfo"));
    assert!(!of(Kind::Piwigo, "/ws.php?method=pwg.images.delete"));
    assert!(of(Kind::Resourcespace, "/api/?function=get_resource_data"));
    assert!(!of(Kind::Resourcespace, "/api/?function=delete_resource"));
    let graph = |body| {
        ask(
            Some(Kind::Collectiveaccess),
            "POST",
            "/service/Search",
            body,
        )
    };
    assert!(graph(r#"{"query":"query { search }"}"#));
    assert!(!graph(r#"{"query":"mutation { edit }"}"#));
    // A search of one software is not one of another.
    assert!(!ask(Some(Kind::Koha), "POST", "/books/_search", "{}"));
}
