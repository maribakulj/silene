//! Thumbnails and previews.

use crate::ReadError;
use image::{
    DynamicImage, ImageDecoder, ImageError, ImageReader, Limits, RgbImage,
    codecs::jpeg::JpegEncoder, imageops::FilterType,
};
use moxcms::{ColorProfile, DataColorSpace, Layout, TransformOptions};
use std::{io::Cursor, panic::catch_unwind};

/// A scan of 200 million points in colour takes 600 MB.
const MAX_ALLOC: u64 = 640 << 20;
const MAX_EDGE: u32 = 40_000;
const MAX_DERIVED: u32 = 8192;
const QUALITY: u8 = 82;

/// A JPEG of `bytes` whose longer side is at most `max_edge`, upright, in
/// sRGB, and without any metadata: it is made from the points alone. An image
/// already smaller keeps its size.
pub fn derive(bytes: &[u8], max_edge: u32) -> Result<Vec<u8>, ReadError> {
    // The decoders are others' work, and damaged files are common.
    catch_unwind(|| make(bytes, max_edge.clamp(1, MAX_DERIVED)))
        .map_err(|_| malformed("damaged"))?
        .map_err(|e| match e {
            ImageError::Limits(_) => ReadError::TooLarge("an image of too many points"),
            e => malformed(e),
        })
}

fn malformed(reason: impl ToString) -> ReadError {
    ReadError::Malformed {
        format: "an image",
        reason: reason.to_string(),
    }
}

fn make(bytes: &[u8], max_edge: u32) -> Result<Vec<u8>, ImageError> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_EDGE);
    limits.max_image_height = Some(MAX_EDGE);
    limits.max_alloc = Some(MAX_ALLOC);
    reader.limits(limits.clone());
    let mut decoder = reader.into_decoder()?;
    limits.reserve(decoder.total_bytes())?;
    let profile = decoder.icc_profile().ok().flatten();
    let orientation = decoder.orientation().ok();
    let mut image = DynamicImage::from_decoder(decoder)?;
    if image.width().max(image.height()) > max_edge {
        // A quick reduction first, then a careful one.
        if image.width().max(image.height()) > max_edge * 4 {
            image = image.thumbnail(max_edge * 2, max_edge * 2);
        }
        image = image.resize(max_edge, max_edge, FilterType::CatmullRom);
    }
    if let Some(orientation) = orientation {
        image.apply_orientation(orientation);
    }
    let gray = !image.color().has_color();
    let mut rgb = on_white(image);
    if let Some(profile) = profile {
        to_srgb(&mut rgb, &profile, gray);
    }
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, QUALITY).encode_image(&rgb)?;
    Ok(out)
}

fn on_white(image: DynamicImage) -> RgbImage {
    if !image.color().has_alpha() {
        return image.into_rgb8();
    }
    let rgba = image.into_rgba8();
    let mut out = RgbImage::new(rgba.width(), rgba.height());
    for (from, to) in rgba.pixels().zip(out.pixels_mut()) {
        let [r, g, b, a] = from.0.map(u32::from);
        to.0 = [r, g, b].map(|c| ((c * a + 255 * (255 - a) + 127) / 255) as u8);
    }
    out
}

/// A profile that cannot be read, or is not for these points, is left out: the
/// colours are then those of the numbers.
fn to_srgb(image: &mut RgbImage, profile: &[u8], gray: bool) {
    let Ok(profile) = ColorProfile::new_from_slice(profile) else {
        return;
    };
    let (layout, source): (_, Vec<u8>) = match (profile.color_space, gray) {
        (DataColorSpace::Rgb, _) => (Layout::Rgb, image.as_raw().clone()),
        (DataColorSpace::Gray, true) => (Layout::Gray, image.pixels().map(|p| p.0[0]).collect()),
        _ => return,
    };
    let srgb = ColorProfile::new_srgb();
    let options = TransformOptions::default();
    let Ok(transform) = profile.create_transform_8bit(layout, &srgb, Layout::Rgb, options) else {
        return;
    };
    let mut converted = vec![0; image.as_raw().len()];
    if transform.transform(&source, &mut converted).is_ok()
        && let Some(done) = RgbImage::from_raw(image.width(), image.height(), converted)
    {
        *image = done;
    }
}

/// Without decoding.
pub(super) fn size(bytes: &[u8]) -> Option<(u32, u32)> {
    let read = || {
        let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format();
        reader.ok()?.into_dimensions().ok()
    };
    catch_unwind(read).ok().flatten()
}
