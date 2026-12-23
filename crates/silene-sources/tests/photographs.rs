//! A photographer's folder, from the files to the public. The photographs are
//! made here, with in each block what a camera, a software or a person puts
//! there.
#![allow(clippy::unwrap_used)]

mod common;
use common::{CANARY, quietly};
use exif::{Field, In, Rational, Tag, Value, experimental::Writer};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use silene_model::{Domain, MediaKind};
use silene_policy::{Field as Gate, Policy};
use silene_sources::config::{Connection, Kind, NoSecrets, Source};
use silene_sources::detect::{State, detect};
use silene_sources::schedule::Schedule;
use silene_sources::sync::{Report, Request, preview, sync};
use silene_store::{Picture, Query, Store};
use std::io::Cursor;
use std::path::{Path, PathBuf};

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let name = format!("silene-photos-{name}-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(path.join("catalogue")).unwrap();
        std::fs::create_dir_all(path.join("photos/clients Dupont")).unwrap();
        Self(path)
    }

    fn photos(&self) -> PathBuf {
        self.0.join("photos")
    }

    fn put(&self, name: &str, bytes: &[u8]) {
        let path = self.photos().join(name);
        std::fs::write(&path, bytes).unwrap();
        // Long settled.
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(old).unwrap();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn exif() -> Vec<u8> {
    let ascii = |s: &str| Value::Ascii(vec![s.as_bytes().to_vec()]);
    let whole = |num| Rational { num, denom: 1 };
    let angle = |parts: [u32; 3]| Value::Rational(parts.map(whole).to_vec());
    let fields = [
        (Tag::BodySerialNumber, ascii(CANARY)),
        (Tag::CameraOwnerName, ascii(CANARY)),
        (Tag::GPSLatitudeRef, ascii("N")),
        (Tag::GPSLatitude, angle([48, 51, 36])),
        (Tag::GPSLongitudeRef, ascii("E")),
        (Tag::GPSLongitude, angle([2, 21, 7])),
    ]
    .map(|(tag, value)| Field {
        tag,
        ifd_num: In::PRIMARY,
        value,
    });
    let mut writer = Writer::new();
    fields.iter().for_each(|f| writer.push_field(f));
    let mut out = Cursor::new(Vec::new());
    writer.write(&mut out, true).unwrap();
    [b"Exif\0\0".as_slice(), &out.into_inner()].concat()
}

/// A photograph with metadata in EXIF, IPTC and XMP.
fn photograph(title: &str, shade: u8) -> Vec<u8> {
    let points = RgbImage::from_fn(1700, 340, |x, _| Rgb([shade, (x / 8) as u8, 90]));
    let mut plain = Cursor::new(Vec::new());
    let image = DynamicImage::from(points);
    image.write_to(&mut plain, ImageFormat::Jpeg).unwrap();
    let plain = plain.into_inner();

    let note = format!("{CANARY} iptc");
    let mut iim = vec![0x1C, 2, 40];
    iim.extend((note.len() as u16).to_be_bytes());
    iim.extend(note.as_bytes());
    let mut iptc = b"Photoshop 3.0\x008BIM\x04\x04\0\0".to_vec();
    iptc.extend((iim.len() as u32).to_be_bytes());
    iptc.extend(iim);

    let xmp = format!(
        r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:p="http://ns.adobe.com/photoshop/1.0/" xmlns:core="http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/" p:Instructions="{CANARY} xmp"><dc:title><rdf:Alt><rdf:li xml:lang="fr">{title}</rdf:li></rdf:Alt></dc:title><core:CreatorContactInfo rdf:parseType="Resource"><core:CiEmailWork>{CANARY}@example.org</core:CiEmailWork></core:CreatorContactInfo></rdf:Description></rdf:RDF></x:xmpmeta>"#
    );
    let xmp = [b"http://ns.adobe.com/xap/1.0/\0", xmp.as_bytes()].concat();

    let mut out = plain[..2].to_vec();
    for (marker, content) in [(0xE1, exif()), (0xE1, xmp), (0xED, iptc)] {
        out.extend([0xFF, marker]);
        out.extend((content.len() as u16 + 2).to_be_bytes());
        out.extend(content);
    }
    out.extend(&plain[2..]);
    out
}

fn source(folder: &Folder) -> Source {
    let mut policy = Policy::proposed(Domain::Photo);
    policy.unknown_visibility_is_public = true;
    policy.fields.insert(Gate::Images);
    Source {
        key: "photos".to_owned(),
        name: "Photos".to_owned(),
        domain: Domain::Photo,
        connection: Connection::new(Kind::Folder, folder.photos().to_str().unwrap()),
        mapping: None,
        policy,
        schedule: Schedule::default(),
    }
}

fn run(store: &Store, source: &Source) -> Report {
    let request = Request {
        full: true,
        allow_shrink: Some(0),
        ..Request::default()
    };
    quietly(&NoSecrets, |a| {
        sync(store, source, a, request, &mut |_| ()).unwrap()
    })
}

/// Every byte Silene keeps: the database and the pictures. Windows lets nobody
/// read what is locked: the lock file, which is empty, and SQLite's "-shm",
/// which holds page numbers and no text.
fn kept(folder: &Path, out: &mut Vec<u8>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            kept(&path, out);
        } else if path.extension().is_some_and(|e| e == "lock") {
            assert_eq!(path.metadata().unwrap().len(), 0);
        } else if !path.to_string_lossy().ends_with("-shm") {
            out.extend(std::fs::read(path).unwrap());
        }
    }
}

fn has(bytes: &[u8], what: &str) -> bool {
    bytes.windows(what.len()).any(|w| w == what.as_bytes())
}

fn records(store: &Store) -> Vec<silene_policy::PublicRecord> {
    let query = Query {
        limit: 100,
        ..Query::default()
    };
    let hits = store.search(&query).unwrap().hits.into_iter();
    hits.map(|h| h.item.record).collect()
}

#[test]
fn nothing_of_a_photograph_escapes_but_what_was_agreed() {
    let folder = Folder::new("whole");
    folder.put("clients Dupont/pont-secret.jpg", &photograph("Le pont", 10));
    folder.put("quai.jpg", &photograph("Le quai", 200));
    // Cut before its points.
    let whole = photograph("Abîmée", 90);
    let cut = whole.windows(2).position(|w| w == [0xFF, 0xDB]).unwrap();
    folder.put("damaged.jpg", &whole[..cut]);
    let store = Store::open(folder.0.join("catalogue/silene.db")).unwrap();
    store.set_serving(true).unwrap();
    let mut source = source(&folder);

    let typed = folder.photos();
    let found = quietly(&NoSecrets, |a| detect(typed.to_str().unwrap(), false, a));
    assert_eq!((found.state, found.form), (State::Ready, Some("Photo")));

    let shown = quietly(&NoSecrets, |a| preview(&source, a, store.now(), 5)).unwrap();
    let thumbnails: Vec<_> = shown.iter().filter_map(|s| s.thumbnail.as_ref()).collect();
    assert_eq!((shown.len(), thumbnails.len()), (3, 2));
    assert!(
        thumbnails
            .iter()
            .all(|t| !has(t, CANARY) && !has(t, "Exif"))
    );
    assert!(!store.media_dir().exists(), "a preview keeps nothing");

    let report = run(&store, &source);
    assert_eq!((report.records, report.pictures_failed), (3, 1));
    let told = serde_json::to_string(&report).unwrap();
    assert!(!told.contains("secret") && !told.contains("Dupont") && !told.contains(CANARY));

    let public = records(&store);
    let bridge = public
        .iter()
        .find(|r| r.title().is_some_and(|t| t.value == "Le pont"))
        .unwrap();
    let kinds: Vec<_> = bridge.media.iter().map(|m| m.kind).collect();
    assert_eq!(kinds, [MediaKind::Image, MediaKind::Thumbnail]);
    for medium in &bridge.media {
        let (id, picture) = Picture::parse(&medium.url).unwrap();
        let bytes = store.media(id, picture).unwrap().unwrap();
        let copy = image::load_from_memory(&bytes).unwrap();
        let edge = if picture == Picture::Preview {
            1600
        } else {
            400
        };
        assert_eq!((copy.width(), copy.height()), (edge, edge / 5));
    }
    // The place of the picture taken was not agreed to.
    let said = serde_json::to_string(&public).unwrap();
    for hidden in ["48.8", "2.35", "secret", "Dupont", ".jpg\"", CANARY] {
        let own = said.replace("preview.jpg", "").replace("thumbnail.jpg", "");
        assert!(!own.contains(hidden), "{hidden}");
    }
    // Windows lets nobody read the files of a store in use.
    drop(store);
    let mut bytes = Vec::new();
    kept(&folder.0.join("catalogue"), &mut bytes);
    for hidden in [CANARY, "pont-secret", "Dupont", "Exif\0"] {
        assert!(!has(&bytes, hidden), "{hidden}");
    }

    // Images withheld: not even the copies are made.
    let store = Store::open(folder.0.join("catalogue/silene.db")).unwrap();
    store.set_serving(true).unwrap();
    source.policy.fields.remove(&Gate::Images);
    source.policy.revision += 1;
    let report = run(&store, &source);
    assert_eq!((report.records, report.pictures_failed), (3, 0));
    assert!(records(&store).iter().all(|r| r.media.is_empty()));
    let shown = quietly(&NoSecrets, |a| preview(&source, a, store.now(), 5)).unwrap();
    assert!(shown.iter().all(|s| s.thumbnail.is_none()));
}

#[test]
fn a_table_names_photographs() {
    let folder = Folder::new("table");
    folder.put("quai.jpg", &photograph("Le quai", 200));
    folder.put("pont.jpg", &photograph("Le pont", 20));
    folder.put(
        "catalogue.csv",
        "Cote;Titre;Fichier image\nA1;Quai aux fleurs;C:\\scans\\QUAI.JPG\nA2;Sans image;../../etc/passwd.jpg\n".as_bytes(),
    );
    let store = Store::open(folder.0.join("catalogue/silene.db")).unwrap();
    store.set_serving(true).unwrap();
    let mut source = source(&folder);
    let mut mapping = silene_formats::mapping::Mapping {
        domain: Domain::Photo,
        ..Default::default()
    };
    use silene_formats::mapping::Target;
    for (column, target) in [
        ("Cote", Target::Id),
        ("Titre", Target::Title),
        ("Fichier image", Target::Image),
    ] {
        mapping.columns.insert(column.to_owned(), target.into());
    }
    source.mapping = Some(mapping);
    let report = run(&store, &source);
    // The table's two, and the photograph it does not name.
    assert_eq!((report.records, report.pictures_failed), (3, 1));
    let public = records(&store);
    let quay = public.iter().find(|r| r.id == "A1").unwrap();
    assert_eq!(quay.title().unwrap().value, "Quai aux fleurs");
    assert_eq!(quay.media.len(), 2);
    assert!(
        public
            .iter()
            .all(|r| r.title().is_none_or(|t| t.value != "Le quai"))
    );
}

/// As museum software makes it: the text and its pictures, then a later export
/// of what changed, in a folder of its own.
#[test]
fn exports_to_joconde_complete_one_another() {
    let folder = Folder::new("joconde");
    let picture = photograph("Le quai", 200);
    for (place, file) in [
        (
            "J_M0162-0001_2026-05-19",
            "REF\n12\nINV\n1\nDOMN\nsculpture\nSTAT\npropriété de la commune\nMUSEO\nM0162\nTITR\nLe quai\nAUTR\nPETIT Victor (sculpteur)\nTECH\nbois\nREFIM\nquai.jpg\n//\nREF\n13\nINV\n2\nDOMN\nsculpture\nTITR\nLe pont\n//\n",
        ),
        (
            "J_M0162-0002_2026-06-20",
            "REF\n12\nREFMIS\n12\nINV\n1\nDOMN\nsculpture\nSTAT\npropriété de la commune\nMUSEO\nM0162\nTECH\nmarbre\n//\n",
        ),
    ] {
        std::fs::create_dir_all(folder.photos().join(place).join("media")).unwrap();
        folder.put(&format!("{place}/media/{place}.TXT"), file.as_bytes());
    }
    folder.put("J_M0162-0001_2026-05-19/media/quai.jpg", &picture);
    folder.put("rapport.txt", "Rapport d'export : 2 notices\n".as_bytes());
    let store = Store::open(folder.0.join("catalogue/silene.db")).unwrap();
    store.set_serving(true).unwrap();
    let report = run(&store, &source(&folder));
    assert_eq!((report.records, report.pictures_failed), (2, 0));
    let public = records(&store);
    let quay = public.iter().find(|r| r.id == "12").unwrap();
    assert_eq!(quay.title().unwrap().value, "Le quai");
    assert_eq!(quay.materials[0].labels[0].value, "marbre");
    assert_eq!(quay.materials.len(), 1);
    assert!(!quay.media.is_empty());
}
