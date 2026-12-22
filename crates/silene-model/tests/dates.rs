//! Real dates of real catalogues, read by hand before the grammar read them.

use silene_model::DateSpan;

const DATES: &str = include_str!("data/dates.tsv");

#[derive(Default)]
struct Count {
    right: usize,
    abstained: usize,
    /// No date in the text, and none read.
    rightly_none: usize,
    wrong: Vec<String>,
    missed: Vec<String>,
}

fn count(set: &str) -> Count {
    let mut out = Count::default();
    for line in DATES.lines().skip(1) {
        let cells: Vec<&str> = line.split('\t').collect();
        let [of, _, text, begin, end] = cells[..] else {
            panic!("{line}")
        };
        if of != set {
            continue;
        }
        let read = DateSpan::parse(text);
        let iso = |p: Option<silene_model::Point>| p.map(|p| p.to_iso()).unwrap_or_default();
        let got = (iso(read.begin), iso(read.end));
        let dated = !(begin.is_empty() && end.is_empty());
        match (got == (begin.to_owned(), end.to_owned()), read.has_bounds()) {
            (true, true) => out.right += 1,
            (true, false) => out.rightly_none += 1,
            (false, false) if dated => {
                out.abstained += 1;
                out.missed.push(text.to_owned());
            }
            _ => out
                .wrong
                .push(format!("{text:?}: {}/{}, not {begin}/{end}", got.0, got.1)),
        }
    }
    out
}

#[test]
fn real_dates() {
    // The grammar was mended on A, and on B after a first reading of it.
    for (set, most_abstained) in [("A", 0.07), ("B", 0.12)] {
        let c = count(set);
        let dated = c.right + c.abstained + c.wrong.len();
        let abstention = c.abstained as f64 / dated.max(1) as f64;
        println!(
            "set {set}: {} texts; {} right, {} wrong, {} abstained ({:.1} %), {} without a date\n  wrong: {:#?}\n  abstained: {:#?}",
            dated + c.rightly_none,
            c.right,
            c.wrong.len(),
            c.abstained,
            abstention * 100.0,
            c.rightly_none,
            c.wrong,
            c.missed,
        );
        assert_eq!(c.wrong, Vec::<String>::new(), "set {set}");
        assert!(abstention <= most_abstained, "set {set}: {abstention}");
    }
}

#[test]
fn damaged_dates_never_panic() {
    for line in DATES.lines().skip(1) {
        let text: Vec<char> = line.split('\t').nth(2).unwrap_or("").chars().collect();
        for at in 0..text.len() {
            for with in ["", "é", "-", "c", "9", " : ", "€"] {
                let (before, after) = (&text[..at], &text[at + 1..]);
                let mut damaged: String = before.iter().collect();
                damaged += with;
                damaged.extend(after);
                let read = DateSpan::parse(damaged.as_str());
                if let (Some(b), Some(e)) = (read.begin, read.end) {
                    assert!(b.first_key() <= e.last_key(), "{damaged}");
                }
            }
        }
    }
}

#[test]
fn an_accent_written_apart_changes_nothing() {
    for (apart, together) in [
        ("apre\u{300}s 1900", "après 1900"),
        ("19e sie\u{300}cle", "19e siècle"),
        ("fe\u{301}vrier 1912", "février 1912"),
        ("Ma\u{308}rz 1912", "März 1912"),
    ] {
        let (a, t) = (DateSpan::parse(apart), DateSpan::parse(together));
        assert!(t.has_bounds(), "{together}");
        assert_eq!((a.begin, a.end), (t.begin, t.end), "{together}");
    }
}
