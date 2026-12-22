//! Finding what answers at an address. The sites are constructed.

mod common;
use common::{CANARY, Reply, Request, Server, json, ok, quietly, status};
use silene_sources::config::{Connection, Credential, Kind, NoSecrets, Secrets};
use silene_sources::detect::{Detection, Public, State, detect, examine};
use silene_sources::failure::{Code, Lang};
use silene_sources::software::Account;

const DC: &str = "http://www.openarchives.org/OAI/2.0/oai_dc/";

fn look(server: &Server, path: &str) -> Detection {
    let typed = format!("{}{path}", server.address);
    let found = quietly(&NoSecrets, |access| detect(&typed, false, access));
    assert!(server.requests().len() <= 40, "{}", server.requests().len());
    found
}

fn page(body: &str) -> Reply {
    ok("text/html", format!("<!DOCTYPE html><html>{body}</html>"))
}

fn oai(r: &Request, title: &str) -> Reply {
    let body = match r.param("verb").unwrap_or_default().as_str() {
        "Identify" => "<Identify><repositoryName>Bibliothèque de Test</repositoryName><protocolVersion>2.0</protocolVersion><granularity>YYYY-MM-DD</granularity><deletedRecord>no</deletedRecord></Identify>".to_owned(),
        "ListMetadataFormats" => format!("<ListMetadataFormats><metadataFormat><metadataPrefix>oai_dc</metadataPrefix><metadataNamespace>{DC}</metadataNamespace></metadataFormat></ListMetadataFormats>"),
        "ListSets" => "<ListSets><set><setSpec>a</setSpec><setName>Set A</setName></set></ListSets>".to_owned(),
        _ => format!("<ListRecords><record><header><identifier>oai:t:1</identifier><datestamp>2026-01-01</datestamp></header><metadata><dc xmlns=\"{DC}\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:title>{title}</dc:title></dc></metadata></record></ListRecords>"),
    };
    ok("text/xml", format!("<OAI-PMH>{body}</OAI-PMH>"))
}

/// Many firewalls say nothing at all on port 443, instead of refusing. A proxy
/// stands for one here: a name of this computer is never asked for encryption.
#[test]
fn a_site_whose_encrypted_port_is_silent_is_read_without_encryption() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let network = silene_sources::http::Network {
        proxy: Some(format!("http://{}", listener.local_addr().unwrap())),
        ..common::quick()
    };
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            std::thread::spawn(move || {
                let (mut stream, mut start) = (stream.unwrap(), [0; 1024]);
                let read = stream.read(&mut start).unwrap_or(0);
                if start[..read].starts_with(b"GET") {
                    let page = "<html><title>Catalogue</title></html>";
                    let head = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close";
                    let length = page.len();
                    write!(stream, "{head}\r\nContent-Length: {length}\r\n\r\n{page}").ok();
                } else {
                    std::thread::sleep(std::time::Duration::from_secs(5));
                }
            });
        }
    });
    let found = quietly(&NoSecrets, |access| {
        let access = silene_sources::profiles::Access {
            network: &network,
            ..*access
        };
        detect("catalogue.invalid", false, &access)
    });
    assert_eq!(found.address, "http://catalogue.invalid/", "{found:?}");
}

/// Its mark is in the first of two, and the page says nothing.
#[test]
fn a_software_is_known_by_any_of_its_cookies() {
    let server = Server::start(|r| match r.path() {
        "/" => Reply::Full(
            200,
            vec![
                ("content-type", "text/html".to_owned()),
                ("set-cookie", "pwg_id=1; path=/".to_owned()),
                ("set-cookie", "seen=1; path=/".to_owned()),
            ],
            b"<!DOCTYPE html><html><title>Photographies</title></html>".to_vec(),
        ),
        _ => status(404),
    });
    let found = look(&server, "/");
    assert_eq!(found.software.unwrap().id, "piwigo");
}

#[test]
fn an_unknown_site_with_oai_pmh() {
    let server = Server::start(|r| match r.path() {
        "/" => page("<title>Catalogue</title>"),
        "/oai" => oai(r, "One"),
        _ => status(404),
    });
    let found = look(&server, "/");
    assert_eq!(found.state, State::Ready);
    let connection = found.connection.unwrap();
    assert_eq!(connection.kind, Kind::OaiPmh);
    assert!(connection.address.ends_with("/oai"));
    assert_eq!(
        found.findings.institution.as_deref(),
        Some("Bibliothèque de Test")
    );
    assert_eq!(found.findings.collections[0].label, "Set A");
    // A list says nothing of what the institution hides.
    assert_eq!(found.public, Public::Ask);
}

/// Constructed: as a gateway 8f41773 answered, which has no page of its own.
#[test]
fn a_gateway_without_a_page_is_known_by_its_address() {
    let server = Server::start(|r| match r.path() {
        "/gateway/core/es/doc/_search" => json(serde_json::json!({"timed_out": false,
            "_shards": {"failed": 0}, "hits": {"total": 1, "hits": [
                {"_id": "x", "sort": [1], "_source": {"ecm:name": "abc-1",
                    "collectionobjects_common:titleGroupList": [{"title": "Basket"}]}}]}})),
        _ => status(404),
    });
    for typed in ["/gateway/core", "/cspace/core/login"] {
        let found = look(&server, typed);
        assert_eq!(found.software.unwrap().id, "collectionspace");
        let address = format!("{}/gateway/core", server.address);
        assert_eq!(found.connection.unwrap().address, address);
    }
}

#[test]
fn nothing_costs_a_bounded_number_of_requests() {
    let server = Server::start(|r| match r.path() {
        "/museum/visit/index.php" => page("<title>Welcome</title>"),
        // Answers a page to anything, as many sites do.
        _ => page("<title>Not here</title>"),
    });
    let found = look(&server, "/museum/visit/index.php");
    assert_eq!(found.state, State::Nothing(Code::NothingFound));
    assert!(found.requests <= 24 && found.connection.is_none());
    assert!(
        server
            .requests()
            .iter()
            .all(|r| r.header("authorization").is_none())
    );
}

#[test]
fn a_page_that_asks_for_a_person_is_respected() {
    let server = Server::start(|_| {
        page("<script src=\"/.within.website/x/cmd/anubis/static/js/main.mjs\"></script>")
    });
    let found = look(&server, "/");
    assert_eq!(found.state, State::Nothing(Code::BotProtection));
    assert!(server.requests().len() <= 4);
}

#[test]
fn a_site_that_moved_is_told_and_not_followed() {
    let server = Server::start(|_| {
        let to = "https://catalogue.example.org/".to_owned();
        Reply::Full(302, vec![("location", to)], Vec::new())
    });
    let found = look(&server, "/");
    // The other site is another perimeter, for the person to choose.
    assert!(
        matches!(found.state, State::Nothing(_)),
        "{:?}",
        found.state
    );
    assert!(found.connection.is_none());
    assert_eq!(server.requests().len(), 1);
    let question = found.question(Lang::En).unwrap();
    assert!(question.contains("catalogue.example.org"), "{question}");
}

#[test]
fn an_old_koha_gives_what_it_hides() {
    let assets = |v: &str| {
        page(&format!(
            "<meta name=\"generator\" content=\"Koha\"><link href=\"/opac-tmpl/a_{v}.css\"><script src=\"/opac-tmpl/b_{v}.js\"></script>"
        ))
    };
    let koha = move |version: &'static str| {
        Server::start(move |r| match r.path() {
            "/" | "/cgi-bin/koha/opac-main.pl" => assets(version),
            "/cgi-bin/koha/oai.pl" => oai(r, CANARY),
            "/cgi-bin/koha/opac-detail.pl" => status(404),
            _ => status(404),
        })
    };
    let safe = look(&koha("25.1105000"), "/");
    assert_eq!((safe.state, safe.public), (State::Ready, Public::Yes));
    assert_eq!(safe.connection.unwrap().kind, Kind::Koha);

    let old = look(&koha("24.0502000"), "/");
    assert_eq!(old.state, State::Nothing(Code::UnsafeVersion));
    assert_eq!(old.public, Public::No);
    assert!(old.connection.unwrap().options.check_pages);
}

#[test]
fn an_account_is_asked_for_and_never_guessed() {
    let server = Server::start(|r| match r.path() {
        "/pages/home.php" => page(
            "<title>ResourceSpace</title><script src=\"/js/x.js?css_reload_key=1\"></script><!-- resourcespace -->",
        ),
        _ => status(404),
    });
    let found = look(&server, "/pages/home.php");
    assert_eq!(found.state, State::NeedsAccount(Account::UserAndKey));
    assert_eq!(found.connection.unwrap().kind, Kind::Resourcespace);
}

#[test]
fn a_search_engine_with_several_indexes() {
    let server = Server::start(|r| match r.path() {
        "/" => json(r#"{"cluster_name":"c","version":{"number":"8.15.3"}}"#),
        "/_cat/indices" => json(r#"[{"index":"books","docs.count":"3"},{"index":"photos"}]"#),
        _ => status(404),
    });
    let found = look(&server, "/");
    assert_eq!(found.state, State::Choose);
    let names: Vec<_> = found
        .findings
        .collections
        .iter()
        .map(|c| c.key.as_str())
        .collect();
    assert_eq!(names, ["books", "photos"]);
}

#[test]
fn a_table_on_this_computer() {
    let name = format!("silene-detect-{}.csv", std::process::id());
    let path = std::env::temp_dir().join(name);
    let rows: String = (1..30)
        .map(|n| format!("INV-{n};Vase {n};Grès;1950\n"))
        .collect();
    std::fs::write(&path, format!("Inventaire;Titre;Matière;Date\n{rows}")).unwrap();
    let typed = path.to_str().unwrap();
    let found = quietly(&NoSecrets, |access| detect(typed, false, access));
    std::fs::remove_file(&path).unwrap();
    assert_eq!(found.form, Some("CSV"));
    assert_eq!(found.state, State::Ready);
    assert_eq!(found.findings.rows.len(), 29);
    assert!(found.findings.mapping.unwrap().columns.len() >= 4);
}

struct Password;

impl Secrets for Password {
    fn get(&self, _: &str, _: &str) -> Option<Credential> {
        Some(Credential::Password {
            user: "silene".to_owned(),
            password: CANARY.to_owned(),
        })
    }
}

#[test]
fn a_folder_behind_a_password_asks_for_an_account() {
    let server = Server::start(|r| {
        if r.header("authorization").is_none() {
            let ask = "Basic realm=\"Archives\"".to_owned();
            return Reply::Full(401, vec![("www-authenticate", ask)], Vec::new());
        }
        match r.path() {
            "/echange" => oai(r, "One"),
            "/export.csv" => ok("text/csv", "Cote;Titre\nA1;One\nA2;Two\n"),
            _ => status(404),
        }
    });
    for (path, kind) in [
        ("/echange?verb=Identify", Kind::OaiPmh),
        ("/export.csv", Kind::File),
    ] {
        let found = look(&server, path);
        assert_eq!(found.state, State::NeedsAccount(Account::Password));
        let mut connection = found.connection.unwrap();
        assert_eq!(connection.kind, kind);
        assert!(!connection.address.contains("verb"));
        connection.credential = Some("password".to_owned());
        let findings = quietly(&Password, |access| examine(&connection, None, access));
        let findings = findings.unwrap();
        assert_eq!(findings.mapping.is_some(), kind == Kind::File);
    }
}

#[test]
fn an_export_left_at_an_address() {
    let server = Server::start(|r| match r.path() {
        "/export.csv" => ok("text/csv", "Cote;Titre\nA1;One\nA2;Two\n"),
        _ => status(404),
    });
    let found = look(&server, "/export.csv");
    assert_eq!(found.state, State::Ready);
    assert_eq!(found.connection.unwrap().kind, Kind::File);
}

/// The page is that of DSpace 8.2, 9.2 and 10, cut to its title.
#[test]
fn the_server_of_dspace_beside_its_public_site() {
    let server = Server::start(|r| match r.path() {
        "/server/" => page("<title>The HAL Browser (customized for DSpace)</title>"),
        "/server/oai/request" => oai(r, "One"),
        _ => status(404),
    });
    // Its own interface is closed here: its other one still names it.
    let found = look(&server, "/server/");
    assert_eq!(found.software.unwrap().id, "dspace");
    assert_eq!(found.state, State::Ready);
    assert_eq!(found.connection.unwrap().kind, Kind::OaiPmh);
}

/// Constructed: two formats whose first pages do not read alike.
#[test]
fn the_format_that_reads_most_of_its_page_is_chosen() {
    const MARC: &str = "http://www.loc.gov/MARC21/slim";
    const MODS: &str = "http://www.loc.gov/mods/v3";
    let format_of = |name: &str, ns: &str| {
        format!(
            "<metadataFormat><metadataPrefix>{name}</metadataPrefix>\
             <metadataNamespace>{ns}</metadataNamespace></metadataFormat>"
        )
    };
    let formats = format_of("marc", MARC) + &format_of("mods", MODS);
    let marc = format!(
        "<record xmlns=\"{MARC}\"><leader>00000nam a2200000 a 4500</leader>\
         <controlfield tag=\"001\">1</controlfield><datafield tag=\"245\" ind1=\"0\" ind2=\"0\">\
         <subfield code=\"a\">Title</subfield></datafield></record>"
    );
    let mods = format!("<mods xmlns=\"{MODS}\"><titleInfo><title>Title</title></titleInfo></mods>");
    // The format chosen, and whether MODS was asked, from which records of
    // each first page can be read.
    let chosen = |in_marc: &'static [bool], in_mods: &'static [bool]| {
        let (formats, marc, mods) = (formats.clone(), marc.clone(), mods.clone());
        let server = Server::start(move |r| {
            let list = |reads: &[bool], good: &str| {
                let records = reads.iter().enumerate().map(|(n, reads)| {
                    let metadata = if *reads { good } else { "<x xmlns=\"urn:x\"/>" };
                    format!(
                        "<record><header><identifier>oai:t:{n}</identifier>\
                         <datestamp>2026-01-01</datestamp></header>\
                         <metadata>{metadata}</metadata></record>"
                    )
                });
                let records: String = records.collect();
                format!("<ListRecords>{records}<resumptionToken>x</resumptionToken></ListRecords>")
            };
            let format = r.param("metadataPrefix");
            let body = match (r.param("verb").as_deref(), format.as_deref()) {
                (Some("Identify"), _) => "<Identify/>".to_owned(),
                (Some("ListMetadataFormats"), _) => {
                    format!("<ListMetadataFormats>{formats}</ListMetadataFormats>")
                }
                (Some("ListRecords"), Some("marc")) => list(in_marc, &marc),
                (Some("ListRecords"), Some("mods")) => list(in_mods, &mods),
                _ => "<error code=\"noSetHierarchy\"/>".to_owned(),
            };
            ok("text/xml", format!("<OAI-PMH>{body}</OAI-PMH>"))
        });
        let connection = Connection::new(Kind::OaiPmh, format!("{}/oai", server.address));
        let found = quietly(&NoSecrets, |access| examine(&connection, None, access)).unwrap();
        let mut asked = server.requests().into_iter();
        let mods = asked.any(|r| r.param("metadataPrefix").as_deref() == Some("mods"));
        (found.format, mods)
    };
    let mods = || Some("mods".to_owned());
    let all: &[bool] = &[true, true, true];
    let some: &[bool] = &[true, false, true];
    assert_eq!(chosen(all, all), (None, false));
    assert_eq!(chosen(some, all), (mods(), true));
    assert_eq!(chosen(some, some), (None, true), "the richer one");
    assert_eq!(chosen(some, &[false, false, true]), (None, true));
    // Its page is shorter, and all of it reads.
    assert_eq!(chosen(some, &[true]), (mods(), true));
}
