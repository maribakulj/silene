//! Lives through a hard day: steady visits, far too many of them, a stop and a
//! crash while they come. The server is a process of its own, to be killed.

use crate::{
    Outcome,
    corpus::{Random, word},
    fill, percentiles,
};
use silene_server::{AppState, Settings, public_router, serve};
use silene_store::{Among, Change, Store};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpStream},
    path::Path,
    process::{Child, Command, Stdio},
    sync::Mutex,
    time::{Duration, Instant},
};

const PER_SECOND: u32 = 5;
/// Visitors who ask again as soon as they are answered. The server answers 16
/// at once and holds 1024 connections: the last ones of `THRONG` find no place,
/// and their system may give up before one is free.
const CROWD: usize = 900;
const THRONG: usize = 1500;
/// Enough to have answers under way at any time, and few enough to answer all.
const BUSY: usize = 60;
/// What the limits allow one address without a key.
const PER_MINUTE: u32 = 300;

/// The server alone, until its input closes.
pub fn serve_alone(folder: &Path, port: u16, per_minute: u32) -> Outcome<()> {
    let settings = Settings {
        per_minute,
        search_page: true,
        ..Settings::default()
    };
    let store = Store::open(folder.join("silene.db"))?;
    let router = public_router(AppState::new(store, settings)?);
    let runtime = tokio::runtime::Runtime::new()?;
    let listener = runtime.block_on(tokio::net::TcpListener::bind(("127.0.0.1", port)))?;
    println!("{}", listener.local_addr()?);
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    std::thread::spawn(move || {
        let _ = std::io::stdin().read_to_end(&mut Vec::new());
        let _ = stop.send(());
    });
    runtime.block_on(serve(listener, router, async {
        let _ = stopped.await;
    }))?;
    Ok(())
}

struct Server {
    process: Child,
    address: SocketAddr,
}

impl Server {
    fn start(folder: &Path, port: u16, per_minute: u32) -> Outcome<Self> {
        let mut process = Command::new(std::env::current_exe()?)
            .arg("serve")
            .arg(folder)
            .args([port.to_string(), per_minute.to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut line = String::new();
        let said = process.stdout.take().ok_or("no output")?;
        BufReader::new(said).read_line(&mut line)?;
        Ok(Self {
            address: line.trim().parse()?,
            process,
        })
    }

    fn stop(&mut self) -> Outcome<()> {
        drop(self.process.stdin.take());
        if !self.process.wait()?.success() {
            return Err("the server did not end well".into());
        }
        Ok(())
    }

    fn crash(&mut self) -> Outcome<()> {
        self.process.kill()?;
        self.process.wait()?;
        Ok(())
    }

    /// Of its own, without the pages of the file it shares; Linux says it.
    fn memory(&self) -> String {
        std::fs::read_to_string(format!("/proc/{}/status", self.process.id()))
            .ok()
            .and_then(|s| {
                let line = s.lines().find_map(|l| l.strip_prefix("RssAnon:"))?;
                let kb: u64 = line.trim().strip_suffix(" kB")?.parse().ok()?;
                Some(format!("{} MB", kb / 1000))
            })
            .unwrap_or_else(|| "unknown".to_owned())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Answer {
    Whole,
    /// Asked to come back later, and told when.
    Later(u16),
    /// Any other status, or a refusal that does not say when to come back.
    Wrong(String),
    /// Nobody listens.
    Refused,
    /// No answer, or not all of it.
    Lost,
}

fn ask(address: SocketAddr, path: &str) -> Answer {
    let Ok(mut stream) = TcpStream::connect(address) else {
        return Answer::Refused;
    };
    let mut read = || -> std::io::Result<Vec<u8>> {
        stream.set_read_timeout(Some(Duration::from_secs(60)))?;
        write!(
            stream,
            "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
        )?;
        let mut out = Vec::new();
        stream.read_to_end(&mut out)?;
        Ok(out)
    };
    let Ok(bytes) = read() else {
        return Answer::Lost;
    };
    let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") else {
        return Answer::Lost;
    };
    let head = String::from_utf8_lossy(&bytes[..end]).to_lowercase();
    let body = &bytes[end + 4..];
    let header = |name: &str| {
        let mut lines = head.lines();
        lines.find_map(|l| l.strip_prefix(name)?.strip_prefix(": "))
    };
    let whole = match header("content-length") {
        Some(length) => length.parse() == Ok(body.len()),
        None => body.ends_with(b"0\r\n\r\n"),
    };
    let status = head.split(' ').nth(1).and_then(|s| s.parse().ok());
    match status {
        _ if !whole => Answer::Lost,
        Some(200) => Answer::Whole,
        Some(status @ (429 | 503)) if header("retry-after").is_some() => Answer::Later(status),
        _ => Answer::Wrong(format!(
            "{path}: {}",
            head.lines().next().unwrap_or_default()
        )),
    }
}

struct Told {
    /// When it was due, since the start.
    at: Duration,
    took: Duration,
    answer: Answer,
}

/// Five a second, whether or not the ones before are answered.
fn visits(address: SocketAddr, paths: &[String], lasting: Duration) -> Vec<Told> {
    let start = Instant::now();
    let told = Mutex::new(Vec::new());
    std::thread::scope(|threads| {
        for (n, path) in paths.iter().cycle().enumerate() {
            let at = Duration::from_secs(1) * n as u32 / PER_SECOND;
            if at >= lasting {
                break;
            }
            std::thread::sleep((start + at).saturating_duration_since(Instant::now()));
            let told = &told;
            threads.spawn(move || {
                let answer = ask(address, path);
                let took = start.elapsed().saturating_sub(at);
                told.lock()
                    .expect("no panic")
                    .push(Told { at, took, answer });
            });
        }
    });
    told.into_inner().expect("no panic")
}

fn crowd(address: SocketAddr, size: usize, paths: &[String], lasting: Duration) -> Vec<Told> {
    let start = Instant::now();
    let told = Mutex::new(Vec::new());
    std::thread::scope(|threads| {
        for n in 0..size {
            let told = &told;
            threads.spawn(move || {
                let mut mine = Vec::new();
                for path in paths.iter().cycle().skip(n * 7) {
                    let at = start.elapsed();
                    if at >= lasting {
                        break;
                    }
                    let answer = ask(address, path);
                    let took = start.elapsed() - at;
                    mine.push(Told { at, took, answer });
                }
                told.lock().expect("no panic").extend(mine);
            });
        }
    });
    told.into_inner().expect("no panic")
}

/// Says how it went, and gives how many were asked to come back.
fn sum_up(name: &str, told: &[Told], may_lose: bool) -> Outcome<usize> {
    let times = |keep: fn(&Answer) -> bool| -> Vec<f64> {
        let kept = told.iter().filter(|t| keep(&t.answer));
        kept.map(|t| t.took.as_secs_f64() * 1e3).collect()
    };
    println!("{name}: {} requests", told.len());
    percentiles("  answered", times(|a| *a == Answer::Whole));
    percentiles("  told 429", times(|a| *a == Answer::Later(429)));
    percentiles("  told 503", times(|a| *a == Answer::Later(503)));
    let lost = times(|a| *a == Answer::Lost).len();
    let refused = times(|a| *a == Answer::Refused).len();
    if lost + refused > 0 {
        println!("  {refused} not let in, {lost} cut");
    }
    let wrong = told.iter().find_map(|t| match &t.answer {
        Answer::Wrong(what) => Some(what),
        _ => None,
    });
    if let Some(what) = wrong {
        return Err(format!("{name}: {what}").into());
    }
    if lost + refused > 0 && !may_lose {
        return Err(format!("{name}: answers lost").into());
    }
    Ok(times(|a| matches!(a, Answer::Later(_))).len())
}

/// What visitors and harvesters ask, mixed.
fn paths(records: &[String]) -> Vec<String> {
    let mut random = Random(77);
    let mut out = Vec::new();
    for n in 0..2000 {
        let words: Vec<String> = (0..1 + n % 2).map(|_| word(random.zipf(5000))).collect();
        let words = form_urlencoded::Serializer::new(String::new())
            .append_pair("q", &words.join(" "))
            .finish();
        let record = &records[random.below(records.len())];
        out.push(match n % 10 {
            0..=2 => format!("/?{words}"),
            3 | 4 => format!("/v1/search?{words}"),
            5 => format!("/v1/search?facets=domain,kind,maker,subject,place&{words}"),
            6 | 7 => format!("/records/{record}"),
            8 => "/".to_owned(),
            _ => "/oai?verb=ListRecords&metadataPrefix=oai_dc".to_owned(),
        });
    }
    out
}

pub fn run(folder: &Path, count: usize, steady: Duration) -> Outcome<()> {
    let store = Store::open(folder.join("silene.db"))?;
    if store.source_state("essai")?.is_none() {
        store.set_serving(true)?;
        fill(&store, count, 1)?;
    }
    let had = store.source_state("essai")?;
    let page = store.changes(None, None, &Among::default(), None, 500)?;
    let records: Vec<String> = page
        .changes
        .into_iter()
        .filter_map(|c| match c {
            Change::Present(item) => Some(item.id),
            Change::Deleted { .. } => None,
        })
        .collect();
    drop(store);
    let paths = paths(&records);
    let short = (steady / 10).max(Duration::from_secs(10));

    let mut server = Server::start(folder, 0, 0)?;
    let address = server.address;
    visits(address, &paths, Duration::from_secs(5));
    let before = server.memory();
    let told = visits(address, &paths, steady);
    if sum_up("steady visits", &told, false)? > 0 {
        return Err("a visitor was turned away without need".into());
    }
    println!("  memory: {before}, then {}", server.memory());

    for size in [CROWD, THRONG] {
        let told = crowd(address, size, &paths, short);
        sum_up(&format!("{size} at once"), &told, size == THRONG)?;
        println!("  memory: {}", server.memory());
        let told = visits(address, &paths, short);
        if sum_up("just after", &told, false)? > 0 {
            return Err("the server did not recover".into());
        }
    }

    for crash in [false, true] {
        let (told, down) = std::thread::scope(|threads| -> Outcome<_> {
            let visits = threads.spawn(|| crowd(address, BUSY, &paths, short));
            std::thread::sleep(short / 3);
            let from = Instant::now();
            if crash {
                server.crash()?;
            } else {
                server.stop()?;
            }
            server = Server::start(folder, address.port(), 0)?;
            let down = from.elapsed();
            Ok((visits.join().map_err(|_| "the visits failed")?, down))
        })?;
        let name = if crash { "a crash" } else { "a stop" };
        let name = &format!("{name}, {BUSY} at once");
        sum_up(name, &told, true)?;
        println!("  back in {:.0} ms", down.as_secs_f64() * 1e3);
        let end = short / 3 + down + Duration::from_millis(500);
        if told
            .iter()
            .any(|t| t.at > end && matches!(t.answer, Answer::Lost | Answer::Refused))
        {
            return Err(format!("{name}: not all is well once back").into());
        }
    }
    server.stop()?;

    let mut server = Server::start(folder, 0, PER_MINUTE)?;
    let told = crowd(server.address, CROWD, &paths, short);
    let later = sum_up("the same crowd, from one address", &told, false)?;
    let whole = told.iter().filter(|t| t.answer == Answer::Whole).count();
    let most = PER_MINUTE as f64 * (1.0 + (short.as_secs_f64() + 60.0) / 60.0);
    if later == 0 || whole as f64 > most {
        return Err(format!("{whole} answers, when {most:.0} are allowed").into());
    }
    server.stop()?;

    let store = Store::open(folder.join("silene.db"))?;
    if store.source_state("essai")? != had {
        return Err("the store is not what it was".into());
    }
    println!("all is well");
    Ok(())
}
