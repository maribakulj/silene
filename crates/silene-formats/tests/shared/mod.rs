#![allow(dead_code, unused_imports)]

mod damage;

pub use damage::mutate;
use silene_formats::{
    ReadError, ReadSummary, Sink, Site, crm, dc, ead, iiif, lido, linked_art, names, xml,
};
use silene_model::*;
use silene_policy::{Context, Field, Policy, Published};
use std::{
    cell::Cell,
    io::{Cursor, Write},
    ops::ControlFlow,
};

pub fn data(path: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/data/{path}", env!("CARGO_MANIFEST_DIR"))).expect(path)
}

/// Every record a reader gives.
pub fn all(
    read: impl FnOnce(Sink) -> Result<ReadSummary, ReadError>,
) -> Result<(Vec<SourceRecord>, ReadSummary), ReadError> {
    let mut out = Vec::new();
    let summary = read(&mut |r| {
        out.push(r);
        ControlFlow::Continue(())
    })?;
    assert_eq!(out.len(), summary.read);
    Ok((out, summary))
}

/// Through a policy that approves everything, as an operator could.
pub fn published(record: SourceRecord) -> Published {
    let policy = Policy {
        fields: Field::all().into_iter().collect(),
        unknown_visibility_is_public: true,
        ..Policy::default()
    };
    let context = Context {
        today: Point::year(2026),
    };
    let id = record.record.id.replace(['#', '/', ' '], "-");
    let public = policy.apply(record, &context).published();
    Published {
        id: format!("r-{id}"),
        source: "test".to_owned(),
        record: public.expect("published"),
        updated: "2026-12-22T00:00:00Z".to_owned(),
    }
}

pub fn site() -> Site {
    Site {
        base_url: "https://archives.example.org".to_owned(),
        name: "Archives & <Musée>".to_owned(),
    }
}

thread_local! {
    static DAMAGED: Cell<u32> = const { Cell::new(0) };
}

/// Reads all of it, then writes the first records in every format, whatever
/// the file held: what is written can be read. Only a campaign writes those of
/// every file, the ordinary tests those of one in ten.
pub fn through(read: impl FnOnce(Sink) -> Result<ReadSummary, ReadError>) {
    let policy = Policy {
        fields: Field::all().into_iter().collect(),
        unknown_visibility_is_public: true,
        ..Policy::default()
    };
    let context = Context {
        today: Point::year(2026),
    };
    let mut kept = Vec::new();
    let _ = read(&mut |record| {
        if kept.len() < 3 {
            kept.push(record);
        }
        ControlFlow::Continue(())
    });
    let nth = DAMAGED.replace(DAMAGED.get() + 1);
    if !nth.is_multiple_of(10) && std::env::var_os("SILENE_HOSTILE_SECONDS").is_none() {
        return;
    }
    for source in kept {
        let Some(record) = policy.apply(source, &context).published() else {
            continue;
        };
        let item = Published {
            id: names::public_id("test", &record.id),
            source: "test".to_owned(),
            record,
            updated: "2026-12-22T00:00:00Z".to_owned(),
        };
        let site = site();
        let mut aid = Vec::new();
        ead::write([(0, item.clone())], &site, &mut aid).unwrap();
        for document in [
            dc::write(&item, &site),
            lido::write(&item, &site),
            String::from_utf8(aid).unwrap(),
        ] {
            if let Err(e) = xml::parse(document.as_bytes()) {
                panic!("{e}: {document}");
            }
        }
        let lines = crm::ntriples(&item, &site);
        for triple in oxttl::NTriplesParser::new().for_slice(&lines) {
            triple.unwrap();
        }
        for triple in oxttl::TurtleParser::new().for_slice(&crm::turtle(&item, &site)) {
            triple.unwrap();
        }
        linked_art::object(&item, &site);
        linked_art::entities(&item, &site);
        iiif::manifest(&item, &site);
    }
}

/// Damages one part of an archive, where a change to the bytes of the whole is
/// only a bad checksum.
pub fn mutate_part(archive: &[u8], part: &str, rounds: u64, mut read: impl FnMut(&[u8])) {
    let mut parts = Vec::new();
    let mut zip = zip::ZipArchive::new(Cursor::new(archive)).unwrap();
    for i in 0..zip.len() {
        let mut file = zip.by_index(i).unwrap();
        let mut content = Vec::new();
        std::io::copy(&mut file, &mut content).unwrap();
        parts.push((file.name().unwrap().into_owned(), content));
    }
    let at = parts.iter().position(|(n, _)| n == part).unwrap();
    mutate(&parts[at].1, rounds, |damaged| {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (i, (name, content)) in parts.iter().enumerate() {
            zip.start_file(name.as_str(), stored).unwrap();
            let content = if i == at { damaged } else { content };
            zip.write_all(content).unwrap();
        }
        read(&zip.finish().unwrap().into_inner());
    });
}

/// Checks documents with `xmllint` against a schema of `SILENE_SCHEMAS`.
pub fn validate(schema: &str, documents: &[String]) {
    let schemas = std::env::var("SILENE_SCHEMAS").expect("SILENE_SCHEMAS");
    let folder = std::env::temp_dir().join(format!("silene-{schema}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    for (i, text) in documents.iter().enumerate() {
        let path = folder.join(format!("{i}.xml"));
        std::fs::write(&path, text).unwrap();
        let run = std::process::Command::new("xmllint")
            .args([
                "--noout",
                "--nonet",
                "--schema",
                &format!("{schemas}/{schema}"),
            ])
            .arg(&path)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&run.stderr);
        assert!(run.status.success(), "{said}\n{text:.3000}");
    }
    std::fs::remove_dir_all(&folder).unwrap();
}
