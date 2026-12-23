//! Requests that arrive five a second, whether or not the ones before are
//! answered, as visitors do.

use crate::{
    Outcome,
    corpus::{Random, word},
    percentiles,
};
use silene_server::{AppState, Settings, public_router, serve};
use silene_store::{Among, Store};
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    time::{Duration, Instant},
};

const PER_SECOND: u32 = 5;

fn get(address: SocketAddr, path: &str) -> std::io::Result<Vec<u8>> {
    let mut stream = TcpStream::connect(address)?;
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: localhost\r\nAccept-Encoding: br\r\nConnection: close\r\n\r\n"
    )?;
    let mut out = Vec::new();
    stream.read_to_end(&mut out)?;
    Ok(out)
}

fn arrive(address: SocketAddr, name: &str, requests: u32, paths: &[String]) -> Outcome<()> {
    let start = Instant::now();
    let waiting: Vec<_> = (0..requests)
        .zip(paths.iter().cycle().cloned())
        .map(|(n, path)| {
            let due = start + Duration::from_secs(1) * n / PER_SECOND;
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            std::thread::spawn(move || {
                let answer = get(address, &path);
                let good = answer.is_ok_and(|a| a.starts_with(b"HTTP/1.1 200"));
                (due.elapsed().as_secs_f64() * 1e3, good)
            })
        })
        .collect();
    let mut times = Vec::new();
    let mut failed = 0;
    for thread in waiting {
        let (time, good) = thread.join().map_err(|_| "a request panicked")?;
        times.push(time);
        failed += u32::from(!good);
    }
    percentiles(name, times);
    if failed > 0 {
        println!("  {failed} failed");
    }
    Ok(())
}

/// Each kind of request, during `seconds`.
pub fn measure(store: Store, seconds: u32) -> Outcome<()> {
    let requests = seconds * PER_SECOND;
    let page = store.changes(None, None, &Among::default(), None, 500)?;
    let records: Vec<String> = page
        .changes
        .iter()
        .filter_map(|c| match c {
            silene_store::Change::Present(item) => Some(format!("/records/{}", item.id)),
            silene_store::Change::Deleted { .. } => None,
        })
        .collect();
    let settings = Settings {
        per_minute: 0,
        search_page: true,
        ..Settings::default()
    };
    let router = public_router(AppState::new(store, settings)?);
    let runtime = tokio::runtime::Runtime::new()?;
    let listener = runtime.block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))?;
    let address = listener.local_addr()?;
    runtime.spawn(serve(listener, router, std::future::pending()));

    let mut random = Random(77);
    let mut searches = |path: &str| -> Vec<String> {
        (0..requests)
            .map(|n| {
                let words: Vec<String> = (0..1 + n % 2).map(|_| word(random.zipf(5000))).collect();
                let query = form_urlencoded::Serializer::new(String::new())
                    .append_pair("q", &words.join(" "))
                    .finish();
                format!("{path}{query}")
            })
            .collect()
    };
    let simple = searches("/v1/search?");
    let facets = "source,domain,kind,type,collection,maker,subject,material,technique,place,language,has_image";
    let faceted = searches(&format!("/v1/search?facets={facets}&"));
    let pages = searches("/?");
    println!("{PER_SECOND} requests a second, {seconds} seconds of each:");
    arrive(address, "API, one or two words", requests, &simple)?;
    arrive(
        address,
        "API, one or two words, 12 facets",
        requests,
        &faceted,
    )?;
    arrive(address, "page of results, 11 facets", requests, &pages)?;
    arrive(address, "home page", requests, &["/".to_owned()])?;
    arrive(address, "page of a record", requests, &records)?;
    for form in ["jsonl", "nt", "lido.xml"] {
        let start = Instant::now();
        let size = get(address, &format!("/v1/export/{form}"))?.len();
        println!(
            "whole catalogue in {form}: {:.1} s, {} MB on the wire",
            start.elapsed().as_secs_f64(),
            size / 1_000_000
        );
    }
    Ok(())
}
