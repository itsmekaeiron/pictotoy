//! Decoders and encoders. Every decoder produces a [`Decoded`]: pixels at the source's own
//! sample type (8/16-bit or float, never quietly reduced), plus metadata and facts about the
//! source that the planner needs to warn about anything a target can't hold.

pub mod generic;
pub mod heif;
pub mod jpeg;
pub mod os_heic;
pub mod png;
pub mod tiff;
pub mod webp;

use image::{DynamicImage, ImageDecoder};
use serde::Serialize;

use crate::{
    color::Cicp,
    error::{Error, Result},
    metadata::Metadata,
    registry::{self, FormatId},
};

/// Largest image we will allocate for (≈ 1.2 gigapixels). Guards against decompression bombs.
pub const MAX_PIXELS: u64 = 1_200_000_000;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceInfo {
    pub format: FormatId,
    pub width: u32,
    pub height: u32,
    /// Bits per channel as stored in the source (e.g. 10 for a 10-bit HEIC decoded to 16-bit).
    pub bit_depth: u8,
    pub float: bool,
    pub channels: u8,
    pub alpha: bool,
    pub grayscale: bool,
    pub cicp: Option<Cicp>,
    pub gain_map: bool,
    pub animated: bool,
    /// The source is CMYK (its pixels were converted to RGB by the decoder).
    pub cmyk: bool,
    /// Which decoder produced the pixels ("Windows Imaging Component", "libheif", …).
    pub decoder: &'static str,
    /// EXIF orientation of the source, already applied to `Decoded::image`.
    pub orientation: u16,
}

#[derive(Debug, Clone)]
pub struct Decoded {
    /// Upright pixels: any EXIF/irot orientation has been applied.
    pub image: DynamicImage,
    pub meta: Metadata,
    pub info: SourceInfo,
}

pub fn decode(bytes: &[u8]) -> Result<Decoded> {
    let format = registry::sniff(bytes).ok_or(Error::UnknownFormat)?;
    if !registry::availability(format).read {
        return Err(Error::ReadUnsupported(format));
    }
    let mut decoded = match format {
        FormatId::Heic | FormatId::Avif => heif::decode_with_os_first(bytes, format)?,
        _ => generic::decode(bytes, format)?,
    };
    finish(&mut decoded);
    Ok(decoded)
}

/// Shared post-processing: make pixels upright and normalize metadata to match.
fn finish(decoded: &mut Decoded) {
    let orientation = decoded.info.orientation;
    if orientation > 1 {
        if let Some(o) = image::metadata::Orientation::from_exif(orientation as u8) {
            decoded.image.apply_orientation(o);
        }
    }
    // Pixels are upright now, so the EXIF must say so or viewers would rotate them again.
    if let Some(exif) = decoded.meta.exif.as_mut() {
        crate::metadata::exif::set_orientation(exif, 1);
    }
    decoded.info.width = decoded.image.width();
    decoded.info.height = decoded.image.height();
}

pub fn check_size(format: FormatId, width: u32, height: u32) -> Result<()> {
    if width == 0 || height == 0 {
        return Err(Error::decode(format, "the image has no pixels"));
    }
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(Error::TooLarge { width, height });
    }
    Ok(())
}

/// Facts derived from a decoded buffer's sample layout.
pub fn layout_of(image: &DynamicImage) -> (u8, bool, u8, bool, bool) {
    use image::ColorType::*;
    let color = image.color();
    let (bits, float) = match color {
        L8 | La8 | Rgb8 | Rgba8 => (8, false),
        L16 | La16 | Rgb16 | Rgba16 => (16, false),
        Rgb32F | Rgba32F => (32, true),
        _ => (8, false),
    };
    let channels = color.channel_count();
    (bits, float, channels, color.has_alpha(), !color.has_color())
}

/// Read ICC/EXIF/XMP from an `image` decoder, normalized.
pub fn read_metadata(decoder: &mut impl ImageDecoder) -> Metadata {
    Metadata {
        icc: decoder.icc_profile().ok().flatten().filter(|p| p.len() >= 132),
        exif: decoder.exif_metadata().ok().flatten().and_then(|e| crate::metadata::normalize_exif(&e)),
        xmp: decoder.xmp_metadata().ok().flatten().and_then(|x| crate::metadata::normalize_xmp(&x)),
    }
}
