//! A site whose certificate must be refused is never read. The authority and
//! the certificates are made here, for the time of the test.
#![allow(clippy::unwrap_used)]

mod common;
use common::quick;
use rcgen::{
    BasicConstraints, CertificateParams, CertifiedIssuer, DnType, ExtendedKeyUsagePurpose, IsCa,
    KeyPair, KeyUsagePurpose, date_time_ymd,
};
use rustls::pki_types::PrivatePkcs8KeyDer;
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use silene_model::{Domain, Point};
use silene_policy::Policy;
use silene_sources::config::{Connection, Kind, NoSecrets, Source};
use silene_sources::detect::{State, detect};
use silene_sources::failure::{Code, Lang};
use silene_sources::http::{Cancel, Network};
use silene_sources::profiles::Access;
use silene_sources::schedule::Schedule;
use silene_sources::sync::{Request, sync};
use silene_store::Store;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

type Authority = CertifiedIssuer<'static, KeyPair>;

fn authority() -> Authority {
    let mut params = CertificateParams::default();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign];
    let name = "Silene test authority";
    params.distinguished_name.push(DnType::CommonName, name);
    CertifiedIssuer::self_signed(params, KeyPair::generate().unwrap()).unwrap()
}

/// An OAI-PMH server for `name`, whose certificate ends in `end`, and how many
/// requests it got.
fn serve(signed_by: &Authority, name: &str, end: i32) -> (String, Arc<AtomicUsize>) {
    let mut params = CertificateParams::new(vec![name.to_owned()]).unwrap();
    params.not_before = date_time_ymd(end - 1, 1, 1);
    params.not_after = date_time_ymd(end, 12, 31);
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let key = KeyPair::generate().unwrap();
    let certificate = params.signed_by(&key, signed_by).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![certificate.der().clone()],
            PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
        )
        .unwrap();
    let config = Arc::new(config);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!(
        "https://localhost:{}/oai",
        listener.local_addr().unwrap().port()
    );
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let tls = ServerConnection::new(config.clone()).unwrap();
            let mut stream = BufReader::new(StreamOwned::new(tls, stream));
            let mut line = String::new();
            if stream.read_line(&mut line).is_err() || line.is_empty() {
                continue;
            }
            count.fetch_add(1, Ordering::SeqCst);
            let answer = answer(line.split("verb=").nth(1).unwrap_or_default());
            while line.trim() != "" {
                line.clear();
                stream.read_line(&mut line).unwrap();
            }
            let _ = stream.get_mut().write_all(answer.as_bytes());
        }
    });
    (address, asked)
}

fn answer(verb: &str) -> String {
    const DC: &str = "http://www.openarchives.org/OAI/2.0/oai_dc/";
    let body = match verb.split(['&', ' ']).next() {
        Some("ListMetadataFormats") => format!(
            "<ListMetadataFormats><metadataFormat><metadataPrefix>oai_dc</metadataPrefix>\
             <metadataNamespace>{DC}</metadataNamespace></metadataFormat></ListMetadataFormats>"
        ),
        Some("ListRecords") => format!(
            "<ListRecords><record><header><identifier>oai:t:1</identifier></header><metadata>\
             <dc xmlns=\"{DC}\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\
             <dc:title>Vase</dc:title></dc></metadata></record></ListRecords>"
        ),
        Some("ListSets") => "<error code=\"noSetHierarchy\"/>".to_owned(),
        _ => "<Identify><repositoryName>T</repositoryName></Identify>".to_owned(),
    };
    let body = format!("<OAI-PMH>{body}</OAI-PMH>");
    let head = "HTTP/1.1 200 OK\r\ncontent-type: text/xml\r\nconnection: close";
    format!("{head}\r\ncontent-length: {}\r\n\r\n{body}", body.len())
}

/// Finds the source, then reads it: how each ends, and the records kept.
fn try_it(address: &str, network: &Network, folder: &Path) -> (State, Result<u64, Code>, String) {
    let access = Access {
        network,
        secrets: &NoSecrets,
        cancel: &Cancel::default(),
        today: Point::parse_iso("2026-12-22"),
        folders: None,
        own: None,
    };
    let found = detect(address, false, &access);
    let details: Vec<&str> = found.failures.iter().map(|f| f.detail.as_str()).collect();
    let source = Source {
        key: "s".to_owned(),
        name: "S".to_owned(),
        domain: Domain::Library,
        connection: Connection::new(Kind::OaiPmh, address),
        mapping: None,
        policy: Policy {
            unknown_visibility_is_public: true,
            ..Policy::proposed(Domain::Library)
        },
        schedule: Schedule::default(),
    };
    let store = Store::open(folder.join("silene.db")).unwrap();
    let read = sync(&store, &source, &access, Request::default(), &mut |_| ());
    let read = read.map(|r| r.records).map_err(|f| f.code);
    (found.state, read, details.join("\n"))
}

#[test]
fn a_site_whose_certificate_is_refused_is_never_read() {
    let ours = authority();
    let folder = std::env::temp_dir().join(format!("silene-ca-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("authority.pem");
    std::fs::write(&file, ours.pem()).unwrap();
    let trusting = Network {
        ca_file: Some(file),
        timeout_s: 10,
        answer_s: 10,
        ..quick()
    };
    let system = Network {
        ca_file: None,
        ..trusting.clone()
    };
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs() / 31_556_952;
    let next = 1971 + i32::try_from(now).unwrap();
    for (why, name, end, network) in [
        ("expired", "localhost", 2020, &trusting),
        (
            "not valid for name",
            "catalogue.example.org",
            next,
            &trusting,
        ),
        ("unknownissuer", "localhost", next, &system),
    ] {
        let (address, asked) = serve(&ours, name, end);
        let (found, read, detail) = try_it(&address, network, &folder);
        assert_eq!(found, State::Nothing(Code::TlsInvalid), "{why}: {detail}");
        assert_eq!(read, Err(Code::TlsInvalid), "{why}");
        // The words of the other systems are their own.
        if cfg!(target_os = "linux") {
            assert!(detail.to_lowercase().contains(why), "{why}: {detail}");
        }
        assert_eq!(asked.load(Ordering::SeqCst), 0, "{why}: nothing was asked");
    }
    for (lang, words) in [(Lang::Fr, "informatique"), (Lang::En, "IT service")] {
        let text = Code::TlsInvalid.text(lang);
        assert!(text.contains(words), "{text}");
    }

    // The authority of the institution, once it is given.
    let (address, asked) = serve(&ours, "localhost", next);
    let (found, read, detail) = try_it(&address, &trusting, &folder);
    assert_eq!((found, read), (State::Ready, Ok(1)), "{detail}");
    assert!(asked.load(Ordering::SeqCst) > 0);
    std::fs::remove_dir_all(&folder).unwrap();
}
