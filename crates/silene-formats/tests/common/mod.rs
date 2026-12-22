#![allow(dead_code)]

use silene_formats::{ReadError, ReadSummary, Sink, Site};
use silene_model::*;
use silene_policy::{Context, Field, Policy, Published};
use std::ops::ControlFlow;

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

/// Damages `sound` in `rounds` repeatable ways and hands each result to `read`,
/// which only has to come back.
pub fn mutate(sound: &[u8], rounds: u32, mut read: impl FnMut(&[u8])) {
    let mut state = 0x9E37_79B9_7F4A_7C15_u64 ^ sound.len() as u64;
    let mut next = |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % below.max(1) as u64) as usize
    };
    for _ in 0..rounds {
        let mut bytes = sound.to_vec();
        for _ in 0..=next(6) {
            let at = next(bytes.len());
            match next(5) {
                0 => bytes.truncate(at),
                1 => {
                    let to = (at + next(64)).min(bytes.len());
                    bytes.drain(at..to);
                }
                2 => {
                    let to = (at + next(64)).min(bytes.len());
                    let piece = bytes[at..to].to_vec();
                    let into = next(bytes.len());
                    bytes.splice(into..into, piece);
                }
                3 if at < bytes.len() => bytes[at] = [0, 0xFF, 0x7F, 0x80, b'<', b'9'][next(6)],
                _ if at < bytes.len() => bytes[at] ^= 1 << next(8),
                _ => {}
            }
        }
        read(&bytes);
    }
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
