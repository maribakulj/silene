//! The photographs of a folder: small copies for the public, never the file
//! itself, its name nor its place.

use crate::connector::Connector;
use crate::failure::{Code, Failure};
use sha2::{Digest, Sha256};
use silene_formats::photo;
use silene_model::{Media, MediaKind, Record};
use silene_policy::PublicRecord;
use silene_store::{Picture, Reading, Store};
use std::sync::{Mutex, PoisonError};

const PREVIEW: u32 = 1600;
const THUMBNAIL: u32 = 400;

/// A scan may take hundreds of megabytes once decoded: one at a time.
static ONE: Mutex<()> = Mutex::new(());

/// The preview and the thumbnail.
fn copies(bytes: &[u8]) -> Result<(Vec<u8>, Vec<u8>), Failure> {
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let preview = photo::derive(bytes, PREVIEW)?;
    let thumbnail = photo::derive(&preview, THUMBNAIL)?;
    Ok((preview, thumbnail))
}

/// A photograph of a record, by the place it has in the folder.
pub(crate) struct Staged {
    id: String,
    name: String,
    hash: Vec<u8>,
}

fn is_local(media: &Media) -> bool {
    media.kind == MediaKind::LocalFile
}

/// Puts the addresses of the copies where the record names files. With how
/// many files could not be had.
pub(crate) fn stage(
    record: &mut Record,
    source: &str,
    store: &Store,
    connector: &dyn Connector,
) -> Result<(Vec<Staged>, u64), Failure> {
    let (mut staged, mut failed) = (Vec::new(), 0);
    if !record.media.iter().any(is_local) {
        return Ok((staged, failed));
    }
    let mut media = Vec::new();
    for one in std::mem::take(&mut record.media) {
        if !is_local(&one) {
            media.push(one);
            continue;
        }
        let bytes = match connector.picture(&one.url) {
            Ok(bytes) => bytes,
            Err(f) if f.code == Code::Cancelled => return Err(f),
            Err(_) => {
                failed += 1;
                continue;
            }
        };
        let hash = Sha256::digest(&bytes).to_vec();
        let id = store.media_id(source, &record.id, staged.len(), &hash)?;
        for (picture, kind) in [
            (Picture::Preview, MediaKind::Image),
            (Picture::Thumbnail, MediaKind::Thumbnail),
        ] {
            media.push(Media {
                url: picture.url(&id),
                kind,
                mime: Some("image/jpeg".to_owned()),
                label: one.label.clone(),
                ..Media::default()
            });
        }
        staged.push(Staged {
            id,
            name: one.url,
            hash,
        });
    }
    record.media = media;
    Ok((staged, failed))
}

fn cites(record: &PublicRecord, id: &str) -> bool {
    let own = |m: &Media| Picture::parse(&m.url).is_some_and(|(cited, _)| cited == id);
    record.media.iter().any(own)
}

/// Makes the copies the public record needs and the store lacks. Those that
/// cannot be made are given back.
pub(crate) fn make<'a>(
    staged: &'a [Staged],
    record: &PublicRecord,
    connector: &dyn Connector,
    reading: &mut Reading,
) -> Result<Vec<&'a Staged>, Failure> {
    let mut failed = Vec::new();
    for one in staged.iter().filter(|s| cites(record, &s.id)) {
        if reading.has_media(&one.id)? {
            continue;
        }
        let made = connector.picture(&one.name).and_then(|bytes| {
            if Sha256::digest(&bytes).as_slice() != one.hash {
                return Err(Code::FileChanging.into());
            }
            copies(&bytes)
        });
        match made {
            Ok((preview, thumbnail)) => reading.put_media(&one.id, &preview, &thumbnail)?,
            Err(f) if f.code == Code::Cancelled => return Err(f),
            Err(_) => failed.push(one),
        }
    }
    Ok(failed)
}

/// Takes a photograph that has no copies out of a record.
pub(crate) fn forget(record: &mut Record, missing: &[&Staged]) {
    record.media.retain(|m| {
        let cited = Picture::parse(&m.url).map(|(id, _)| id);
        !missing.iter().any(|s| cited == Some(s.id.as_str()))
    });
}

/// The first photograph of a record, small, for a preview.
pub(crate) fn thumbnail(record: &Record, connector: &dyn Connector) -> Option<Vec<u8>> {
    let first = record.media.iter().find(|m| is_local(m))?;
    let bytes = connector.picture(&first.url).ok()?;
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    photo::derive(&bytes, THUMBNAIL).ok()
}
