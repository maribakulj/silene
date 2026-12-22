//! The metadata blocks of a JPEG, PNG, WebP or TIFF file. Pixels are not read.

/// Each block as the file holds it, empty if it has none.
#[derive(Debug, Default)]
pub(super) struct Blocks {
    pub exif: Vec<u8>,
    pub xmp: Vec<u8>,
    pub iim: Vec<u8>,
    /// Blocks seen and not read, to tell of them.
    pub unread: Vec<&'static str>,
}

fn at<const N: usize>(bytes: &[u8], from: usize) -> Option<[u8; N]> {
    bytes.get(from..from.checked_add(N)?)?.try_into().ok()
}

/// `None` when the file is of another kind.
pub(super) fn find(bytes: &[u8]) -> Option<Blocks> {
    match bytes {
        [0xFF, 0xD8, ..] => Some(jpeg(bytes)),
        [0x89, b'P', b'N', b'G', ..] => Some(png(bytes)),
        [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..] => Some(Blocks {
            exif: bytes.to_vec(),
            ..Blocks::default()
        }),
        _ if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") => Some(webp(bytes)),
        _ => None,
    }
}

fn jpeg(bytes: &[u8]) -> Blocks {
    let mut out = Blocks::default();
    let mut from = 2;
    while let Some([0xFF, marker]) = at::<2>(bytes, from) {
        match marker {
            // Padding, and markers without content.
            0xFF => {
                from += 1;
                continue;
            }
            0x01 | 0xD0..=0xD7 => {
                from += 2;
                continue;
            }
            // The image itself.
            0xDA | 0xD9 => break,
            _ => {}
        }
        let Some(length) = at::<2>(bytes, from + 2).map(u16::from_be_bytes) else {
            break;
        };
        let end = from + 2 + usize::from(length);
        let Some(content) = bytes.get(from + 4..end) else {
            break;
        };
        from = end;
        if marker == 0xE1 {
            if let Some(exif) = content.strip_prefix(b"Exif\0\0") {
                out.exif = exif.to_vec();
            } else if let Some(xmp) = content.strip_prefix(b"http://ns.adobe.com/xap/1.0/\0") {
                out.xmp = xmp.to_vec();
            } else if content.starts_with(b"http://ns.adobe.com/xmp/extension/\0") {
                out.unread.push("extended XMP");
            }
        } else if marker == 0xED
            && let Some(photoshop) = content.strip_prefix(b"Photoshop 3.0\0")
        {
            resources(photoshop, &mut out.iim);
        }
    }
    out.unread.dedup();
    out
}

/// Photoshop's resources: IPTC-IIM is number 0x0404.
fn resources(mut rest: &[u8], iim: &mut Vec<u8>) {
    while let Some(resource) = rest.strip_prefix(b"8BIM") {
        let Some([high, low, name]) = at::<3>(resource, 0) else {
            return;
        };
        // The name is a counted string, padded to an even length.
        let start = 2 + (1 + usize::from(name)).next_multiple_of(2);
        let Some(length) = at::<4>(resource, start).map(u32::from_be_bytes) else {
            return;
        };
        let (from, length) = (start + 4, length as usize);
        let Some(content) = resource.get(from..).and_then(|r| r.get(..length)) else {
            return;
        };
        if [high, low] == [4, 4] {
            iim.extend(content);
        }
        let next = from + length.next_multiple_of(2);
        rest = resource.get(next..).unwrap_or_default();
    }
}

fn png(bytes: &[u8]) -> Blocks {
    let mut out = Blocks::default();
    let mut from = 8;
    while let (Some(length), Some(kind)) = (at::<4>(bytes, from), at::<4>(bytes, from + 4)) {
        let length = u32::from_be_bytes(length) as usize;
        let Some(content) = bytes.get(from + 8..).and_then(|r| r.get(..length)) else {
            break;
        };
        match &kind {
            b"eXIf" => out.exif = content.to_vec(),
            b"iTXt" => {
                if let Some(rest) = content.strip_prefix(b"XML:com.adobe.xmp\0") {
                    // A flag and a method of compression, a language, a name.
                    let mut parts = rest.get(2..).unwrap_or_default().splitn(3, |b| *b == 0);
                    match (rest.first(), parts.nth(2)) {
                        (Some(0), Some(xmp)) => out.xmp = xmp.to_vec(),
                        _ => out.unread.push("compressed XMP"),
                    }
                }
            }
            b"IEND" => break,
            _ => {}
        }
        from += 12 + length;
    }
    out
}

fn webp(bytes: &[u8]) -> Blocks {
    let mut out = Blocks::default();
    let mut from = 12;
    while let (Some(kind), Some(length)) = (at::<4>(bytes, from), at::<4>(bytes, from + 4)) {
        let length = u32::from_le_bytes(length) as usize;
        let Some(content) = bytes.get(from + 8..).and_then(|r| r.get(..length)) else {
            break;
        };
        match &kind {
            b"EXIF" => {
                let bare = content.strip_prefix(b"Exif\0\0").unwrap_or(content);
                out.exif = bare.to_vec();
            }
            b"XMP " => out.xmp = content.to_vec(),
            _ => {}
        }
        from += 8 + length.next_multiple_of(2);
    }
    out
}
