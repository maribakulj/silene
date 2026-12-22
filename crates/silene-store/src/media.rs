//! Pictures derived from an institution's own files, kept as files beside the
//! store: `silene.db.media/photos-ab/abcd….preview.jpg`.
//!
//! A picture is public as long as a published record cites it, and its file
//! goes when none does. The folder names the source, so that no source can
//! keep another one's picture alive by citing its address.

use crate::{
    Error, Reading, Result, Store,
    db::beside,
    names::{base32, is_source_key},
    staging,
};
use sha2::{Digest, Sha256};
use silene_model::Record;
use std::{
    collections::{BTreeSet, HashSet},
    fs::File,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

const ADDRESS: &str = "/media/";
/// 130 bits.
const ID_LENGTH: usize = 26;
const MAX_BYTES: usize = 32 * 1024 * 1024;

/// The two sizes a photograph is published in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Picture {
    Preview,
    Thumbnail,
}

impl Picture {
    pub const ALL: [Self; 2] = [Self::Preview, Self::Thumbnail];

    /// Its last name in an address, and on the disk.
    pub fn file(self) -> &'static str {
        match self {
            Self::Preview => "preview.jpg",
            Self::Thumbnail => "thumbnail.jpg",
        }
    }

    pub fn from_file(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.file() == name)
    }

    /// What a record cites (`Media.url`).
    pub fn url(self, id: &str) -> String {
        format!("{ADDRESS}{id}/{}", self.file())
    }

    /// The identifier and size named by an address of [`Self::url`].
    pub fn parse(url: &str) -> Option<(&str, Self)> {
        let (id, file) = url.strip_prefix(ADDRESS)?.split_once('/')?;
        let picture = Self::from_file(file)?;
        is_id(id).then_some((id, picture))
    }
}

/// Nothing else ever becomes a path.
fn is_id(id: &str) -> bool {
    id.len() == ID_LENGTH
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || (b'2'..=b'7').contains(&b))
}

/// The pictures a record cites here.
pub(crate) fn cited(record: &Record) -> BTreeSet<&str> {
    let urls = record.media.iter().map(|m| m.url.as_str());
    urls.filter_map(Picture::parse).map(|p| p.0).collect()
}

fn folder(root: &Path, source: &str, id: &str) -> PathBuf {
    root.join(format!("{source}-{}", id.get(..2).unwrap_or_default()))
}

fn file(root: &Path, source: &str, id: &str, picture: Picture) -> PathBuf {
    folder(root, source, id).join(format!("{id}.{}", picture.file()))
}

impl Store {
    /// Where the pictures are: to be copied with the database when a catalogue
    /// moves to another computer. [`Store::backup_to`] leaves them out, since a
    /// full reading makes them again.
    pub fn media_dir(&self) -> PathBuf {
        beside(&self.0.path, ".media")
    }

    /// The identifier of the `position`-th picture of a record. It changes with
    /// the original, and says nothing of it: the key never leaves the store.
    pub fn media_id(
        &self,
        source: &str,
        record_id: &str,
        position: usize,
        content_hash: &[u8],
    ) -> Result<String> {
        let key: Vec<u8> = self.read(|tx| {
            Ok(
                tx.query_row("SELECT value FROM meta WHERE key = 'media_key'", [], |r| {
                    r.get(0)
                })?,
            )
        })?;
        let mut hash = Sha256::new();
        for part in [
            key.as_slice(),
            source.as_bytes(),
            record_id.as_bytes(),
            &(position as u64).to_be_bytes(),
            content_hash,
        ] {
            hash.update((part.len() as u64).to_be_bytes());
            hash.update(part);
        }
        Ok(base32(&hash.finalize(), ID_LENGTH))
    }

    /// A picture, if a published record of its own source cites it.
    pub fn media(&self, id: &str, picture: Picture) -> Result<Option<Vec<u8>>> {
        if !is_id(id) {
            return Ok(None);
        }
        let sources: Vec<String> = self.read(|tx| {
            Ok(tx
                .prepare_cached(
                    "SELECT DISTINCT d.source FROM media m JOIN docs d USING (doc) WHERE m.id = ?1",
                )?
                .query_map([id], |r| r.get(0))?
                .collect::<Result<_, _>>()?)
        })?;
        for source in sources {
            match std::fs::read(file(&self.media_dir(), &source, id, picture)) {
                Ok(bytes) => return Ok(Some(bytes)),
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(None)
    }

    /// Removes those of `ids` that no published record of the source cites. A
    /// file that resists, being read on Windows, goes at the next opening.
    pub(crate) fn sweep(&self, source: &str, ids: &HashSet<String>) -> Result<()> {
        let root = self.media_dir();
        self.read(|tx| {
            let mut cited = tx.prepare_cached(CITED)?;
            for id in ids {
                if !cited.exists([id, source])? {
                    for picture in Picture::ALL {
                        let _ = std::fs::remove_file(file(&root, source, id, picture));
                    }
                }
            }
            Ok(())
        })
    }

    /// At opening: removes what a stopped program left, but the pictures of a
    /// reading that can be resumed.
    pub(crate) fn clean_media(&self) -> Result<()> {
        let folders = match std::fs::read_dir(self.media_dir()) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            other => other?,
        };
        for entry in folders {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some((source, _)) = name.rsplit_once('-').filter(|n| is_source_key(n.0)) else {
                continue;
            };
            let waiting = staging::media(&staging::path(&self.0.path, source));
            for inside in std::fs::read_dir(entry.path())? {
                let inside = inside?;
                let name = inside.file_name().to_string_lossy().into_owned();
                let Some(id) = name.get(..ID_LENGTH).filter(|id| is_id(id)) else {
                    continue;
                };
                let whole = Picture::ALL
                    .iter()
                    .any(|p| name.get(ID_LENGTH + 1..) == Some(p.file()));
                let cited = whole
                    && self.read(|tx| Ok(tx.prepare_cached(CITED)?.exists([id, source])?))?;
                if !cited && !(whole && waiting.contains(id)) {
                    let _ = std::fs::remove_file(inside.path());
                }
            }
            // Refused when something is left in it.
            let _ = std::fs::remove_dir(entry.path());
        }
        Ok(())
    }
}

const CITED: &str =
    "SELECT 1 FROM media m JOIN docs d USING (doc) WHERE m.id = ?1 AND d.source = ?2";

impl Reading {
    /// Whether these pictures are already here, made by an earlier reading or
    /// by this one: there is no need to derive them again.
    pub fn has_media(&mut self, id: &str) -> Result<bool> {
        let root = self.store.media_dir();
        let here = is_id(id)
            && Picture::ALL
                .iter()
                .all(|p| file(&root, &self.source, id, *p).is_file());
        if here {
            self.claim(id)?;
        }
        Ok(here)
    }

    /// Keeps the two JPEG sizes of a photograph. They are public once this
    /// reading is committed with a record that cites them, and not before.
    pub fn put_media(&mut self, id: &str, preview: &[u8], thumbnail: &[u8]) -> Result<()> {
        let jpeg = |b: &[u8]| b.starts_with(&[0xFF, 0xD8, 0xFF]) && b.len() <= MAX_BYTES;
        if !is_id(id) || !jpeg(preview) || !jpeg(thumbnail) {
            return Err(Error::BadRequest("not a derived picture".to_owned()));
        }
        self.claim(id)?;
        let root = self.store.media_dir();
        std::fs::create_dir_all(folder(&root, &self.source, id))?;
        for (picture, bytes) in [(Picture::Thumbnail, thumbnail), (Picture::Preview, preview)] {
            let path = file(&root, &self.source, id, picture);
            let part = beside(&path, ".part");
            let mut out = File::create(&part)?;
            out.write_all(bytes)?;
            // A checkpoint promises that they survive.
            out.sync_all()?;
            drop(out);
            std::fs::rename(&part, &path)?;
        }
        Ok(())
    }

    /// Notes that this reading may cite the picture: nothing else tells that
    /// its file is of use until the commit.
    fn claim(&mut self, id: &str) -> Result<()> {
        if self.media.contains(id) {
            return Ok(());
        }
        let staged = self.staged.as_ref().ok_or_else(crate::reading::closed)?;
        staged
            .prepare_cached("INSERT OR IGNORE INTO media (id) VALUES (?1)")?
            .execute([id])?;
        self.covered = false;
        self.media.insert(id.to_owned());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_read_strictly() {
        let id = "abcdefghijklmnopqrstuvwx27";
        for picture in Picture::ALL {
            assert_eq!(Picture::parse(&picture.url(id)), Some((id, picture)));
        }
        for bad in [
            "/media/abc/preview.jpg",
            "/media/abcdefghijklmnopqrstuvwx27/other.jpg",
            "/media/abcdefghijklmnopqrstuvwx27/preview.jpg/",
            "/media/ABCDEFGHIJKLMNOPQRSTUVWX27/preview.jpg",
            "/media/../../../../../../etc/pass/preview.jpg",
            "https://example.org/media/abcdefghijklmnopqrstuvwx27/preview.jpg",
        ] {
            assert_eq!(Picture::parse(bad), None, "{bad}");
        }
    }
}
