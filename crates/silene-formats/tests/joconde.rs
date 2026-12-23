//! The export to Joconde. The notices follow the examples of the ministry's
//! "Format et nomenclature de fichiers d'export vers Joconde", in both of its
//! versions (April 2021, June 2026).

#![allow(clippy::unwrap_used)]

mod shared;

use shared::{all, mutate, through};
use silene_formats::{
    FileKind, detect,
    joconde::{self, Exports},
};
use silene_model::*;
use std::io::Cursor;

const NAME: &str = "J_M0162-0001_2026-05-19.TXT";

const OF_2026: &str = "REF
M01620000123
MUSEO
M0162
DOMN
sculpture
INV
2015.2.3 ; D 12 (ancien numéro)
STAT
propriété de la commune;don manuel;Autun;musée Verger-Tarin
DENO
statue
APPL
grande baigneuse
AUTR
Thiébault Jean-Baptiste (1809-?) ; graveur ; Lacour Prosper (1805-1840) ; éditeur ; imprimeur
ECOL
France
LIEUX
France ; Nouvelle-Aquitaine ; Deux-Sèvres ; Niort (lieu d'exécution)#France ; Paris (lieu d'utilisation)
PERI
2e quart 19e siècle
MILL
1830 : date de début ; 1832 : date de fin
TECH
ivoire ; gravé#laiton ; argenté ; gravé#papier (bleu)
DESC
statue en marbre polychrome
sur un socle#de bois
DIMS
H. 155 ; L. 55.5
DECV
France, Rouen (lieu de découverte) ; fouilles ; (Henriot Louis : découvreur)
LOCA
Autun ; musée Verger-Tarin
DACQ
1905 : date d'acquisition ; 1907 : entrée matérielle
APTN
Firmin-Didot (1950)
PHOT
© Patrice Schmidt
REFIM
RL_46-1-1.jpg;RL_46-1-1_v2.jpg
WWW
https://musee.example.org/oeuvres/12;voir le site
REDA
Durand Anne
NEUF
un champ ajouté depuis
//
REF
M01620005073
DOMN
sculpture
INV
2015.2.4
STAT
propriété de la commune
MUSEO
M0162
PERI
2e quart 16e siècle ; incertain
//
";

fn read(file: &str) -> (Vec<SourceRecord>, silene_formats::ReadSummary) {
    all(|sink| joconde::read(Cursor::new(file.as_bytes()), &mut Exports::default(), sink)).unwrap()
}

/// One notice, its fields given as "TAG content".
fn notice(fields: &[&str]) -> Record {
    let mut file = "REF\n1\nMUSEO\nM0162\nDOMN\npeinture\n".to_owned();
    for field in fields {
        let (tag, value) = field.split_once(' ').unwrap();
        file.push_str(&format!("{tag}\n{value}\n"));
    }
    file.push_str("//\n");
    let (mut records, _) = read(&file);
    assert_eq!(records.len(), 1);
    records.remove(0).record
}

fn labels(concepts: &[Concept]) -> Vec<&str> {
    concepts
        .iter()
        .map(|c| c.labels[0].value.as_str())
        .collect()
}

fn event(record: &Record, kind: EventKind) -> &Event {
    record.events.iter().find(|e| e.kind == kind).unwrap()
}

fn years(date: &DateSpan) -> (Option<i32>, Option<i32>) {
    (
        date.begin.as_ref().map(|p| p.year),
        date.end.as_ref().map(|p| p.year),
    )
}

fn makers(record: &Record, kind: EventKind) -> Vec<(&str, Role)> {
    let all = event(record, kind).participations.iter();
    all.map(|p| (p.agent.first_name().unwrap(), p.role))
        .collect()
}

#[test]
fn a_tagged_file_is_read_whole() {
    for file in [OF_2026.to_owned(), OF_2026.replace('\n', "\r\n")] {
        assert_eq!(detect(file.as_bytes(), NAME), Some(FileKind::Joconde));
        let (records, summary) = read(&file);
        assert_eq!((records.len(), summary.failed.len()), (2, 0));
        let source = &records[0];
        let r = &source.record;
        assert_eq!((r.id.as_str(), r.domain), ("M01620000123", Domain::Museum));
        let numbers: Vec<_> = r
            .identifiers
            .iter()
            .map(|i| (i.value.as_str(), i.kind))
            .collect();
        assert_eq!(
            numbers,
            [
                ("2015.2.3", IdentifierKind::Inventory),
                ("D 12", IdentifierKind::Other)
            ]
        );
        assert_eq!(labels(&r.types), ["sculpture", "statue"]);
        assert_eq!(r.titles[0].text.value, "grande baigneuse");
        assert_eq!(r.titles[0].kind, TitleKind::Preferred);

        assert_eq!(
            makers(r, EventKind::Production),
            [("Thiébault Jean-Baptiste", Role::Creator)]
        );
        assert_eq!(
            makers(r, EventKind::Publication),
            [("Lacour Prosper", Role::Publisher)]
        );
        let lacour = &event(r, EventKind::Publication).participations[0];
        assert_eq!(
            lacour.role_label.as_ref().unwrap().labels[0].value,
            "éditeur, imprimeur"
        );
        assert_eq!(years(lacour.agent.birth.as_ref().unwrap()).0, Some(1805));
        assert_eq!(years(lacour.agent.death.as_ref().unwrap()).0, Some(1840));

        let made = event(r, EventKind::Production);
        assert_eq!(years(made.date.as_ref().unwrap()), (Some(1830), Some(1832)));
        // Where it served is told apart from where it was made.
        assert_eq!(
            made.places[0].names[0].value,
            "France, Nouvelle-Aquitaine, Deux-Sèvres, Niort"
        );
        assert_eq!(made.places.len(), 1);
        assert_eq!(
            event(r, EventKind::Use).places[0].names[0].value,
            "France, Paris"
        );
        assert_eq!(labels(&made.cultures), ["France", "2e quart 19e siècle"]);
        assert_eq!(labels(&r.materials), ["ivoire", "laiton", "papier (bleu)"]);
        assert_eq!(labels(&r.techniques), ["gravé", "argenté"]);
        assert!(r.notes.iter().any(|n| {
            n.kind == NoteKind::Description
                && n.text.value == "statue en marbre polychrome\nsur un socle\nde bois"
        }));
        assert_eq!(
            r.holder.as_ref().unwrap().first_name(),
            Some("Autun, musée Verger-Tarin")
        );
        let entry = event(r, EventKind::Acquisition);
        assert_eq!(years(entry.date.as_ref().unwrap()).0, Some(1905));
        let media: Vec<_> = r.media.iter().map(|m| (m.url.as_str(), m.kind)).collect();
        assert_eq!(
            media,
            [
                ("RL_46-1-1.jpg", MediaKind::LocalFile),
                ("RL_46-1-1_v2.jpg", MediaKind::LocalFile),
                ("https://musee.example.org/oeuvres/12", MediaKind::Page),
            ]
        );
        let told = |tag: &str| source.unread.iter().any(|u| format!("{u:?}").contains(tag));
        assert!(told("NEUF") && told("WWW"));

        let second = &records[1].record;
        let date = event(second, EventKind::Production).date.as_ref().unwrap();
        assert_eq!(date.certainty, Certainty::Uncertain);
        assert_eq!(years(date), (Some(1526), Some(1550)));
        assert!(second.titles.is_empty());
    }
}

/// What tells of people, of finds and of the staff waits for the operator.
#[test]
fn what_is_sensitive_is_withheld() {
    use silene_policy::{Context, Policy};
    let (records, _) = read(OF_2026);
    let source = records.into_iter().next().unwrap();
    let policy = Policy {
        unknown_visibility_is_public: true,
        ..Policy::proposed(Domain::Museum)
    };
    let context = Context {
        today: Point::year(2026),
    };
    let public = policy.apply(source, &context).published().unwrap();
    let shown = serde_json::to_string(&public).unwrap();
    assert!(shown.contains("statue"), "{shown}");
    for hidden in [
        "Firmin-Didot",
        "Henriot",
        "fouilles",
        "Durand",
        "ajouté depuis",
    ] {
        assert!(!shown.contains(hidden), "{hidden} in {shown}");
    }
}

#[test]
fn authors_in_both_writings() {
    let names = |value: &str| {
        let record = notice(&[&format!("AUTR {value}")]);
        let made = event(&record, EventKind::Production);
        let all = made.participations.iter();
        all.map(|p| {
            let said = p.role_label.as_ref().map(|c| c.labels[0].value.clone());
            let name = p.agent.first_name().unwrap().to_owned();
            (name, p.role, said.unwrap_or_default(), p.attribution)
        })
        .collect::<Vec<_>>()
    };
    let is = |name: &str, role, said: &str, attribution| {
        (name.to_owned(), role, said.to_owned(), attribution)
    };
    use Attribution::*;
    assert_eq!(
        names("PETIT Victor (dessinateur, graveur) ; DUPONT Jean (photographe)"),
        [
            is(
                "PETIT Victor",
                Role::Creator,
                "dessinateur, graveur",
                Direct
            ),
            is("DUPONT Jean", Role::Photographer, "photographe", Direct),
        ]
    );
    assert_eq!(
        names("Henner Jean-Jacques (1829-1905) ; Poussin Nicolas (1594-1665) ; d'après"),
        [
            is("Henner Jean-Jacques", Role::Creator, "", Direct),
            is("Poussin Nicolas", Role::Creator, "", After),
        ]
    );
    assert_eq!(
        names("Vouet Simon (1590-1649) (attribué à)"),
        [is("Vouet Simon", Role::Creator, "", AttributedTo)]
    );
    assert_eq!(names("anonyme"), [is("anonyme", Role::Creator, "", Direct)]);
}

#[test]
fn titles_and_dates() {
    let r = notice(&[
        "TITR Adieux d'un guerrier : autre titre ; Tancrède et Herminie : ancien titre ; Rouen : le port",
        "MILL 1617 : vers",
    ]);
    let titles: Vec<_> = r
        .titles
        .iter()
        .map(|t| (t.text.value.as_str(), t.kind))
        .collect();
    assert_eq!(
        titles,
        [
            ("Adieux d'un guerrier", TitleKind::Preferred),
            ("Tancrède et Herminie", TitleKind::Former),
            ("Rouen : le port", TitleKind::Alternative),
        ]
    );
    let date = event(&r, EventKind::Production).date.clone().unwrap();
    assert!(date.approximate);
    assert_eq!(date.display.unwrap().value, "1617 : vers");
    let date = |field: &str| {
        let record = notice(&[field]);
        let date = event(&record, EventKind::Production).date.clone();
        years(&date.unwrap())
    };
    assert_eq!(date("MILL 1850-1860"), (Some(1850), Some(1860)));
    assert_eq!(
        date("PERI 2e quart 18e siècle ; 3e quart 18e siècle"),
        (Some(1726), Some(1775))
    );
}

/// The count of the pieces of a set is not a kind of object.
#[test]
fn a_set_and_its_pieces() {
    let r = notice(&["DENO service à thé ; tasse ; 6 ; soucoupe (6)"]);
    assert_eq!(
        labels(&r.types),
        ["peinture", "service à thé", "tasse", "soucoupe"]
    );
    assert!(r.notes.iter().any(|n| n.text.value.contains("tasse ; 6")));
}

/// "M016207_2004-03-1_P.JPG,DS1,,2004-03-1.jpg"
#[test]
fn pictures_of_the_first_exports() {
    let r = notice(&["REFIM M016_P.JPG,DS1,,2004-03-1.jpg;M017_P.JPG,DS1,,"]);
    let names: Vec<_> = r.media.iter().map(|m| m.url.as_str()).collect();
    assert_eq!(names, ["2004-03-1.jpg", "M017_P.JPG"]);
}

/// A content in capitals is not a field, a line too many is not either.
#[test]
fn what_looks_like_a_field() {
    let (records, _) = read(
        "REF\n1\nDOMN\npeinture\nTITR\nARMAN\nAUTR\nCESAR\nPERI\n\nTECH\nbois\n\n//\n//\nREF\n2\nINV\n3\n",
    );
    assert_eq!(records.len(), 2);
    let r = &records[0].record;
    assert_eq!(r.titles[0].text.value, "ARMAN");
    assert_eq!(makers(r, EventKind::Production), [("CESAR", Role::Creator)]);
    assert_eq!(labels(&r.materials), ["bois"]);
}

#[test]
fn a_notice_without_reference_is_told() {
    let (records, summary) =
        read("REF\n1\nINV\n3\nDOMN\nbijou\n//\nINV\n4\nDOMN\nbijou\n//\nREF\n5\nINV\n6\n//\n");
    assert_eq!(records.len(), 2);
    assert_eq!(summary.failed.len(), 1);
    assert_eq!(summary.failed[0].0, 2);
}

/// The specification's own update: two fields emptied, one changed.
#[test]
fn an_update_completes_what_was_exported_before() {
    let update = "REF\nM01620000123\nREFMIS\nM01620000123\nMUSEO\nM0162\nDOMN\nsculpture\n\
                  INV\n2015.2.3\nSTAT\npropriété de la commune\nTECH\nmarbre ; polychrome\n\
                  DESC\n\nCOMM\n\n//\n";
    let files = [OF_2026, update];
    let mut exports = Exports::default();
    for file in files {
        exports.look(Cursor::new(file)).unwrap();
    }
    let mut read = |file: &str| {
        let read = |sink: silene_formats::Sink| {
            joconde::read(Cursor::new(file.as_bytes()), &mut exports, sink)
        };
        all(read).unwrap().0
    };
    let first = read(files[0]).remove(0).record;
    let described = |r: &Record| r.notes.iter().any(|n| n.kind == NoteKind::Description);
    assert!(described(&first));
    let second = read(files[1]).remove(0).record;
    assert_eq!(second.id, first.id);
    assert_eq!(labels(&second.materials), ["marbre", "polychrome"]);
    assert!(!described(&second));
    assert_eq!(second.titles, first.titles);
    assert_eq!(second.media.len(), first.media.len());
    assert_eq!(second.dimensions, first.dimensions);
}

#[test]
fn the_delimited_form_says_the_same() {
    for (mark, start) in [("|", ""), ("\t", "\u{feff}")] {
        let file = format!(
            "{start}REF|MUSEO|DOMN|INV|STAT|AUTR|TITR\n\
             M01|M0162|dessin|12|propriété de l'Etat;achat|PETIT Victor (graveur)|Le port\n\
             M02|M0162|dessin|13|propriété de l'Etat;achat||\n"
        )
        .replace('|', mark);
        assert_eq!(detect(file.as_bytes(), "a.txt"), Some(FileKind::Joconde));
        let (records, _) = read(&file);
        assert_eq!(records.len(), 2);
        let r = &records[0].record;
        assert_eq!(r.titles[0].text.value, "Le port");
        assert_eq!(
            makers(r, EventKind::Production),
            [("PETIT Victor", Role::Creator)]
        );
    }
}

/// Older software writes in the character set of Windows.
#[test]
fn an_older_character_set() {
    let mut file = b"REF\r\n1\r\nINV\r\n2\r\nDOMN\r\nc\xe9ramique\r\n".to_vec();
    file.extend(b"DESC\r\nterre cuite vernie, d\xe9cor \xe0 l'oiseau\r\n//\r\n");
    assert_eq!(detect(&file, NAME), Some(FileKind::Joconde));
    let (records, _) =
        all(|sink| joconde::read(Cursor::new(&file), &mut Exports::default(), sink)).unwrap();
    assert_eq!(labels(&records[0].record.types), ["céramique"]);
}

#[test]
fn damaged_files_never_panic() {
    mutate(OF_2026.as_bytes(), 2000, |damaged| {
        detect(damaged, NAME);
        through(|sink| joconde::read(Cursor::new(damaged), &mut Exports::default(), sink));
    });
}
