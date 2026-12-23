//! What a file is, by its content before its name.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    Lido,
    Marc,
    MarcXml,
    Ead,
    /// Dublin Core or MODS, alone or in an OAI-PMH answer.
    DublinCore,
    /// The export of the museums of France to Joconde, tagged or delimited.
    Joconde,
    Csv,
    Xlsx,
    Xls,
    Ods,
    Json,
    /// XML of no format known here: read as a table.
    Xml,
    Image,
    /// The XMP file beside a photograph.
    Sidecar,
    Zip,
}

/// `prefix` is the start of the file, 64 KB being plenty. `None` when Silene
/// does not read it.
pub fn detect(prefix: &[u8], filename: &str) -> Option<FileKind> {
    let name = filename.to_lowercase();
    let extension = name.rsplit_once('.').map_or("", |(_, e)| e);
    match prefix {
        [0xFF, 0xD8, 0xFF, ..] | [0x89, b'P', b'N', b'G', ..] => return Some(FileKind::Image),
        [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..] => return Some(FileKind::Image),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => {
            return Some(FileKind::Image);
        }
        [b'P', b'K', 3 | 5, 4 | 6, ..] => return Some(archive(prefix, extension)),
        [0xD0, 0xCF, 0x11, 0xE0, ..] => {
            // Old Office files of all kinds start the same.
            return (!matches!(extension, "doc" | "ppt" | "msg" | "mdb")).then_some(FileKind::Xls);
        }
        // The start of a PDF is text.
        [b'%', b'P', b'D', b'F', ..] => return None,
        _ if is_iso2709(prefix) => return Some(FileKind::Marc),
        _ => {}
    }
    let text = crate::table::decode_prefix(prefix)?;
    let text = text.trim_start();
    match text.chars().next()? {
        '<' => xml(text),
        '{' | '[' => Some(FileKind::Json),
        _ if crate::joconde::begins(text) => Some(FileKind::Joconde),
        _ => {
            let named = matches!(extension, "csv" | "tsv" | "tab");
            let unsaid = matches!(extension, "txt" | "");
            (named || (unsaid && crate::table::looks_tabular(text))).then_some(FileKind::Csv)
        }
    }
}

fn archive(prefix: &[u8], extension: &str) -> FileKind {
    let holds = |what: &[u8]| prefix.windows(what.len()).any(|w| w == what);
    if holds(b"opendocument.spreadsheet") {
        FileKind::Ods
    } else if holds(b"xl/") || extension == "xlsx" || extension == "xlsm" {
        FileKind::Xlsx
    } else if extension == "ods" {
        FileKind::Ods
    } else {
        FileKind::Zip
    }
}

fn is_iso2709(prefix: &[u8]) -> bool {
    let digits = |from: usize, to: usize| {
        prefix
            .get(from..to)
            .is_some_and(|d| d.iter().all(u8::is_ascii_digit))
    };
    digits(0, 5)
        && digits(12, 17)
        && prefix.get(24..27).is_some_and(|t| t.is_ascii())
        && prefix.contains(&0x1E)
}

fn xml(text: &str) -> Option<FileKind> {
    let mut rest = text;
    // The prolog, up to the first element.
    let root = loop {
        let at = rest.find('<')?;
        rest = &rest[at + 1..];
        if rest.starts_with('?') {
            rest = &rest[rest.find("?>")?..];
        } else if rest.starts_with("!--") {
            rest = &rest[rest.find("-->")?..];
        } else if rest.starts_with('!') {
            rest = &rest[rest.find('>')?..];
        } else {
            break rest;
        }
    };
    let name = root.split([' ', '>', '/', '\n', '\r', '\t']).next()?;
    let name = name.rsplit(':').next()?;
    let known = |marks: &[&str]| marks.iter().any(|m| text.contains(m));
    Some(match name {
        "lido" | "lidoWrap" => FileKind::Lido,
        "ead" => FileKind::Ead,
        "mods" | "modsCollection" | "dc" => FileKind::DublinCore,
        "xmpmeta" => FileKind::Sidecar,
        "RDF" if known(&["http://ns.adobe.com/xap/1.0/", "Iptc4xmp"]) => FileKind::Sidecar,
        "html" => return None,
        // Envelopes: what they hold tells.
        _ if known(&["http://www.lido-schema.org"]) => FileKind::Lido,
        _ if known(&[
            "http://www.loc.gov/MARC21/slim",
            "info:lc/xmlns/marcxchange",
        ]) =>
        {
            FileKind::MarcXml
        }
        "collection" | "record" if known(&["<leader", ":leader"]) => FileKind::MarcXml,
        _ if known(&["urn:isbn:1-931666-22-9", "ead3.archivists.org"]) => FileKind::Ead,
        _ if known(&[
            "http://www.openarchives.org/OAI/2.0/oai_dc/",
            "http://www.loc.gov/mods/v3",
        ]) =>
        {
            FileKind::DublinCore
        }
        _ => FileKind::Xml,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_wins_over_the_name() {
        for (content, name, want) in [
            (&b"\xFF\xD8\xFF\xE0.."[..], "a.csv", Some(FileKind::Image)),
            (
                b"00720cam a22002051  4500001001300000\x1e",
                "a.txt",
                Some(FileKind::Marc),
            ),
            (
                b"<?xml version='1.0'?><!-- x --><ead>",
                "a.csv",
                Some(FileKind::Ead),
            ),
            (b"<!DOCTYPE html><html>", "a.xml", None),
            (
                b"<lido:lidoWrap xmlns:lido='http://www.lido-schema.org'>",
                "",
                Some(FileKind::Lido),
            ),
            (b"<objets><objet>", "a.xml", Some(FileKind::Xml)),
            (b"  [{\"a\":1}]", "a.csv", Some(FileKind::Json)),
            (b"Titre;Auteur\nA;B\nC;D\n", "a.csv", Some(FileKind::Csv)),
            (b"Titre\tAuteur\nA\tB\n", "a.txt", Some(FileKind::Csv)),
            (
                b"REF\r\n01620000123\r\nINV\r\n2015.2.3\r\nDOMN\r\nsculpture\r\n//\r\n",
                "J_M0401-0001_2009-05-19.TXT",
                Some(FileKind::Joconde),
            ),
            (
                b"REF|MUSEO|DOMN|INV|STAT\n1|M0162|sculpture|2|don\n",
                "a.csv",
                Some(FileKind::Joconde),
            ),
            (b"REF\n12\nREF\n13\n", "a.txt", None),
            (b"Dear all, here is a letter.\n\nYours\n", "a.txt", None),
            (
                b"PK\x03\x04......[Content_Types].xml...xl/workbook.xml",
                "a.zip",
                Some(FileKind::Xlsx),
            ),
            (
                b"PK\x03\x04......photos/1.jpg",
                "a.zip",
                Some(FileKind::Zip),
            ),
            (b"%PDF-1.7", "a.csv", None),
            (b"\x00\x01\x02\x03\x00\x00", "a.csv", None),
            (b"", "a.csv", None),
        ] {
            let said = String::from_utf8_lossy(content);
            assert_eq!(detect(content, name), want, "{said} {name}");
        }
    }
}
