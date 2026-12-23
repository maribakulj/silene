//! Loads a made-up corpus and measures the store, then the server.
//!
//! `cargo run --release -p silene-server --example load -- <folder> [records] [seconds]`
//!
//! With `trial <folder> [records] [seconds]`, the server lives through steady
//! visits, a crowd, a stop and a crash: see `trial.rs`.

mod corpus;
mod http;
mod trial;

use corpus::{Random, public, record, word};
use silene_store::{Among, Facet, Mode, Query, Sort, Store};
use std::{path::PathBuf, time::Duration, time::Instant};

type Outcome<T> = Result<T, Box<dyn std::error::Error>>;

fn fill(store: &Store, count: usize, seed: u64) -> Outcome<()> {
    let mut random = Random(seed);
    let mut spent = Duration::ZERO;
    let mut reading = store.begin("essai", Mode::Full, 1)?;
    for number in 0..count {
        let item = public(record(number, &mut random));
        let start = Instant::now();
        reading.put(&item)?;
        spent += start.elapsed();
    }
    let start = Instant::now();
    let state = reading.commit(None, true)?;
    println!(
        "seed {seed}: {} records, prepared in {:.1} s, applied in {:.1} s",
        state.records,
        spent.as_secs_f64(),
        start.elapsed().as_secs_f64()
    );
    Ok(())
}

fn percentiles(name: &str, mut times: Vec<f64>) {
    if times.is_empty() {
        return;
    }
    times.sort_by(f64::total_cmp);
    let at = |q: f64| times[((times.len() - 1) as f64 * q).round() as usize];
    println!(
        "{name:<34} {:>5} p50 {:>7.1} p95 {:>7.1} max {:>7.1} ms",
        times.len(),
        at(0.5),
        at(0.95),
        at(1.0)
    );
}

fn main() -> Outcome<()> {
    let mut args = std::env::args().skip(1);
    let mut first = args.next().ok_or("a folder is needed")?;
    let what = first.clone();
    if matches!(what.as_str(), "trial" | "serve") {
        first = args.next().ok_or("a folder is needed")?;
    }
    let folder = PathBuf::from(first);
    if what == "serve" {
        let mut number = || args.next().ok_or("a number is needed");
        return trial::serve_alone(&folder, number()?.parse()?, number()?.parse()?);
    }
    let count = args.next().map_or(Ok(250_000), |n| n.parse())?;
    if what == "trial" {
        let seconds = args.next().map_or(Ok(600), |n| n.parse())?;
        return trial::run(&folder, count, Duration::from_secs(seconds));
    }
    let seconds = args.next().map_or(Ok(60), |n| n.parse())?;
    let path = folder.join("silene.db");
    let start = Instant::now();
    let store = Store::open(&path)?;
    println!("opened in {:.0} ms", start.elapsed().as_secs_f64() * 1e3);
    if store.source_state("essai")?.is_none() {
        store.set_serving(true)?;
        fill(&store, count, 1)?;
        fill(&store, count, 1)?;
    }
    println!("file: {} MB", std::fs::metadata(&path)?.len() / 1_000_000);

    let every = Facet::ALL.to_vec();
    let base = Query {
        limit: 20,
        facet_size: 20,
        ..Query::default()
    };
    let text = |t: String| Query {
        text: Some(t),
        ..base.clone()
    };
    let mut random = Random(9);
    let mut some_words = |n: usize, r: usize| -> String {
        (0..n)
            .map(|_| word(random.zipf(r)))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let mut cases: Vec<(String, Vec<Query>)> = vec![
        (
            "one word".into(),
            (0..100).map(|_| text(some_words(1, 5000))).collect(),
        ),
        (
            "two words".into(),
            (0..100).map(|_| text(some_words(2, 2000))).collect(),
        ),
        ("most frequent word".into(), vec![text(word(0)); 10]),
        ("no word".into(), vec![base.clone(); 10]),
        (
            "one word, by date".into(),
            (0..50)
                .map(|_| Query {
                    sort: Sort::Newest,
                    ..text(some_words(1, 5000))
                })
                .collect(),
        ),
        (
            "museum, 1800-1900".into(),
            vec![
                Query {
                    filters: vec![(Facet::Domain, vec!["museum".into()])],
                    from_year: Some(1800),
                    to_year: Some(1900),
                    ..base.clone()
                };
                10
            ],
        ),
    ];
    let faceted: Vec<_> = cases
        .iter()
        .map(|(name, queries)| {
            let with = |q: &Query| Query {
                facets: every.clone(),
                ..q.clone()
            };
            (
                format!("{name}, 12 facets"),
                queries.iter().map(with).collect(),
            )
        })
        .collect();
    cases.extend(faceted);
    for (name, queries) in cases {
        let mut times = Vec::new();
        for q in &queries {
            let start = Instant::now();
            store.search(q)?;
            times.push(start.elapsed().as_secs_f64() * 1e3);
        }
        percentiles(&name, times);
    }
    let mut times = Vec::new();
    for typed in ["b", "co", "cor", "di", "a", "livre", "m", "z"] {
        let start = Instant::now();
        store.suggest(typed, 10)?;
        times.push(start.elapsed().as_secs_f64() * 1e3);
    }
    println!("first suggestion: {:.1} ms", times.remove(0));
    percentiles("suggest", times);
    let start = Instant::now();
    let page = store.changes(None, None, &Among::default(), None, 100)?;
    store.changes(None, None, &Among::default(), page.next.as_deref(), 100)?;
    println!(
        "two harvest pages: {:.1} ms",
        start.elapsed().as_secs_f64() * 1e3
    );
    http::measure(store, seconds)
}
