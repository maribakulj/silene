//! Damaged files: each must be read or refused, in bounded time and memory.
//!
//! The ordinary tests try the same few hundred each time. A campaign takes
//! `SILENE_HOSTILE_SECONDS` for each sound file, and `SILENE_HOSTILE_FROM`
//! starts it at another place, so as not to try the same ones again.

use std::{
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

/// None of these files is larger than a few megabytes.
const LONGEST: Duration = Duration::from_secs(60);
/// What repeated pieces may add up to, in a campaign and in the ordinary tests.
const LARGEST: usize = 2 << 20;
const LARGE: usize = 1 << 17;
/// An image may take 640 MB while it is reduced, and its points twice.
const MOST_MEMORY_MB: u64 = 3000;

/// What the formats give a meaning to.
const WORDS: &[&str] = &[
    "<!DOCTYPE a [<!ENTITY b \"c\"><!ENTITY d SYSTEM \"file:///etc/passwd\">]>",
    "&b;",
    "&#0;",
    "&#x10FFFF;",
    "&amp;",
    "<![CDATA[",
    "]]>",
    "<!--",
    "<?",
    "/>",
    "xmlns:a=\"b\" ",
    "\"",
    "\\u0000",
    "\\ud800",
    "{",
    "[",
    "}",
    ";",
    "\n",
    "\r",
    "\u{1d}",
    "\u{1e}",
    "\u{1f}",
    "\u{feff}",
    "\u{202e}",
    "\u{301}",
    "\u{fffe}",
    "é",
    "🏺",
];

const NUMBERS: &[&str] = &[
    "0",
    "-1",
    "99999",
    "2147483648",
    "-9223372036854775808",
    "18446744073709551616",
    "1e999",
    "0.00000000000000000001",
    "NaN",
    "-0000-00-00",
    "+12345-13-32",
];

struct Chance(u64);

impl Chance {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit.max(1) as u64) as usize
    }

    fn one_of<'a>(&mut self, among: &[&'a str]) -> &'a [u8] {
        among[self.below(among.len())].as_bytes()
    }
}

fn damage(sound: &[u8], largest: usize, chance: &mut Chance) -> Vec<u8> {
    let mut bytes = sound.to_vec();
    for _ in 0..=chance.below(6) {
        let at = chance.below(bytes.len());
        let to = (at + chance.below(64)).min(bytes.len());
        match chance.below(9) {
            0 => bytes.truncate(at),
            1 => drop(bytes.drain(at..to)),
            2 => {
                let piece = bytes[at..to].to_vec();
                let into = chance.below(bytes.len());
                bytes.splice(into..into, piece);
            }
            3 if at < bytes.len() => {
                bytes[at] = [0, 0xFF, 0x7F, 0x80, b'<', b'9'][chance.below(6)];
            }
            4 | 5 if at < bytes.len() => bytes[at] ^= 1 << chance.below(8),
            6 => drop(bytes.splice(at..at, chance.one_of(WORDS).iter().copied())),
            // The next number becomes another.
            7 => {
                let digit = |b: &u8| b.is_ascii_digit();
                if let Some(n) = bytes[at..].iter().position(digit) {
                    let from = at + n;
                    let end = bytes[from..].iter().position(|b| !digit(b));
                    let end = end.map_or(bytes.len(), |n| from + n);
                    bytes.splice(from..end, chance.one_of(NUMBERS).iter().copied());
                }
            }
            // From one tag or line to the next, very many times.
            8 if chance.below(8) == 0 => {
                let edge = |from: usize| {
                    let found = bytes[from..]
                        .iter()
                        .position(|b| matches!(b, b'<' | b'\n' | b'{'));
                    found.map(|n| from + n)
                };
                if let Some(from) = edge(at)
                    && let Some(end) = edge((from + 1 + chance.below(400)).min(bytes.len()))
                    && end > from
                {
                    let most = largest.saturating_sub(bytes.len()) / (end - from);
                    let piece = bytes[from..end].repeat(chance.below(most.min(20_000)));
                    bytes.splice(from..from, piece);
                }
            }
            _ => {}
        }
    }
    bytes
}

fn number(name: &str) -> Option<u64> {
    std::env::var(name)
        .ok()
        .map(|n| n.parse().expect("a number"))
}

/// Now, by this process: only Linux says it.
fn memory_mb() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find_map(|l| l.strip_prefix("RssAnon:"))?;
    let kb: u64 = line.trim().strip_suffix(" kB")?.parse().ok()?;
    Some(kb / 1000)
}

/// What is being read, since when.
type Reading = Arc<Mutex<Option<(Instant, u64, Vec<u8>)>>>;

fn keep(round: u64, bytes: &[u8]) -> PathBuf {
    let name = format!("silene-hostile-{}-{round}", std::process::id());
    let path = std::env::temp_dir().join(name);
    std::fs::write(&path, bytes).expect("the file is kept");
    path
}

/// Ends everything when one file takes too long, or too much memory.
fn watch(reading: &Reading) {
    let reading = Arc::downgrade(reading);
    std::thread::spawn(move || {
        while let Some(reading) = reading.upgrade() {
            let current = reading.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some((since, round, bytes)) = &*current {
                let memory = memory_mb().unwrap_or(0);
                if since.elapsed() > LONGEST || memory > MOST_MEMORY_MB {
                    let path = keep(*round, bytes);
                    eprintln!(
                        "damaged file {round}, kept as {}: {:?}, {memory} MB",
                        path.display(),
                        since.elapsed()
                    );
                    std::process::exit(101);
                }
            }
            drop(current);
            drop(reading);
            std::thread::sleep(Duration::from_millis(100));
        }
    });
}

/// Damages `sound` in `rounds` repeatable ways and hands each result to `read`,
/// which only has to come back.
pub fn mutate(sound: &[u8], rounds: u64, mut read: impl FnMut(&[u8])) {
    let first = number("SILENE_HOSTILE_FROM").unwrap_or(0);
    let seconds = number("SILENE_HOSTILE_SECONDS").map(Duration::from_secs);
    let largest = if seconds.is_some() { LARGEST } else { LARGE };
    let start = Instant::now();
    let reading = Reading::default();
    watch(&reading);
    let mut slowest = (Duration::ZERO, first);
    let mut round = first;
    while match seconds {
        Some(lasting) => start.elapsed() < lasting,
        None => round < first + rounds,
    } {
        let seed = (round + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ sound.len() as u64;
        let bytes = damage(sound, largest, &mut Chance(seed.max(1)));
        let since = Instant::now();
        let set = |now| *reading.lock().unwrap_or_else(PoisonError::into_inner) = now;
        set(Some((since, round, bytes.clone())));
        if let Err(panic) = catch_unwind(AssertUnwindSafe(|| read(&bytes))) {
            let path = keep(round, &bytes);
            eprintln!("damaged file {round}, kept as {}", path.display());
            resume_unwind(panic);
        }
        set(None);
        slowest = slowest.max((since.elapsed(), round));
        round += 1;
    }
    if seconds.is_some() {
        println!(
            "{} damaged files of {} bytes; the slowest, {}, took {:?}",
            round - first,
            sound.len(),
            slowest.1,
            slowest.0
        );
    }
}
