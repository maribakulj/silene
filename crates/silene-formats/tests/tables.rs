//! Tables as offices and web services give them, and as nobody should.

#![allow(clippy::unwrap_used)]

mod shared;

use shared::{data, mutate};
use silene_formats::{
    FileKind, ReadError, ReadSummary, detect,
    mapping::{apply, suggest},
    table::{Layout, Options, Row, inspect, read},
};
use std::{
    io::{Cursor, Write},
    ops::ControlFlow,
};

fn open(bytes: &[u8], name: &str) -> (Layout, Vec<Row>) {
    let kind = detect(bytes, name).unwrap_or_else(|| panic!("{name}"));
    let mut input = Cursor::new(bytes);
    let layout = inspect(&mut input, kind, &Options::default()).unwrap();
    let mut rows = Vec::new();
    let summary = read(&mut input, &layout, &mut |row| {
        rows.push(row);
        ControlFlow::Continue(())
    })
    .unwrap();
    assert_eq!(summary.read, rows.len());
    (layout, rows)
}

fn cell<'a>(row: &'a Row, name: &str) -> &'a str {
    let found = row.iter().find(|(n, _)| n == name);
    found.map_or("", |(_, values)| values[0].as_str())
}

/// Two title lines above the names, a first sheet that is not the table.
#[test]
fn one_inventory_in_four_formats() {
    let (xlsx, rows) = open(&data("table/inventaire.xlsx"), "inventaire.xlsx");
    assert_eq!(xlsx.sheet.as_deref(), Some("Inventaire"));
    assert_eq!(xlsx.sheets, ["Lisez-moi", "Inventaire"]);
    assert_eq!((xlsx.header_row, rows.len()), (2, 12));
    assert_eq!(cell(&rows[0], "Date d'acquisition"), "1996-03-05");
    assert_eq!(cell(&rows[0], "Hauteur (cm)"), "31.5");
    for (name, kind) in [("ods", FileKind::Ods), ("xls", FileKind::Xls)] {
        let name = format!("inventaire.{name}");
        let (layout, same) = open(&data(&format!("table/{name}")), &name);
        assert_eq!((layout.kind, layout.header_row), (kind, 2));
        assert_eq!(same, rows, "{name}");
    }
    let (csv, same) = open(&data("table/inventaire.csv"), "inventaire.csv");
    assert_eq!(csv.delimiter, Some(';'));
    assert_eq!(csv.encoding.as_deref(), Some("windows-1252"));
    assert_eq!((csv.header_row, same.len()), (2, 12));
    assert_eq!(csv.columns[..10], xlsx.columns[..10]);
    assert_eq!(cell(&same[0], "Matière"), "papier");

    let mapping = suggest(&xlsx.sample, None).mapping();
    let read = apply(&rows[0], &mapping);
    assert_eq!(read.record.id, "1996 2 14");
    assert_eq!(read.record.title().unwrap().value, "Fruits");
    // The place of storage is told of, not told.
    let said = serde_json::to_string(&read).unwrap();
    assert!(said.contains("Localisation") && !said.contains("Augustins"));
}

#[test]
fn text_in_any_encoding() {
    let table = "Numéro\tTitre\r\n1\t\"L’été, à\r\nl'ombre\"\r\n\r\n2\tŒuvre \"nue\"\r\n";
    let utf16 = |le: bool| -> Vec<u8> {
        let of = |u: u16| if le { u.to_le_bytes() } else { u.to_be_bytes() };
        table.encode_utf16().flat_map(of).collect()
    };
    let with_bom = [b"\xEF\xBB\xBF", table.as_bytes()].concat();
    let ansi = encoding_rs::WINDOWS_1252.encode(table).0.into_owned();
    for (bytes, encoding) in [
        (table.as_bytes().to_vec(), "UTF-8"),
        (with_bom, "UTF-8"),
        (utf16(true), "UTF-16LE"),
        (utf16(false), "UTF-16BE"),
        ([b"\xFF\xFE".to_vec(), utf16(true)].concat(), "UTF-16LE"),
        (ansi, "windows-1252"),
    ] {
        let (layout, rows) = open(&bytes, "export.txt");
        assert_eq!(layout.encoding.as_deref(), Some(encoding));
        assert_eq!(layout.columns, ["Numéro", "Titre"]);
        assert_eq!(rows.len(), 2);
        assert_eq!(cell(&rows[0], "Titre"), "L’été, à\r\nl'ombre");
        assert_eq!(cell(&rows[1], "Titre"), "Œuvre \"nue\"");
    }
    // A letter that is not UTF-8, long after the start.
    let mut late = "Titre;Auteur\n".to_owned() + &"été;x\n".repeat(60_000);
    late.push_str("fin;y\n");
    let mut late = late.into_bytes();
    late.extend(b"\xE9t\xE9;z\n");
    let (layout, _) = open(&late, "a.csv");
    assert_eq!(layout.encoding.as_deref(), Some("windows-1252"));
}

#[test]
fn names_of_columns_are_told_apart() {
    let (layout, rows) = open(b"Titre,,Titre,Auteur,Titre\na,b,c,d,e,f\n", "a.csv");
    assert_eq!(
        layout.columns,
        ["Titre", "column 2", "Titre (2)", "Auteur", "Titre (3)"]
    );
    assert_eq!(cell(&rows[0], "column 6"), "f");
}

#[test]
fn json_wherever_the_objects_are() {
    let object = r#"{"id":1,"titre":"A","auteur":{"nom":"B"},"mots":["x","y"],"vide":null}"#;
    for (text, path) in [
        (format!("[{object},{object}]"), Some("")),
        (format!("{object}\n{object}\n"), None),
        (
            format!(r#"{{"n":2,"facets":[{{"a":1}}],"data":{{"items":[{object},{object}]}}}}"#),
            Some("data/items"),
        ),
    ] {
        let (layout, rows) = open(text.as_bytes(), "a.json");
        assert_eq!(layout.path.as_deref(), path, "{text}");
        assert_eq!(layout.columns, ["auteur/nom", "id", "mots", "titre"]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0][2].1, ["x", "y"]);
        // Stopping early is not an error.
        let mut input = Cursor::new(text.as_bytes());
        let stopped = read(&mut input, &layout, &mut |_| ControlFlow::Break(()));
        assert_eq!(stopped.unwrap().read, 1);
    }
}

#[test]
fn xml_by_the_element_that_repeats() {
    let text = "<export date='2026'><entete><logiciel>X</logiciel></entete><objets>\
        <objet id='1'><titre>A</titre><auteur><nom>B</nom></auteur><mot>x</mot><mot>y</mot></objet>\
        <objet id='2'><titre>C</titre></objet></objets></export>";
    let (layout, rows) = open(text.as_bytes(), "a.xml");
    assert_eq!(layout.path.as_deref(), Some("export/objets/objet"));
    assert_eq!(layout.columns, ["@id", "titre", "auteur/nom", "mot"]);
    assert_eq!(rows[0][3].1, ["x", "y"]);
    assert_eq!(rows.len(), 2);
}

fn ods(content: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("content.xml", options).unwrap();
    zip.write_all(content.as_bytes()).unwrap();
    zip.finish().unwrap().into_inner()
}

fn read_ods(rows: &str) -> Result<Vec<Row>, ReadError> {
    let bytes = ods(&format!(
        "<d xmlns:t='urn:t'><t:table t:name='A'>{rows}</t:table></d>"
    ));
    let mut input = Cursor::new(bytes);
    let layout = inspect(&mut input, FileKind::Ods, &Options::default())?;
    let mut out = Vec::new();
    read(&mut input, &layout, &mut |row| {
        out.push(row);
        ControlFlow::Continue(())
    })?;
    Ok(out)
}

#[test]
fn a_small_file_cannot_become_a_large_one() {
    let header = "<t:table-row><t:table-cell><p>Titre</p></t:table-cell>\
        <t:table-cell><p>Auteur</p></t:table-cell></t:table-row>";
    // The empty end of every sheet LibreOffice writes.
    let rows = read_ods(&format!(
        "{header}<t:table-row><t:table-cell t:number-columns-repeated='2'><p>x</p></t:table-cell>\
         <t:table-cell t:number-columns-repeated='16382'/></t:table-row>\
         <t:table-row t:number-rows-repeated='1048574'>\
         <t:table-cell t:number-columns-repeated='16384'/></t:table-row>"
    ));
    assert_eq!(rows.unwrap().len(), 1);
    let long = format!(
        "<t:table-row t:number-rows-repeated='1000000'><t:table-cell><p>{}</p></t:table-cell></t:table-row>",
        "x".repeat(1_000_000)
    );
    for bomb in [
        "<t:table-row><t:table-cell t:number-columns-repeated='99999999'><p>x</p></t:table-cell></t:table-row>",
        "<t:table-row t:number-rows-repeated='99999999999'><t:table-cell><p>x</p></t:table-cell></t:table-row>",
        // A million times a million letters, under the limits of a row.
        &long,
    ] {
        let refused = read_ods(&format!("{header}{bomb}"));
        assert!(matches!(refused, Err(ReadError::TooLarge(_))), "{bomb}");
    }
    // A quote never closed, a million columns.
    let endless = "a,b\n1,\"".to_owned() + &"x\n".repeat(17 << 20);
    let wide = "a,".repeat(1_000_000);
    for bomb in [endless, wide] {
        let mut input = Cursor::new(bomb.as_bytes());
        let layout = inspect(&mut input, FileKind::Csv, &Options::default());
        assert!(layout.is_err());
    }
    let deep = "[".repeat(1_000_000);
    let mut input = Cursor::new(deep.as_bytes());
    assert!(inspect(&mut input, FileKind::Json, &Options::default()).is_err());
}

fn anything(bytes: &[u8], kind: FileKind) -> Result<ReadSummary, ReadError> {
    let mut input = Cursor::new(bytes);
    let layout = inspect(&mut input, kind, &Options::default())?;
    let mapping = suggest(&layout.sample, None).mapping();
    read(&mut input, &layout, &mut |row| {
        apply(&row, &mapping);
        ControlFlow::Continue(())
    })
}

#[test]
fn damaged_files_never_panic() {
    let json = br#"{"data":[{"id":1,"titre":"A","d":{"e":["x",2.5]}},{"id":2,"titre":"\u00e9"}]}"#;
    let xml = b"<a><b i='1'><c>x</c><d>1885</d></b><b><c>y &amp; z</c></b></a>";
    for (bytes, kind, rounds) in [
        (data("table/inventaire.csv"), FileKind::Csv, 300),
        (data("table/inventaire.xlsx"), FileKind::Xlsx, 200),
        (data("table/inventaire.xls"), FileKind::Xls, 2000),
        (data("table/inventaire.ods"), FileKind::Ods, 300),
        (json.to_vec(), FileKind::Json, 1000),
        (xml.to_vec(), FileKind::Xml, 1000),
    ] {
        mutate(&bytes, rounds, |damaged| {
            detect(damaged, "x");
            let _ = anything(damaged, kind);
        });
    }
}

/// Inside the compressed parts, where a change of the file's bytes is only a
/// bad checksum.
#[test]
fn damaged_sheets_never_panic() {
    for (name, kind, part) in [
        ("xlsx", FileKind::Xlsx, "xl/worksheets/sheet2.xml"),
        ("xlsx", FileKind::Xlsx, "xl/sharedStrings.xml"),
        ("xlsx", FileKind::Xlsx, "xl/styles.xml"),
        ("xlsx", FileKind::Xlsx, "xl/workbook.xml"),
        ("ods", FileKind::Ods, "content.xml"),
    ] {
        let bytes = data(&format!("table/inventaire.{name}"));
        let mut parts = Vec::new();
        let mut zip = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
        for i in 0..zip.len() {
            let mut file = zip.by_index(i).unwrap();
            let mut content = Vec::new();
            std::io::copy(&mut file, &mut content).unwrap();
            parts.push((file.name().unwrap().into_owned(), content));
        }
        let at = parts.iter().position(|(n, _)| n == part).unwrap();
        mutate(&parts[at].1.clone(), 100, |damaged| {
            let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
            let stored = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            for (i, (name, content)) in parts.iter().enumerate() {
                zip.start_file(name.as_str(), stored).unwrap();
                let content = if i == at { damaged } else { content };
                zip.write_all(content).unwrap();
            }
            let _ = anything(&zip.finish().unwrap().into_inner(), kind);
        });
    }
}

#[test]
fn a_row_of_very_many_fields_is_passed_over_without_delay() {
    let fields: String = (0..100_000).map(|n| format!("\"f{n}\":1,")).collect();
    let json = format!("[{{{fields}\"last\":1}},{{\"title\":\"A cup\"}}]");
    let fields: String = (0..100_000).map(|n| format!("<f{n}>1</f{n}>")).collect();
    let xml = format!("<all><one>{fields}</one><one><title>A cup</title></one></all>");
    for (text, kind) in [(json, FileKind::Json), (xml, FileKind::Xml)] {
        let begun = std::time::Instant::now();
        let read = anything(text.as_bytes(), kind).unwrap();
        assert_eq!((read.read, read.failed.len()), (1, 1), "{kind:?}");
        // It took four minutes when each name was looked for among the others.
        assert!(
            begun.elapsed().as_secs() < 60,
            "{kind:?} {:?}",
            begun.elapsed()
        );
    }
}

#[test]
fn the_words_around_an_element_are_read() {
    let xml = "<e><o><t>Vue de <i>Paris</i> le soir</t><a>Dupont<d>1900</d></a></o>\
        <o><t>Rome</t><a>Leroy</a></o></e>";
    let mut input = Cursor::new(xml.as_bytes());
    let layout = inspect(&mut input, FileKind::Xml, &Options::default()).unwrap();
    let mut rows = Vec::new();
    read(&mut input, &layout, &mut |row| {
        rows.push(row);
        ControlFlow::Continue(())
    })
    .unwrap();
    let cell = |name: &str| rows[0].iter().find(|(n, _)| n == name).unwrap().1.clone();
    assert_eq!(cell("t"), ["Vue de Paris le soir"]);
    assert_eq!(
        (cell("a"), cell("a/d")),
        (vec!["Dupont".to_owned()], vec!["1900".to_owned()])
    );
}

#[test]
fn the_lines_of_a_cell_stay_apart() {
    let rows = read_ods(
        "<t:table-row><t:table-cell><p>Titre</p></t:table-cell>\
         <t:table-cell><p>Auteur</p></t:table-cell></t:table-row>\
         <t:table-row><t:table-cell><p>Vue de Paris<line-break/>le soir</p></t:table-cell>\
         <t:table-cell><p>Anne<tab/>Dupont</p></t:table-cell></t:table-row>",
    );
    let row = &rows.unwrap()[0];
    assert_eq!(row[0].1, ["Vue de Paris\nle soir"]);
    assert_eq!(row[1].1, ["Anne Dupont"]);
}
