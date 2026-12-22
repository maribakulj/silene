//! A web server for tests: recorded answers, or ill-behaved ones.
#![allow(dead_code, clippy::unwrap_used)]

use silene_formats::mapping::Mapping;
use silene_model::{Domain, Point, SourceRecord};
use silene_policy::{Context, Policy};
use silene_sources::config::{Connection, Secrets};
use silene_sources::connector::{Item, Start};
use silene_sources::failure::Failure;
use silene_sources::guard::{Perimeter, parse_address};
use silene_sources::http::{Cancel, Client, Network};
use silene_sources::profiles::{Access, open};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use url::Url;

#[derive(Debug, Clone)]
pub struct Request {
    pub method: String,
    /// Path and query, as sent.
    pub target: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        let found = self.headers.iter().find(|(k, _)| k == name);
        found.map(|(_, v)| v.as_str())
    }

    pub fn param(&self, name: &str) -> Option<String> {
        let url = Url::parse(&format!("http://x{}", self.target)).ok()?;
        let found = url.query_pairs().find(|(k, _)| k == name);
        found.map(|(_, v)| v.into_owned())
    }

    pub fn path(&self) -> &str {
        self.target.split('?').next().unwrap_or_default()
    }
}

pub enum Reply {
    /// Status, headers, body.
    Full(u16, Vec<(&'static str, String)>, Vec<u8>),
    /// The test writes to the connection itself.
    Raw(Box<dyn FnOnce(&mut TcpStream) + Send>),
}

pub fn ok(kind: &str, body: impl Into<Vec<u8>>) -> Reply {
    Reply::Full(200, vec![("content-type", kind.to_owned())], body.into())
}

pub fn status(code: u16) -> Reply {
    Reply::Full(code, Vec::new(), Vec::new())
}

pub struct Server {
    pub address: String,
    pub seen: Arc<Mutex<Vec<Request>>>,
}

impl Server {
    pub fn start(answer: impl Fn(&Request) -> Reply + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let seen: Arc<Mutex<Vec<Request>>> = Arc::default();
        let (log, answer) = (seen.clone(), Arc::new(answer));
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (log, answer) = (log.clone(), answer.clone());
                std::thread::spawn(move || serve(stream, &log, &*answer));
            }
        });
        Self { address, seen }
    }

    pub fn url(&self, path: &str) -> Url {
        Url::parse(&format!("{}{path}", self.address)).unwrap()
    }

    pub fn client(&self) -> Client {
        client(&self.address, &quick())
    }

    pub fn requests(&self) -> Vec<Request> {
        self.seen.lock().unwrap().clone()
    }
}

/// No politeness and short waits: the server is ours.
pub fn quick() -> Network {
    Network {
        pace_ms: 0,
        backoff_ms: 1,
        retries: 2,
        timeout_s: 1,
        answer_s: 2,
        max_answer_bytes: 1024 * 1024,
        ..Network::default()
    }
}

pub fn client(address: &str, network: &Network) -> Client {
    let perimeter = Perimeter::new(&parse_address(address).unwrap(), false);
    Client::new(perimeter, network, &Cancel::default()).unwrap()
}

fn serve(mut stream: TcpStream, log: &Mutex<Vec<Request>>, answer: &dyn Fn(&Request) -> Reply) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    let mut words = line.split_whitespace();
    let (method, target) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
    let (method, target) = (method.to_owned(), target.to_owned());
    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap_or(0);
        let Some((name, value)) = line.trim().split_once(':') else {
            break;
        };
        headers.push((name.to_lowercase(), value.trim().to_owned()));
    }
    let mut request = Request {
        method,
        target,
        headers,
        body: String::new(),
    };
    let length = request
        .header("content-length")
        .and_then(|l| l.parse().ok());
    let mut body = vec![0; length.unwrap_or(0)];
    let _ = reader.read_exact(&mut body);
    request.body = String::from_utf8_lossy(&body).into_owned();
    log.lock().unwrap().push(request.clone());
    match answer(&request) {
        Reply::Raw(write) => write(&mut stream),
        Reply::Full(code, headers, body) => {
            let mut head = format!("HTTP/1.1 {code} X\r\nconnection: close\r\n");
            for (name, value) in headers {
                head += &format!("{name}: {value}\r\n");
            }
            head += &format!("content-length: {}\r\n\r\n", body.len());
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        }
    }
}

pub const CANARY: &str = "CANARY-7731";

pub fn json(body: impl std::fmt::Display) -> Reply {
    ok("application/json", body.to_string())
}

pub fn quietly<T>(secrets: &dyn Secrets, act: impl FnOnce(&Access<'_>) -> T) -> T {
    act(&Access {
        network: &quick(),
        secrets,
        cancel: &Cancel::default(),
        today: None,
        folders: None,
    })
}

/// What a connection gives, and the cursor of the next reading.
pub fn read(
    connection: &Connection,
    mapping: Option<&Mapping>,
    secrets: &dyn Secrets,
) -> Result<(Vec<SourceRecord>, Option<String>), Failure> {
    quietly(secrets, |access| {
        let mut records = Vec::new();
        let source = open(connection, mapping, access)?;
        let cursor = source.read(&Start::default(), &mut |item| {
            match item {
                Item::Record(record) => records.push(*record),
                Item::Failed { reason, .. } => panic!("{reason}"),
                _ => {}
            }
            Ok(())
        })?;
        Ok((records, cursor))
    })
}

/// The public records, as JSON, under the usual rules of a trade.
pub fn published(records: Vec<SourceRecord>, domain: Domain) -> Vec<String> {
    let mut policy = Policy::proposed(domain);
    policy.unknown_visibility_is_public = true;
    let context = Context {
        today: Point::parse_iso("2026-12-22").unwrap(),
    };
    let records = records.into_iter();
    records
        .filter_map(|r| policy.apply(r, &context).published())
        .map(|r| serde_json::to_string(&r).unwrap())
        .collect()
}
