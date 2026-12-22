//! The program is killed, with no warning, while it reads a source or applies
//! what it read. The records are constructed.

#![allow(clippy::unwrap_used)]

mod common;
use common::{Reply, Request as Asked, Server, ok, quick};
use silene_model::Domain;
use silene_policy::Policy;
use silene_sources::config::{Connection, Kind, NoSecrets, Source};
use silene_sources::http::Cancel;
use silene_sources::profiles::Access;
use silene_sources::schedule::Schedule;
use silene_sources::sync::{Request, sync};
use silene_store::{Change, Query, Store, public_id};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

const CHILD: &str = "SILENE_READS";
const PAGE: usize = 50;

fn source(address: &str) -> Source {
    let mut policy = Policy::proposed(Domain::Library);
    policy.unknown_visibility_is_public = true;
    Source {
        key: "test".into(),
        name: "Test".into(),
        domain: Domain::Library,
        connection: Connection::new(Kind::OaiPmh, format!("{address}/oai")),
        mapping: None,
        policy,
        schedule: Schedule::default(),
    }
}

/// What the killed program does: no test of its own.
#[test]
fn child() {
    let Ok(asked) = std::env::var(CHILD) else {
        return;
    };
    let [store, address, full] = asked.split('|').collect::<Vec<_>>()[..] else {
        panic!("{asked}");
    };
    let network = quick();
    let access = Access {
        network: &network,
        secrets: &NoSecrets,
        cancel: &Cancel::default(),
        today: None,
        folders: None,
    };
    let request = Request {
        full: full == "full",
        allow_shrink: false,
        allow_lost: false,
    };
    let store = Store::open(store).unwrap();
    sync(&store, &source(address), &access, request, &mut |_| ()).unwrap();
}

/// What the source holds: the round of the last change, and a title or, once
/// deleted, none.
type Shelf = BTreeMap<String, (usize, Option<String>)>;

#[derive(Default)]
struct Held {
    shelf: Shelf,
    round: usize,
    /// How long each page takes.
    pace: Duration,
    /// When the last page of a list was given.
    ended: Option<Instant>,
    /// Whether the program running has asked for a list.
    asked: bool,
    /// How many programs went on where another was killed.
    resumed: usize,
}

fn day(round: usize) -> String {
    format!("2026-01-{:02}T{:02}:00:00Z", 1 + round / 24, round % 24)
}

impl Held {
    fn answer(&mut self, r: &Asked) -> Reply {
        let body = match r.param("verb").unwrap().as_str() {
            "Identify" => "<Identify><repositoryName>T</repositoryName><granularity>YYYY-MM-DDThh:mm:ssZ</granularity><deletedRecord>persistent</deletedRecord></Identify>".to_owned(),
            "ListMetadataFormats" => "<ListMetadataFormats><metadataFormat><metadataPrefix>oai_dc</metadataPrefix><metadataNamespace>http://www.openarchives.org/OAI/2.0/oai_dc/</metadataNamespace></metadataFormat></ListMetadataFormats>".to_owned(),
            _ => self.list(r),
        };
        let now = day(self.round);
        ok(
            "text/xml",
            format!("<OAI-PMH><responseDate>{now}</responseDate>{body}</OAI-PMH>"),
        )
    }

    fn list(&mut self, r: &Asked) -> String {
        let token = r.param("resumptionToken");
        let (at, from) = match &token {
            Some(token) => token.split_once('|').unwrap(),
            None => ("0", ""),
        };
        let at: usize = at.parse().unwrap();
        self.resumed += usize::from(!self.asked && at > 0);
        self.asked = true;
        let from = match &token {
            Some(_) => from.to_owned(),
            None => r.param("from").unwrap_or_default(),
        };
        let all: Vec<_> = self.shelf.iter().collect();
        let all: Vec<_> = all.iter().filter(|(_, (n, _))| day(*n) >= from).collect();
        let mut shown = String::new();
        for (id, (round, title)) in all.iter().skip(at).take(PAGE) {
            let day = day(*round);
            shown += &match title {
                Some(t) => format!(
                    "<record><header><identifier>{id}</identifier><datestamp>{day}</datestamp></header><metadata><dc xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns=\"http://www.openarchives.org/OAI/2.0/oai_dc/\"><dc:title>{t}</dc:title></dc></metadata></record>"
                ),
                None => format!(
                    "<record><header status=\"deleted\"><identifier>{id}</identifier><datestamp>{day}</datestamp></header></record>"
                ),
            };
        }
        if all.is_empty() {
            return "<error code=\"noRecordsMatch\"/>".to_owned();
        }
        let size = all.len();
        let next = match at + PAGE < size {
            true => format!("{}|{from}", at + PAGE),
            false => {
                self.ended = Some(Instant::now());
                String::new()
            }
        };
        format!(
            "<ListRecords>{shown}<resumptionToken completeListSize=\"{size}\">{next}</resumptionToken></ListRecords>"
        )
    }
}

struct Dice(u64);

impl Dice {
    fn roll(&mut self, faces: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % faces
    }
}

/// The titles the public sees, by public identifier.
type Seen = BTreeMap<String, String>;

struct Bench {
    folder: PathBuf,
    server: Server,
    held: Arc<Mutex<Held>>,
    dice: Dice,
    seed: u64,
    hidden: Vec<String>,
    kills: usize,
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Bench {
    fn new() -> Self {
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        let seed = now.unwrap().as_nanos() as u64 | 1;
        let folder = std::env::temp_dir().join(format!("silene-killed-{}", std::process::id()));
        let held: Arc<Mutex<Held>> = Arc::default();
        let shown = held.clone();
        let server = Server::start(move |r| {
            let pace = shown.lock().unwrap().pace;
            std::thread::sleep(pace);
            shown.lock().unwrap().answer(r)
        });
        Self {
            folder,
            server,
            held,
            dice: Dice(seed),
            seed,
            hidden: Vec::new(),
            kills: 0,
        }
    }

    fn store(&self) -> PathBuf {
        self.folder.join("silene.db")
    }

    fn start(&self, full: bool) -> Child {
        let mut held = self.held.lock().unwrap();
        (held.ended, held.asked) = (None, false);
        drop(held);
        let full = if full { "full" } else { "" };
        let asked = format!("{}|{}|{full}", self.store().display(), self.server.address);
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "child", "--quiet"])
            .env(CHILD, asked)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap()
    }

    /// Changes, deletes, restores, and forgets without a word if everything is
    /// to be read again.
    fn turn(&mut self, full: bool) {
        let mut held = self.held.lock().unwrap();
        held.round += 1;
        let round = held.round;
        let mut lost = Vec::new();
        for (id, (at, title)) in &mut held.shelf {
            match (self.dice.roll(100), &title) {
                (0..30, Some(_)) => (*at, *title) = (round, Some(format!("{id} of {round}"))),
                (30..33, Some(_)) => (*at, *title) = (round, None),
                (0..50, None) => (*at, *title) = (round, Some(format!("{id} again at {round}"))),
                (33..35, Some(_)) if full => lost.push(id.clone()),
                _ => {}
            }
        }
        lost.iter().for_each(|id| drop(held.shelf.remove(id)));
        let new = held.shelf.len();
        for n in 0..5 {
            let id = format!("oai:t:new-{round}-{n}-{new}");
            let title = format!("{id} of {round}");
            held.shelf.insert(id, (round, Some(title)));
        }
    }

    fn expected(&self) -> Seen {
        let held = self.held.lock().unwrap();
        let shown = held
            .shelf
            .iter()
            .filter(|(id, _)| !self.hidden.contains(id));
        let shown = shown.filter_map(|(id, (_, t))| Some((public_id("test", id), t.clone()?)));
        shown.collect()
    }

    /// Kills a reading between its start and its end, or while it is applied.
    fn kill(&mut self, full: bool, applying: bool, typical: (Duration, Duration)) {
        let mut child = self.start(full);
        let within = if applying { typical.1 } else { typical.0 };
        let wait = Duration::from_micros(self.dice.roll(within.as_micros() as u64 * 11 / 10 + 1));
        if applying {
            while self.held.lock().unwrap().ended.is_none() && child.try_wait().unwrap().is_none() {
                std::thread::sleep(Duration::from_micros(200));
            }
        }
        std::thread::sleep(wait);
        child.kill().unwrap();
        let ended = child.wait().unwrap();
        // Windows gives 1 to a program that is killed; a test that fails, 101.
        let killed = ended.code() == cfg!(windows).then_some(1);
        assert!(ended.success() || killed, "{ended}");
        self.kills += usize::from(killed);
    }

    /// How long a reading takes in all, and to be applied.
    fn finish(&self, full: bool) -> (Duration, Duration) {
        let started = Instant::now();
        assert!(self.start(full).wait().unwrap().success());
        let ended = self.held.lock().unwrap().ended.unwrap();
        (started.elapsed(), ended.elapsed())
    }
}

fn left(folder: &Path) -> Vec<String> {
    let files = std::fs::read_dir(folder).unwrap();
    let names = files.map(|f| f.unwrap().file_name().to_string_lossy().into_owned());
    names.filter(|n| n.contains(".reading-")).collect()
}

/// Everything the public sees, by each way there is to it.
fn seen(store: &Store) -> Seen {
    assert_eq!(store.integrity_check().unwrap(), Vec::<String>::new());
    let all: Seen = store
        .records()
        .map(|r| {
            let r = r.unwrap();
            let title = r.record.title().unwrap().value.clone();
            (r.id, title)
        })
        .collect();
    let found = store.search(&Query::default()).unwrap();
    assert_eq!(found.total, all.len() as u64);
    let state = store.source_state("test").unwrap();
    assert_eq!(state.map_or(0, |s| s.records), all.len() as u64);
    all
}

fn killed(records: usize, firsts: usize, rounds: usize, times: u64, pace: Duration) {
    let mut bench = Bench::new();
    bench.held.lock().unwrap().pace = pace;
    let seed = bench.seed;
    for n in 0..records {
        let id = format!("oai:t:{n:05}");
        let title = format!("{id} of 0");
        bench
            .held
            .lock()
            .unwrap()
            .shelf
            .insert(id, (0, Some(title)));
    }
    let nothing = Seen::new();
    let mut typical = bench.finish(true);
    for first in 0..=firsts {
        std::fs::remove_dir_all(&bench.folder).unwrap();
        let new = bench.expected();
        for _ in 0..=bench.dice.roll(times) {
            bench.kill(true, first % 2 == 1, typical);
            let now = seen(&Store::open(bench.store()).unwrap());
            assert!(now == nothing || now == new, "seed {seed}, first {first}");
        }
        typical = bench.finish(true);
        assert!(seen(&Store::open(bench.store()).unwrap()) == new);
        assert_eq!(left(&bench.folder), Vec::<String>::new());
    }
    for round in 0..rounds {
        let full = round % 3 == 2;
        let served = Store::open(bench.store()).unwrap();
        served.set_serving(true).unwrap();
        let shelf = bench.held.lock().unwrap().shelf.clone();
        let hidden = shelf
            .keys()
            .nth(bench.dice.roll(shelf.len() as u64) as usize);
        let hidden = hidden.unwrap().clone();
        served.hide("test", &hidden, None).unwrap();
        bench.hidden.push(hidden);
        drop(served);
        let old = bench.expected();
        bench.turn(full);
        let new = bench.expected();
        for _ in 0..=bench.dice.roll(times) {
            bench.kill(full, round % 2 == 1, typical);
            let now = seen(&Store::open(bench.store()).unwrap());
            let what = format!("seed {seed}, round {round}: {} records", now.len());
            assert!(now == old || now == new, "{what}");
        }
        typical = bench.finish(full);
        let store = Store::open(bench.store()).unwrap();
        assert!(seen(&store) == new, "seed {seed}, round {round}");
        assert_eq!(left(&bench.folder), Vec::<String>::new());
        for id in old.keys().filter(|id| !new.contains_key(*id)) {
            let told = store.change(id).unwrap();
            assert!(
                matches!(told, Some(Change::Deleted { .. })),
                "{id}: {told:?}"
            );
        }
    }
    let resumed = bench.held.lock().unwrap().resumed;
    println!("{} killed, {resumed} resumed", bench.kills);
}

#[test]
fn a_program_killed_at_any_moment_publishes_all_or_nothing() {
    killed(300, 2, 4, 2, Duration::ZERO);
}

#[test]
#[ignore = "minutes: a hundred programs killed on thousands of records"]
fn killed_a_hundred_times() {
    killed(4000, 10, 30, 4, Duration::ZERO);
    // Slow enough for a reading to pass several checkpoints.
    killed(4000, 3, 3, 3, Duration::from_millis(350));
}
