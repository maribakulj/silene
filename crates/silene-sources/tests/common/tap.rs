//! Stands between Silene and a real software, and keeps every request.
#![allow(clippy::unwrap_used)]

use crate::common::Request;
use silene_sources::config::Kind;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use url::Url;

/// The software answers at the first, and Silene only knows the second, at a
/// port of its own: a container takes its port on both.
const THEIRS: &str = "127.0.0.1";
const OURS: &str = "127.0.0.2";

pub struct Tap {
    /// What to give Silene instead of the software's own address.
    pub url: String,
    seen: Arc<Mutex<Vec<Request>>>,
}

impl Tap {
    pub fn on(url: &str) -> Self {
        let port = Url::parse(url).unwrap().port().unwrap();
        let theirs = format!("{THEIRS}:{port}");
        assert!(url.contains(&theirs), "{url}");
        // Of the same length, so that one replaces the other in what they say.
        let end = if port < 10_000 { 9_999 } else { u16::MAX };
        let mut free = (port + 1..=end).filter_map(|p| TcpListener::bind((OURS, p)).ok());
        let listener = free.next().unwrap();
        let ours = listener.local_addr().unwrap().to_string();
        let names = Arc::new((theirs, ours));
        let known = url.replace(&names.0, &names.1);
        let seen: Arc<Mutex<Vec<Request>>> = Arc::default();
        let log = seen.clone();
        std::thread::spawn(move || {
            for client in listener.incoming().flatten() {
                let (log, names) = (log.clone(), names.clone());
                std::thread::spawn(move || {
                    let server = TcpStream::connect((THEIRS, port)).unwrap();
                    let back = (server.try_clone().unwrap(), client.try_clone().unwrap());
                    let told = names.clone();
                    std::thread::spawn(move || answers(back.0, back.1, &told.0, &told.1));
                    let _ = requests(client, &server, &log, &names.1, &names.0);
                    let _ = server.shutdown(std::net::Shutdown::Write);
                });
            }
        });
        Self { url: known, seen }
    }

    /// Not one request could change the software, whatever its account may do.
    pub fn only_read(&self, kind: Kind) {
        let seen = self.seen.lock().unwrap();
        assert!(!seen.is_empty());
        for request in seen.iter() {
            assert!(only_reads(kind, request), "{request:?}");
        }
        println!("{} requests, none writes", seen.len());
    }
}

fn requests(
    client: TcpStream,
    mut server: &TcpStream,
    log: &Mutex<Vec<Request>>,
    ours: &str,
    theirs: &str,
) -> std::io::Result<()> {
    let mut reader = BufReader::new(client);
    loop {
        let (mut head, mut length) = (String::new(), 0);
        let mut headers = Vec::new();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line)? == 0 {
                return Ok(());
            }
            if let Some((name, value)) = line.split_once(": ").filter(|_| !head.is_empty()) {
                let (name, value) = (name.to_lowercase(), value.trim().to_owned());
                assert_ne!(name, "transfer-encoding");
                // Addresses are replaced in plain text only.
                if name == "accept-encoding" {
                    continue;
                }
                if name == "content-length" {
                    length = value.parse().unwrap();
                }
                headers.push((name, value));
            }
            head += &line;
            if line.trim().is_empty() {
                break;
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body)?;
        let mut words = head.split_whitespace().map(str::to_owned);
        log.lock().unwrap().push(Request {
            method: words.next().unwrap(),
            target: words.next().unwrap(),
            headers,
            body: String::from_utf8_lossy(&body).into_owned(),
        });
        let mut bytes = head.into_bytes();
        bytes.extend(body);
        replace(&mut bytes, ours, theirs);
        server.write_all(&bytes)?;
    }
}

fn answers(mut server: TcpStream, mut client: TcpStream, theirs: &str, ours: &str) {
    let mut held = Vec::new();
    let mut buffer = vec![0; 64 * 1024];
    while let Ok(n @ 1..) = server.read(&mut buffer) {
        held.extend(&buffer[..n]);
        replace(&mut held, theirs, ours);
        // An address may be cut in two.
        let begun = |n: &usize| held.ends_with(&theirs.as_bytes()[..*n]);
        let cut = (1..theirs.len()).rev().find(begun).unwrap_or(0);
        let rest = held.split_off(held.len() - cut);
        if client.write_all(&held).is_err() {
            return;
        }
        held = rest;
    }
    let _ = client.write_all(&held);
    let _ = client.shutdown(std::net::Shutdown::Write);
}

fn replace(bytes: &mut [u8], from: &str, to: &str) {
    for at in 0..(bytes.len() + 1).saturating_sub(from.len()) {
        if bytes[at..].starts_with(from.as_bytes()) {
            bytes[at..at + to.len()].copy_from_slice(to.as_bytes());
        }
    }
}

/// What the software's own documentation says only reads.
fn only_reads(kind: Kind, r: &Request) -> bool {
    let path = r.path();
    let last = path.rsplit('/').next().unwrap_or_default();
    match r.method.as_str() {
        // These two do everything by GET: what is done is in its name.
        "GET" => match kind {
            Kind::Piwigo => r.param("method").is_none_or(|m| m.contains(".get")),
            Kind::Resourcespace => {
                let called = r.param("function");
                called.is_none_or(|f| f.starts_with("get_") || f == "search_get_previews")
            }
            _ => true,
        },
        "POST" => match kind {
            Kind::Elasticsearch | Kind::Opensearch => {
                path.ends_with("/_search") || path == "/_search/scroll"
            }
            Kind::Collectionspace => path.ends_with("/es/_search"),
            Kind::Solr => path.ends_with("/select"),
            // GraphQL: a query may not write, a mutation does.
            Kind::Collectiveaccess => {
                matches!(last, "Auth" | "Search") && r.body.contains("\"query\":\"query ")
            }
            _ => false,
        },
        _ => false,
    }
}
