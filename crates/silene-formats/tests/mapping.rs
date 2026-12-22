//! How well the columns of real and constructed exports are understood.

#![allow(clippy::unwrap_used)]

mod shared;

use shared::data;
use silene_formats::{
    mapping::{Confidence, Target, suggest},
    table::Row,
};
use std::collections::BTreeMap;

struct Labelled {
    column: String,
    accepted: Vec<Option<Target>>,
}

/// The columns of each source, and rows made of the values beside them.
fn sources() -> BTreeMap<(String, String), (Vec<Labelled>, Vec<Row>)> {
    let text = String::from_utf8(data("table/columns.tsv")).unwrap();
    let mut out: BTreeMap<_, (Vec<Labelled>, Vec<Row>)> = BTreeMap::new();
    for line in text.lines().skip(1) {
        let [set, source, column, accepted, values] = line.split('\t').collect::<Vec<_>>()[..]
        else {
            panic!("{line}");
        };
        let target = |name: &str| match name {
            "none" => None,
            name => Some(Target::from_name(name).unwrap_or_else(|| panic!("{name}"))),
        };
        let (labels, rows) = out.entry((set.to_owned(), source.to_owned())).or_default();
        labels.push(Labelled {
            column: column.to_owned(),
            accepted: accepted.split('|').map(target).collect(),
        });
        rows.resize(4, Row::new());
        let mut values = values.split(" ¦ ").filter(|v| !v.is_empty());
        for row in rows {
            row.push((
                column.to_owned(),
                values.next().map(str::to_owned).into_iter().collect(),
            ));
        }
    }
    out
}

#[derive(Default, Debug)]
struct Score {
    columns: usize,
    right: usize,
    right_doubtful: usize,
    /// Rightly left alone.
    left: usize,
    /// Nothing proposed, though there was something to propose.
    missed: usize,
    wrong_doubtful: usize,
    wrong: usize,
    sensitive: usize,
    sensitive_missed: usize,
}

#[test]
fn columns_are_understood() {
    let mut scores: BTreeMap<String, Score> = BTreeMap::new();
    let mut leaked = Vec::new();
    for ((set, source), (labels, rows)) in sources() {
        let proposal = suggest(&rows, None);
        let score = scores.entry(set.clone()).or_default();
        for (label, s) in labels.iter().zip(&proposal.columns) {
            assert_eq!(label.column, s.path);
            let given = Some(s.target).filter(|t| *t != Target::Ignore);
            let right = label.accepted.contains(&given);
            let sensitive = label.accepted[0].is_some_and(Target::is_sensitive);
            score.columns += 1;
            score.sensitive += usize::from(sensitive);
            let cell = match (right, s.confidence) {
                (true, _) if given.is_none() => &mut score.left,
                (true, Confidence::Sure) => &mut score.right,
                (true, Confidence::Doubtful) => &mut score.right_doubtful,
                (_, Confidence::None) => &mut score.missed,
                (false, Confidence::Sure) => &mut score.wrong,
                (false, Confidence::Doubtful) => &mut score.wrong_doubtful,
            };
            *cell += 1;
            if sensitive && given.is_none() {
                score.sensitive_missed += 1;
            }
            if sensitive && !right && given.is_some_and(|t| !t.is_sensitive()) {
                leaked.push(format!("{source}: {} as {:?}", s.path, s.target));
            }
            if sensitive {
                assert!(s.examples.is_empty() || !s.target.is_sensitive());
            }
            if !right {
                let wanted: Vec<&str> = label
                    .accepted
                    .iter()
                    .map(|t| t.map_or("none", Target::name))
                    .collect();
                println!(
                    "{set} {source}: {} is {}, {:?} {}",
                    s.path,
                    wanted.join("|"),
                    s.confidence,
                    s.target.name(),
                );
            }
        }
    }
    for (set, score) in &scores {
        println!("{set} {score:?}");
        let sure = score.right + score.wrong;
        assert!(score.wrong * 50 <= sure, "more than 2 % wrong: {set}");
        let good = score.right + score.right_doubtful + score.left;
        assert!(good * 100 >= score.columns * 85, "{set}");
    }
    assert!(
        leaked.is_empty(),
        "sensitive proposed as public: {leaked:#?}"
    );
}
