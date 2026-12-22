//! How well the columns of real and constructed exports are understood.

#![allow(clippy::unwrap_used)]

mod shared;

use shared::data;
use silene_formats::{
    mapping::{Column, Confidence, Mapping, Suggestion, Target, apply, suggest},
    table::Row,
};
use silene_model::{Certainty, IdentifierKind, SourceRecord, Visibility};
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

/// What each set gives: at least so many columns right, at most so many wrong
/// as sure. F was kept aside: the others served to write the dictionary.
const REACHED: [(&str, usize, usize); 6] = [
    ("A", 133, 0),
    ("B", 347, 0),
    ("C", 179, 0),
    ("D", 184, 0),
    ("E", 712, 8),
    ("F", 607, 17),
];

#[derive(Default, Debug)]
struct Score {
    columns: usize,
    /// That may say what is public: a person answers for them.
    asked: usize,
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
            score.asked += usize::from(s.asked);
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
                println!("{set} {source}: {} left alone", s.path);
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
        let (_, good, wrong) = REACHED.iter().find(|(name, ..)| name == set).unwrap();
        let right = score.right + score.right_doubtful + score.left;
        assert!(right >= *good, "{set}: {right} right, not {good}");
        assert!(
            score.wrong <= *wrong,
            "{set}: {} wrong as sure",
            score.wrong
        );
    }
    assert!(
        leaked.is_empty(),
        "sensitive proposed as public: {leaked:#?}"
    );
}

fn column(name: &str, values: &[&str]) -> Suggestion {
    let row = |v: &&str| vec![(name.to_owned(), vec![(*v).to_owned()])];
    let rows: Vec<Row> = values.iter().map(row).collect();
    suggest(&rows, None).columns.remove(0)
}

#[test]
fn what_may_say_who_sees_a_record_is_asked() {
    let yes_no = &["oui", "non", "", "oui"][..];
    // The name, the values, what is proposed, the values ticked beforehand.
    let cases: [(&str, &[&str], Target, &[&str]); 24] = [
        ("Web", yes_no, Target::Visibility, &[]),
        ("Site web", yes_no, Target::Visibility, &[]),
        ("Status", &["x", ""], Target::Visibility, &[]),
        ("Statut", &["1", "0"], Target::Visibility, &[]),
        ("fiche/status", &["true", "false"], Target::Visibility, &[]),
        (
            "Statut",
            &["Publié", "Brouillon"],
            Target::Visibility,
            &["Publié"],
        ),
        (
            "Status",
            &["draft", "published"],
            Target::Visibility,
            &["published"],
        ),
        (
            "Colonne1",
            &["online", "offline"],
            Target::Visibility,
            &["online"],
        ),
        (
            "Accès",
            &["public", "interne"],
            Target::Visibility,
            &["public"],
        ),
        (
            "État",
            &["publié", "brouillon"],
            Target::Visibility,
            &["publié"],
        ),
        ("Publié", yes_no, Target::Visibility, &["oui"]),
        // "Yes" hides.
        ("Non publié", yes_no, Target::Visibility, &[]),
        ("Confidentiel", yes_no, Target::Visibility, &[]),
        ("Embargo", &["yes", "no"], Target::Visibility, &[]),
        ("itemSuppressed", &["0", "1"], Target::Visibility, &[]),
        ("unpublished", &["false", "true"], Target::Visibility, &[]),
        // Not on their values alone, but asked.
        ("Encadré", yes_no, Target::Ignore, &[]),
        ("Numérisé", &["x"], Target::Ignore, &[]),
        ("Exposé", yes_no, Target::OnDisplay, &[]),
        ("Exposé", &["0", "1"], Target::OnDisplay, &[]),
        ("Is Public Domain", &["True", "False"], Target::Licence, &[]),
        ("Titre", &["oui", "non"], Target::Title, &[]),
        ("Image", yes_no, Target::Image, &[]),
        ("Droits", yes_no, Target::Rights, &[]),
    ];
    for (name, values, target, public) in cases {
        let s = column(name, values);
        assert!(s.asked && s.confidence != Confidence::Sure, "{s:?}");
        assert_eq!(s.target, target, "{name}");
        assert_eq!(s.public_values, public, "{name}");
    }
    let plain: [(&str, &[&str]); 6] = [
        ("Langue", &["no", "si"]),
        ("Hauteur", &["1", "0"]),
        ("Titre", &["Oui", "Le Havre", "Non lieu"]),
        ("Assuré", &["Violon", "non"]),
        ("Date", &["1901", "1902"]),
        ("Web", &["", ""]),
    ];
    for (name, values) in plain {
        let s = column(name, values);
        assert!(!s.asked && s.target != Target::Visibility, "{s:?}");
    }
}

#[test]
fn a_sensitive_name_stays_so_in_company() {
    let names = [
        "Prix d'achat",
        "Valeur d'assurance",
        "Localisation",
        "Emplacement en réserve",
        "Donateur",
        "Nom du donateur",
        "Adresse",
        "Téléphone",
        "Emprunteur",
        "Commentaire",
        "État de conservation",
        "Versicherungswert",
        "Kaufpreis",
        "Standort",
        "Leihgeber",
        "Bemerkungen",
        "Insurance value",
        "Purchase price",
        "Current location",
        "Borrower",
        "Donor",
        "Vendedor",
        "Precio",
        "Ubicación",
        "Prestatore",
        "Prezzo",
        "Collocazione deposito",
        "Eigenaar",
        "Standplaats",
        "Verzekerde waarde",
        "Créé par",
        "Modifié par",
        "Legs",
    ];
    let forms = [
        "{}",
        "{} 2",
        "{} (texte)",
        "{} de l'objet",
        "Titre {}",
        "Date {}",
        "{} du musée",
        "Musée - {}",
        "{} code",
        "Type {}",
        "{} original",
        "Note {}",
        "Numéro {}",
        "{} xyz",
    ];
    for name in names {
        for form in forms {
            let path = form.replace("{}", name);
            let s = column(
                &path,
                &["Durand et fils, rue de la Paix", "Martin", "Petit"],
            );
            assert!(s.target.is_sensitive(), "{path}: {:?}", s.target);
            assert!(s.examples.is_empty(), "{path}");
        }
    }
}

#[test]
fn what_says_who_sees_is_asked_in_company() {
    let names = [
        "Publié",
        "Diffusion",
        "Visible",
        "En ligne",
        "Mise en ligne",
        "Publiable",
        "Communicable",
        "Visibility",
        "Published",
        "Freigabe",
        "Sichtbar",
        "Publicado",
        "Visibilité",
        "Public",
    ];
    let forms = [
        "{}",
        "{} 2",
        "Date de {}",
        "Niveau de {}",
        "Titre {}",
        "{} code",
        "Code {}",
        "Type de {}",
        "{} du musée",
        "Auteur {}",
        "Image {}",
        "{} xyz",
        "Note {}",
    ];
    for name in names {
        for form in forms {
            let path = form.replace("{}", name);
            let s = column(&path, &["tout le monde", "restreint", "à voir"]);
            // "Date de published" is the date of a book.
            let dated = s.target == Target::PublicationDate;
            assert!(s.asked || dated || s.target.is_sensitive(), "{path}");
        }
    }
}

#[test]
fn a_column_of_people_is_not_taken_for_a_title() {
    let people = [
        "Jeanne Marie Durand",
        "Paul Henri Martin",
        "Anne de La Tour",
    ];
    let s = column("Xyz", &people);
    assert_eq!((s.target, s.confidence), (Target::Ignore, Confidence::None));
}

#[test]
fn a_wide_table_is_read_at_once() {
    let name = |i: usize| format!("Numéro et désignation complémentaire de la zone {i}");
    let row = |r: usize| (0..200).map(move |i| (name(i), vec![format!("valeur {r} de {i}")]));
    let rows: Vec<Row> = (0..200).map(|r| row(r).collect()).collect();
    let start = std::time::Instant::now();
    assert_eq!(suggest(&rows, None).columns.len(), 200);
    println!("200 columns: {:?}", start.elapsed());
    assert!(start.elapsed().as_secs() < 10);
}

#[test]
fn a_yes_opens_only_under_its_own_column() {
    let reading = |web: &[&str], secret: &[&str], shared: &[&str]| {
        let own = |values: &[&str]| Column {
            public_values: values.iter().map(|v| (*v).to_owned()).collect(),
            ..Target::Visibility.into()
        };
        let columns = [("Publié", own(web)), ("Confidentiel", own(secret))];
        let mapping = Mapping {
            public_values: shared.iter().map(|v| (*v).to_owned()).collect(),
            columns: columns.map(|(n, c)| (n.to_owned(), c)).into(),
            ..Mapping::default()
        };
        let see = |published: &str, secret: &str| {
            let cell = |n: &str, v: &str| (n.to_owned(), vec![v.to_owned()]);
            let row = vec![cell("Publié", published), cell("Confidentiel", secret)];
            apply(&row, &mapping).visibility == Visibility::Public
        };
        [("oui", "non"), ("oui", "oui"), ("non", "non")].map(|(p, s)| see(p, s))
    };
    assert_eq!(reading(&["oui"], &["non"], &[]), [true, false, false]);
    // One list for two columns opens nothing.
    assert_eq!(reading(&[], &[], &["oui"]), [false; 3]);
    assert_eq!(reading(&["oui"], &[], &["oui"]), [false; 3]);
}

/// One row whose columns are the targets, read.
fn row(cells: &[(Target, &str)]) -> SourceRecord {
    let column = |t: &Target| (t.name().to_owned(), Column::from(*t));
    let mapping = Mapping {
        columns: cells.iter().map(|(t, _)| column(t)).collect(),
        ..Mapping::default()
    };
    let row: Row = cells
        .iter()
        .map(|(t, v)| (t.name().to_owned(), vec![(*v).to_owned()]))
        .collect();
    apply(&row, &mapping)
}

#[test]
fn a_figure_that_may_be_two_is_none() {
    for (given, want) in [
        ("1,200 mm", None),
        ("12,500", None),
        ("31,5 cm", Some(31.5)),
        ("0,125 m", Some(0.125)),
        ("10.125 in", Some(10.125)),
    ] {
        let read = row(&[(Target::Height, given)]);
        assert_eq!(read.record.dimensions[0].value, want, "{given}");
        let shown = read.record.dimensions[0].display.as_ref().unwrap();
        assert!(shown.value.starts_with(given));
    }
}

#[test]
fn a_number_of_the_house_is_no_isbn() {
    for (given, want) in [
        ("1987004515", IdentifierKind::Other),
        ("1987-0043", IdentifierKind::Other),
        ("ISBN 0801486394", IdentifierKind::Isbn),
        ("9782070360024", IdentifierKind::Isbn),
        ("ark:/12148/cb1", IdentifierKind::Ark),
    ] {
        let read = row(&[(Target::OtherIdentifier, given)]);
        assert_eq!(read.record.identifiers[0].kind, want, "{given}");
    }
}

#[test]
fn metres_are_not_degrees() {
    let cells = |x, y| [(Target::Latitude, y), (Target::Longitude, x)];
    let placed = |x, y| {
        let read = row(&cells(x, y));
        let found = read.record.events.iter().any(|e| !e.places.is_empty());
        (found, read.sensitive.is_empty())
    };
    assert_eq!(placed("2,3522", "48.8566"), (true, true));
    assert_eq!(placed("652469", "6862035"), (false, false));
}

#[test]
fn a_date_in_two_columns_keeps_its_doubt() {
    let date = |begin, end| {
        let read = row(&[
            (Target::CreationDateBegin, begin),
            (Target::CreationDateEnd, end),
        ]);
        read.record.events[0].date.clone().unwrap()
    };
    assert!(date("vers 1850", "1860").approximate);
    assert_eq!(date("1850", "1860 ?").certainty, Certainty::Uncertain);
    assert!(!date("1850", "1860").approximate);
}
