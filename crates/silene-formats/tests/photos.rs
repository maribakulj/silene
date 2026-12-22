//! Photographs made here: the points, and around them the blocks of metadata
//! as cameras and software write them.

#![allow(clippy::unwrap_used)]

mod shared;

use exif::{Field, In, Rational, Tag, Value, experimental::Writer};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use shared::{mutate, through};
use silene_formats::{ReadError, ReadSummary, detect, photo};
use silene_model::*;
use std::io::Cursor;

/// Red on the left, `other` on the right.
fn points(other: [u8; 3]) -> RgbImage {
    let color = move |x, _| Rgb(if x < 40 { [250, 0, 0] } else { other });
    RgbImage::from_fn(80, 40, color)
}

fn encoded(image: RgbImage, format: ImageFormat) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    DynamicImage::from(image)
        .write_to(&mut out, format)
        .unwrap();
    out.into_inner()
}

/// A JPEG with these segments after its first marker.
fn jpeg(segments: &[(u8, Vec<u8>)]) -> Vec<u8> {
    let plain = encoded(points([0, 0, 250]), ImageFormat::Jpeg);
    let mut out = plain[..2].to_vec();
    for (marker, content) in segments {
        out.extend([0xFF, *marker]);
        out.extend((content.len() as u16 + 2).to_be_bytes());
        out.extend(content);
    }
    out.extend(&plain[2..]);
    out
}

fn exif_block(orientation: u16) -> Vec<u8> {
    let ascii = |s: &str| Value::Ascii(vec![s.as_bytes().to_vec()]);
    let angle = |parts: [u32; 3]| {
        let whole = |num| Rational { num, denom: 1 };
        Value::Rational(parts.map(whole).to_vec())
    };
    let wide = "CANARY mot un;deux\0".encode_utf16();
    let fields = [
        (Tag::ImageDescription, ascii("OLYMPUS DIGITAL CAMERA")),
        (Tag::Artist, ascii("CANARY exif artist")),
        (Tag::Copyright, ascii("CANARY exif copyright")),
        (Tag::Orientation, Value::Short(vec![orientation])),
        (Tag::DateTime, ascii("2020:01:01 00:00:00")),
        (Tag::DateTimeOriginal, ascii("1998:07:12 21:00:00")),
        (Tag::GPSLatitudeRef, ascii("S")),
        (Tag::GPSLatitude, angle([33, 51, 36])),
        (Tag::GPSLongitudeRef, ascii("E")),
        (Tag::GPSLongitude, angle([151, 12, 0])),
        (
            Tag(exif::Context::Tiff, 0x9C9E),
            Value::Byte(wide.flat_map(u16::to_le_bytes).collect()),
        ),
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
    out.into_inner()
}

fn app1(orientation: u16) -> (u8, Vec<u8>) {
    let block = exif_block(orientation);
    (0xE1, [b"Exif\0\0".as_slice(), &block].concat())
}

fn iim(sets: &[(u8, u8, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    for (record, number, value) in sets {
        out.extend([0x1C, *record, *number]);
        out.extend((value.len() as u16).to_be_bytes());
        out.extend(*value);
    }
    out
}

fn app13(iim: &[u8]) -> (u8, Vec<u8>) {
    let mut out = b"Photoshop 3.0\x008BIM\x04\x25\0\0\0\0\0\x03abc\08BIM\x04\x04\0\0".to_vec();
    out.extend((iim.len() as u32).to_be_bytes());
    out.extend(iim);
    (0xED, out)
}

const XMP: &str = r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
<rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/"
 xmlns:p="http://ns.adobe.com/photoshop/1.0/" xmlns:x4="http://iptc.org/std/Iptc4xmpExt/2008-02-29/"
 xmlns:core="http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/" xmlns:plus="http://ns.useplus.org/ldf/xmp/1.0/"
 xmlns:r="http://ns.adobe.com/xap/1.0/rights/" xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/"
 p:Headline="La foule en juillet" p:DateCreated="1998-07" p:Instructions="CANARY instructions" crs:Exposure="+1"
 p:AuthorsPosition="Pigiste">
 <dc:title><rdf:Alt><rdf:li xml:lang="x-default">Place de l’Étoile</rdf:li><rdf:li xml:lang="fr">Place de l’Étoile</rdf:li>
  <rdf:li xml:lang="en">Star Square</rdf:li></rdf:Alt></dc:title>
 <dc:description><rdf:Alt><rdf:li xml:lang="x-default">CANARY légende</rdf:li></rdf:Alt></dc:description>
 <dc:creator><rdf:Seq><rdf:li>Anne Martin</rdf:li></rdf:Seq></dc:creator>
 <dc:subject><rdf:Bag><rdf:li>foule</rdf:li><rdf:li>fête</rdf:li></rdf:Bag></dc:subject>
 <dc:rights><rdf:Alt><rdf:li xml:lang="x-default">© Anne Martin</rdf:li></rdf:Alt></dc:rights>
 <r:UsageTerms><rdf:Alt><rdf:li xml:lang="x-default">Presse seulement</rdf:li></rdf:Alt></r:UsageTerms>
 <r:WebStatement>https://example.org/droits</r:WebStatement>
 <x4:PersonInImage><rdf:Bag><rdf:li>Jean Dupont</rdf:li></rdf:Bag></x4:PersonInImage>
 <x4:LocationShown><rdf:Bag><rdf:li rdf:parseType="Resource"><x4:City>Paris</x4:City><x4:CountryName>France</x4:CountryName></rdf:li></rdf:Bag></x4:LocationShown>
 <x4:LocationCreated><rdf:Bag><rdf:li><rdf:Description x4:City="Neuilly"/></rdf:li></rdf:Bag></x4:LocationCreated>
 <core:CreatorContactInfo rdf:parseType="Resource"><core:CiEmailWork>CANARY@example.org</core:CiEmailWork></core:CreatorContactInfo>
 <plus:Licensor><rdf:Seq><rdf:li rdf:parseType="Resource"><plus:LicensorName>Agence X</plus:LicensorName>
  <plus:LicensorTelephone1>CANARY 01</plus:LicensorTelephone1></rdf:li></rdf:Seq></plus:Licensor>
 <plus:ModelReleaseStatus rdf:resource="http://ns.useplus.org/ldf/vocab/MR-UMR"/>
</rdf:Description></rdf:RDF></x:xmpmeta><?xpacket end="w"?>"#;

fn app1_xmp() -> (u8, Vec<u8>) {
    let block = [b"http://ns.adobe.com/xap/1.0/\0", XMP.as_bytes()].concat();
    (0xE1, block)
}

fn names(r: &Record) -> Vec<(&str, bool)> {
    r.subjects
        .iter()
        .map(|s| {
            let name = match &s.kind {
                SubjectKind::Concept { concept } => &concept.labels[0],
                SubjectKind::Agent { agent } => &agent.names[0],
                SubjectKind::Place { place } => &place.names[0],
                _ => panic!("{s:?}"),
            };
            (name.value.as_str(), s.depicted)
        })
        .collect()
}

#[test]
fn xmp_wins_and_what_is_private_stays() {
    let iim = iim(&[(2, 5, b"Titre IIM"), (2, 80, b"Nom IIM")]);
    let bytes = jpeg(&[app1(1), app1_xmp(), app13(&iim)]);
    let read = photo::read(&bytes, None, "1998/etoile.jpg").unwrap();
    let r = &read.record;
    assert_eq!((r.domain, r.kind), (Domain::Photo, Kind::Image));
    let titles: Vec<_> = r
        .titles
        .iter()
        .map(|t| (t.kind, t.text.value.as_str(), t.text.lang.as_deref()))
        .collect();
    assert_eq!(
        titles,
        [
            (TitleKind::Preferred, "Place de l’Étoile", Some("fr")),
            (TitleKind::Translated, "Star Square", Some("en")),
            (TitleKind::Alternative, "La foule en juillet", None),
        ]
    );
    let capture = &r.events[0];
    assert_eq!(capture.kind, EventKind::Capture);
    assert_eq!(capture.participations.len(), 1);
    let who = &capture.participations[0];
    assert_eq!(who.role, Role::Photographer);
    assert_eq!(who.agent.names[0].value, "Anne Martin");
    let july = capture.date.as_ref().unwrap();
    assert_eq!(
        (july.begin, july.end),
        (Point::parse_iso("1998-07"), Point::parse_iso("1998-07"))
    );
    assert_eq!(capture.places[0].names[0].value, "Neuilly");
    let (latitude, longitude) = capture.places[0].coordinates.unwrap();
    assert!((latitude + 33.86).abs() < 1e-9 && (longitude - 151.2).abs() < 1e-9);
    assert_eq!(
        names(r),
        [
            ("foule", false),
            ("fête", false),
            ("Jean Dupont", true),
            ("Paris, France", true)
        ]
    );
    assert_eq!(
        r.rights[0].statement.as_ref().unwrap().value,
        "© Anne Martin"
    );
    assert_eq!(
        r.rights[0].uri.as_deref(),
        Some("https://example.org/droits")
    );
    assert_eq!(
        r.rights[1].statement.as_ref().unwrap().value,
        "Presse seulement"
    );
    assert_eq!(r.extra["Model release"][0].value, "Unlimited releases");
    assert_eq!(r.media[0].kind, MediaKind::LocalFile);
    assert_eq!((r.media[0].width, r.media[0].height), (Some(80), Some(40)));

    let paths: Vec<_> = read.sensitive.iter().map(|s| s.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "core:CreatorContactInfo",
            "photoshop:Instructions",
            "plus:Licensor/plus:LicensorTelephone1"
        ]
    );
    assert_eq!(read.unread.len(), 1);
    assert_eq!(read.unread[0].path, "photoshop:AuthorsPosition");
    let said = serde_json::to_string(&read).unwrap();
    for hidden in ["CANARY instructions", "CANARY@", "CANARY 01", "2020"] {
        assert!(!said.contains(hidden), "{hidden}");
    }
}

#[test]
fn a_sidecar_wins_over_the_file() {
    let iim = iim(&[(2, 80, b"Nom IIM"), (2, 90, b"Lyon")]);
    let bytes = jpeg(&[app13(&iim)]);
    let r = photo::read(&bytes, Some(XMP.as_bytes()), "a.jpg")
        .unwrap()
        .record;
    assert_eq!(
        r.events[0].participations[0].agent.names[0].value,
        "Anne Martin"
    );
    assert!(names(&r).contains(&("Lyon", false)));
    let read = photo::read(&bytes, Some(b"<not xmp"), "a.jpg").unwrap();
    assert_eq!(read.unread[0].path, "sidecar");
}

/// Scanned press prints often have nothing else.
#[test]
fn iim_and_exif_alone() {
    for (marker, caption) in [
        (&b"\x1b%G"[..], "Écluse, 7 h".as_bytes().to_vec()),
        (b"", b"\xC9cluse, 7 h".to_vec()),
    ] {
        let block = iim(&[
            (1, 90, marker),
            (2, 5, b"DSC_0001"),
            (2, 25, b"canal"),
            (2, 25, b"eau"),
            (2, 40, b"EMBARGO jusqu'au 1er mai"),
            (2, 55, b"19870500"),
            (2, 120, &caption),
        ]);
        let bytes = jpeg(&[app13(&block)]);
        let read = photo::read(&bytes, None, "x/DSC_0001.jpg").unwrap();
        assert!(matches!(read.visibility, Visibility::Hidden(_)));
        let r = read.record;
        assert!(r.titles.is_empty(), "the name of the file is no title");
        assert_eq!(r.notes[0].text.value, "Écluse, 7 h");
        assert_eq!(names(&r), [("canal", false), ("eau", false)]);
        let date = r.events[0].date.as_ref().unwrap();
        assert_eq!(date.begin, Point::parse_iso("1987-05"));
    }
    let read = photo::read(&jpeg(&[app1(1)]), None, "a.jpg").unwrap();
    assert_eq!(read.visibility, Visibility::Unknown);
    let r = read.record;
    assert!(r.notes.is_empty(), "a camera's default is no caption");
    assert_eq!(names(&r), [("CANARY mot un", false), ("deux", false)]);
    let day = r.events[0].date.as_ref().unwrap().begin;
    assert_eq!(day, Point::parse_iso("1998-07-12"));
}

/// The same blocks where the other formats keep them.
fn others() -> [(&'static str, Vec<u8>); 3] {
    let blue = || points([0, 0, 250]);
    let mut png = encoded(blue(), ImageFormat::Png);
    let packet = [b"XML:com.adobe.xmp\0\0\0\0\0", XMP.as_bytes()].concat();
    let mut chunks = Vec::new();
    for (kind, content) in [(b"eXIf", exif_block(6)), (b"iTXt", packet)] {
        chunks.extend((content.len() as u32).to_be_bytes());
        let named = [&kind[..], &content].concat();
        chunks.extend(&named);
        chunks.extend(crc(&named).to_be_bytes());
    }
    png.splice(33..33, chunks);

    let mut webp = encoded(blue(), ImageFormat::WebP);
    let image = webp.split_off(12);
    webp.extend(b"VP8X\x0A\0\0\0\x0C\0\0\0\x4F\0\0\x27\0\0");
    webp.extend(image);
    for (kind, content) in [(b"EXIF", exif_block(6)), (b"XMP ", XMP.as_bytes().to_vec())] {
        webp.extend(kind);
        webp.extend((content.len() as u32).to_le_bytes());
        webp.extend(&content);
        webp.resize(webp.len().next_multiple_of(2), 0);
    }
    let size = webp.len() as u32 - 8;
    webp[4..8].copy_from_slice(&size.to_le_bytes());

    // Its directory again at the end, with a packet.
    let mut tiff = encoded(blue(), ImageFormat::Tiff);
    let start = u32::from_le_bytes(tiff[4..8].try_into().unwrap()) as usize;
    let count = u16::from_le_bytes(tiff[start..start + 2].try_into().unwrap());
    let entries = tiff[start + 2..start + 2 + usize::from(count) * 12].to_vec();
    let packet = tiff.len() as u32;
    tiff.extend(XMP.as_bytes());
    tiff.resize(tiff.len().next_multiple_of(2), 0);
    let at = tiff.len() as u32;
    tiff[4..8].copy_from_slice(&at.to_le_bytes());
    let mut all: Vec<[u8; 12]> = entries.chunks(12).map(|e| e.try_into().unwrap()).collect();
    let mut entry = [0; 12];
    entry[..4].copy_from_slice(&[0xBC, 0x02, 1, 0]);
    entry[4..8].copy_from_slice(&(XMP.len() as u32).to_le_bytes());
    entry[8..].copy_from_slice(&packet.to_le_bytes());
    all.push(entry);
    all.sort_by_key(|e| u16::from_le_bytes([e[0], e[1]]));
    tiff.extend((count + 1).to_le_bytes());
    tiff.extend(all.concat());
    tiff.extend([0; 4]);
    [("a.png", png), ("a.webp", webp), ("a.tif", tiff)]
}

fn crc(bytes: &[u8]) -> u32 {
    let step = |crc: u32, _| (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
    !bytes
        .iter()
        .fold(!0, |crc, b| (0..8).fold(crc ^ u32::from(*b), step))
}

#[test]
fn png_webp_and_tiff_tell_the_same() {
    for (name, bytes) in others() {
        let kind = detect(&bytes, "").unwrap_or_else(|| panic!("{name}"));
        assert_eq!(Some(kind), detect(&bytes, name));
        let r = photo::read(&bytes, None, name).unwrap().record;
        assert_eq!(r.titles[0].text.value, "Place de l’Étoile", "{name}");
        assert_eq!(r.media[0].width, Some(80), "{name}");
        no_metadata(&photo::derive(&bytes, 32).unwrap());
    }
}

/// Only what is needed to draw it: one JFIF header, tables, the scan.
fn no_metadata(jpeg: &[u8]) {
    let mut from = 2;
    loop {
        let marker = jpeg[from + 1];
        let length = usize::from(u16::from_be_bytes([jpeg[from + 2], jpeg[from + 3]]));
        match marker {
            0xE0 => assert_eq!((from, length), (2, 16)),
            0xDB | 0xC0 | 0xC4 => {}
            0xDA => break,
            other => panic!("marker {other:X}"),
        }
        from += 2 + length;
    }
    let holds = |s: &[u8]| jpeg.windows(s.len()).any(|w| w == s);
    for trace in [
        "CANARY",
        "Exif",
        "http",
        "ICC",
        "8BIM",
        "Photoshop",
        "xmp",
        "acsp",
    ] {
        assert!(!holds(trace.as_bytes()), "{trace}");
    }
}

#[test]
fn copies_are_upright_and_say_nothing() {
    let profile = moxcms::ColorProfile::new_display_p3().encode().unwrap();
    let icc = [b"ICC_PROFILE\0\x01\x01".as_slice(), &profile].concat();
    let iim = iim(&[(2, 120, b"CANARY caption")]);
    let bytes = jpeg(&[
        app1(6),
        app1_xmp(),
        (0xE2, icc),
        app13(&iim),
        (0xFE, b"CANARY comment".to_vec()),
    ]);
    let small = photo::derive(&bytes, 20).unwrap();
    no_metadata(&small);
    let small = image::load_from_memory(&small).unwrap().into_rgb8();
    assert_eq!(small.dimensions(), (10, 20));
    // The left of the file is the top of the picture.
    assert!(
        small.get_pixel(5, 3).0[0] > 200,
        "{:?}",
        small.get_pixel(5, 3)
    );
    assert!(small.get_pixel(5, 16).0[2] > 200);
    // Never larger than the original.
    let same = photo::derive(&bytes, 4000).unwrap();
    assert_eq!(image::load_from_memory(&same).unwrap().width(), 40);
}

#[test]
fn colours_come_to_srgb_and_transparency_to_white() {
    let plain = points([180, 120, 90]);
    let color = |bytes: &[u8]| {
        let out = photo::derive(bytes, 100).unwrap();
        image::load_from_memory(&out)
            .unwrap()
            .into_rgb8()
            .get_pixel(70, 20)
            .0
    };
    let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 3);
    let png = encoded(plain, ImageFormat::Png);
    assert!(near(color(&png), [180, 120, 90]));
    let mut wide = Vec::new();
    let mut encoder = image::codecs::png::PngEncoder::new(&mut wide);
    let profile = moxcms::ColorProfile::new_display_p3().encode().unwrap();
    image::ImageEncoder::set_icc_profile(&mut encoder, profile).unwrap();
    points([180, 120, 90]).write_with_encoder(encoder).unwrap();
    // Display P3 (180, 120, 90) in sRGB, by the matrices of CSS Color 4.
    assert!(near(color(&wide), [190, 117, 84]), "{:?}", color(&wide));

    let clear = image::RgbaImage::from_pixel(80, 40, image::Rgba([0, 0, 0, 0]));
    let mut out = Cursor::new(Vec::new());
    clear.write_to(&mut out, ImageFormat::Png).unwrap();
    assert!(near(color(out.get_ref()), [255; 3]));
}

#[test]
fn huge_images_are_refused_before_their_points() {
    let mut png = encoded(points([0; 3]), ImageFormat::Png);
    for edge in [30_000_u32, 1 << 30] {
        png[16..20].copy_from_slice(&edge.to_be_bytes());
        png[20..24].copy_from_slice(&edge.to_be_bytes());
        let sum = crc(&png[12..29]);
        png[29..33].copy_from_slice(&sum.to_be_bytes());
        let refused = photo::derive(&png, 100);
        assert!(
            matches!(refused, Err(ReadError::TooLarge(_))),
            "{refused:?}"
        );
    }
    assert!(photo::derive(b"GIF89a", 100).is_err());
    assert!(photo::read(b"GIF89a", None, "a.gif").is_err());
}

fn damaged_photograph(bytes: &[u8], sidecar: Option<&[u8]>, name: &str) {
    through(|sink| {
        let _ = sink(photo::read(bytes, sidecar, name)?);
        Ok(ReadSummary::default())
    });
}

#[test]
fn damaged_photographs_never_panic() {
    let block = iim(&[(1, 90, b"\x1b%G"), (2, 55, b"19870500"), (2, 120, b"x")]);
    let whole = jpeg(&[app1(6), app1_xmp(), app13(&block)]);
    let mut all = vec![("a.jpg", whole)];
    all.extend(others());
    for (name, bytes) in all {
        mutate(&bytes, 1500, |damaged| {
            damaged_photograph(damaged, None, name);
        });
        mutate(&bytes, 150, |damaged| {
            let _ = photo::derive(damaged, 16);
        });
    }
    // What the length of a segment can say.
    let some = |bytes: &[u8]| bytes[..bytes.len().min(60_000)].to_vec();
    let plain = jpeg(&[]);
    mutate(XMP.as_bytes(), 1500, |damaged| {
        damaged_photograph(&plain, Some(damaged), "a.jpg");
    });
    mutate(&block, 1500, |damaged| {
        damaged_photograph(&jpeg(&[app13(&some(damaged))]), None, "a.jpg");
    });
    mutate(&exif_block(6), 1500, |damaged| {
        let content = [b"Exif\0\0".as_slice(), &some(damaged)].concat();
        damaged_photograph(&jpeg(&[(0xE1, content)]), None, "a.jpg");
    });
}
