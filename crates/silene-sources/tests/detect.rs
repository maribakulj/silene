//! Finding what answers at an address. The sites are constructed.

mod common;
use common::{CANARY, Reply, Request, Server, json, ok, quietly, status};
use silene_sources::config::{Credential, Kind, NoSecrets, Secrets};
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
