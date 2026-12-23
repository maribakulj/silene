//! Measures the recognition on real catalogues, a few requests to each:
//! `cargo run --release --example recognition -- tools/recognition/addresses.tsv
//! tools/recognition/results.tsv [even|odd]`.
//! `SILENE_PROXY` and `SILENE_CA` set the proxy and its authority.

use silene_sources::config::NoSecrets;
use silene_sources::detect::{Detection, detect};
use silene_sources::http::{Cancel, Network};
use silene_sources::profiles::Access;
use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

fn row(line: &str, found: &Detection, step: &str, seconds: f32) -> String {
    let codes: Vec<_> = found.failures.iter().map(|f| f.code.name()).collect();
    let mut codes: Vec<_> = codes.into_iter().filter(|c| *c != "not_found").collect();
    codes.dedup();
    let kind = found.connection.as_ref().map(|c| format!("{:?}", c.kind));
    let cells = [
        step.to_owned(),
        format!("{:?}", found.state),
        found.software.map_or("", |s| s.id).to_owned(),
        found.version.clone().unwrap_or_default(),
        kind.unwrap_or_default(),
        format!("{:?}", found.public),
        found
            .findings
            .records
            .map(|n| n.to_string())
            .unwrap_or_default(),
        found.evidence.join(" ; "),
        codes.join(" "),
        found.requests.to_string(),
        format!("{seconds:.1}"),
    ]
    .map(|cell| cell.replace(['\t', '\n', '\r'], " "));
    format!("{line}\t{}", cells.join("\t"))
}

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [from, to, rest @ ..] = args.as_slice() else {
        eprintln!("recognition ADDRESSES.tsv RESULTS.tsv [even|odd]");
        return Ok(());
    };
    let half = rest.first().map(String::as_str);
    let list = std::fs::read_to_string(from)?;
    let queue: VecDeque<(usize, String)> = list
        .lines()
        .enumerate()
        .skip(1)
        // Numbered as an editor does.
        .map(|(n, l)| (n + 1, l.to_owned()))
        .filter(|(n, _)| match half {
            Some("even") => n % 2 == 0,
            Some("odd") => n % 2 == 1,
            _ => true,
        })
        .collect();
    let network = Network {
        proxy: std::env::var("SILENE_PROXY").ok(),
        ca_file: std::env::var_os("SILENE_CA").map(Into::into),
        pace_ms: 300,
        ..Network::default()
    };
    let queue = Mutex::new(queue);
    let rows = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                let access = Access {
                    network: &network,
                    secrets: &NoSecrets,
                    cancel: &Cancel::default(),
                    today: None,
                    folders: None,
                    own: None,
                };
                loop {
                    let next = queue
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .pop_front();
                    let Some((n, line)) = next else { break };
                    let cells: Vec<&str> = line.split('\t').collect();
                    let about = [cells[0], cells[1], cells.get(4).copied().unwrap_or("")];
                    let line = format!("{n}\t{}", about.join("\t"));
                    let started = Instant::now();
                    // The proxy of the measure only lets HTTPS through.
                    let typed = cells[0].replacen("http://", "https://", 1);
                    let found = detect(&typed, false, &access);
                    let mut out =
                        vec![row(&line, &found, "typed", started.elapsed().as_secs_f32())];
                    if let Some(url) = found.elsewhere.filter(|_| found.connection.is_none()) {
                        // As a person would, once told of the other address.
                        let started = Instant::now();
                        let found = detect(url.as_str(), false, &access);
                        let step = format!("led to {url}");
                        out.push(row(&line, &found, &step, started.elapsed().as_secs_f32()));
                    }
                    for line in &out {
                        println!("{line}");
                    }
                    rows.lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .extend(out.into_iter().map(|r| (n, r)));
                }
            });
        }
    });
    let mut rows = rows.into_inner().unwrap_or_else(PoisonError::into_inner);
    rows.sort_by_key(|(n, _)| *n);
    let head = "line\taddress\ttrade\tsoftware_said\tstep\tstate\tsoftware\tversion\tread_as\tpublic\trecords\tevidence\tfailures\trequests\tseconds\n";
    let body: String = rows.iter().map(|(_, r)| format!("{r}\n")).collect();
    std::fs::write(to, format!("{head}{body}"))
}
