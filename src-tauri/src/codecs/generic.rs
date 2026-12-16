//! Everything the `image` crate decodes (pure Rust): JPEG, PNG/APNG, WebP, TIFF, GIF, BMP,
//! ICO/CUR, QOI, TGA, DDS, PNM, Radiance HDR and OpenEXR, including animation frames.

use std::io::Cursor;

use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageReader, Limits};

use super::{Decoded, Frame, MAX_ANIMATION_BYTES, SourceInfo, check_size, read_metadata};
use crate::{
    color::Cicp,
    error::{Error, Result},
    registry::FormatId,
};

/// Linear-light BT.709 primaries: what Radiance HDR and (untagged) OpenEXR pixels mean.
pub const LINEAR_709: Cicp = Cicp { primaries: 1, transfer: 8, matrix: 0, full_range: true };

fn image_format(format: FormatId) -> Result<image::ImageFormat> {
    use image::ImageFormat as F;
    Ok(match format {
        FormatId::Jpeg => F::Jpeg,
        FormatId::Png => F::Png,
        FormatId::Webp => F::WebP,
        FormatId::Tiff => F::Tiff,
        FormatId::Gif => F::Gif,
        FormatId::Bmp => F::Bmp,
        // The ICO decoder ignores the type field, so cursors decode the same way.
        FormatId::Ico | FormatId::Cur => F::Ico,
        FormatId::Qoi => F::Qoi,
        FormatId::Tga => F::Tga,
        FormatId::Dds => F::Dds,
        FormatId::Pnm => F::Pnm,
        FormatId::Hdr => F::Hdr,
        FormatId::Exr => F::OpenExr,
        other => return Err(Error::ReadUnsupported(other)),
    })
}

fn reader(bytes: &[u8], format: FormatId) -> Result<ImageReader<Cursor<&[u8]>>> {
    let mut reader = ImageReader::with_format(Cursor::new(bytes), image_format(format)?);
    let mut limits = Limits::default();
    limits.max_alloc = Some(16 * 1024 * 1024 * 1024);
    reader.limits(limits);
    Ok(reader)
}

pub fn decode(bytes: &[u8], format: FormatId) -> Result<Decoded> {
    let mut decoder = reader(bytes, format)?.into_decoder().map_err(|e| Error::decode(format, e))?;
    let (width, height) = decoder.dimensions();
    check_size(format, width, height)?;
    let mut meta = read_metadata(&mut decoder);
    let orientation = decoder.orientation().map(|o| o.to_exif()).unwrap_or(1) as u16;
    let image = DynamicImage::from_decoder(decoder).map_err(|e| Error::decode(format, e))?;

    let cmyk = match format {
        FormatId::Jpeg => jpeg_component_count(bytes) == Some(4),
        _ => false,
    };
    if cmyk {
        // The decoder converted CMYK to RGB with a plain formula; a CMYK profile no longer
        // describes these pixels, so keeping it would make every viewer render them wrong.
        meta.icc = None;
    }
    if format == FormatId::Tiff {
        // Read ICC (34675) and XMP (700) ourselves: the decoder only accepts them stored with the
        // BYTE type, but the TIFF spec (and Photoshop) use UNDEFINED for ICC.
        use crate::metadata::exif::ifd0_tag_bytes;
        if meta.icc.is_none() {
            meta.icc = ifd0_tag_bytes(bytes, 34675).filter(|p| p.len() >= 132);
        }
        if meta.xmp.is_none() {
            meta.xmp = ifd0_tag_bytes(bytes, 700).and_then(|x| crate::metadata::normalize_xmp(&x));
        }
    }

    let frames = match format {
        FormatId::Gif => frames(format, image::codecs::gif::GifDecoder::new(Cursor::new(bytes)), width, height)?,
        FormatId::Png if png_is_animated(bytes) => {
            let decoder =
                image::codecs::png::PngDecoder::new(Cursor::new(bytes)).map_err(|e| Error::decode(format, e))?;
            frames(format, decoder.apng(), width, height)?
        }
        FormatId::Webp if webp_is_animated(bytes) => {
            frames(format, image::codecs::webp::WebPDecoder::new(Cursor::new(bytes)), width, height)?
        }
        _ => Vec::new(),
    };
    // A single-frame GIF is a still image.
    let frames = if frames.len() > 1 { frames } else { Vec::new() };
    let image = match frames.first() {
        // The first composited frame stands for the animation (APNG's default image may not
        // even be part of it).
        Some(first) if first.image.pixels().all(|p| p[3] == 255) => {
            DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(first.image.clone()).to_rgb8())
        }
        Some(first) => DynamicImage::ImageRgba8(first.image.clone()),
        None => image,
    };

    let mut info = SourceInfo::of(format, &image, "image-rs");
    info.cmyk = cmyk;
    info.orientation = orientation;
    info.gain_map = format == FormatId::Jpeg && has_gain_map(bytes);
    if matches!(format, FormatId::Hdr | FormatId::Exr) && info.float {
        info.cicp = Some(LINEAR_709);
    }
    Ok(Decoded { info, image, meta, frames })
}

/// Composited RGBA frames, bounded in total size.
fn frames<'a, D: AnimationDecoder<'a>>(
    format: FormatId,
    decoder: image::ImageResult<D>,
    width: u32,
    height: u32,
) -> Result<Vec<Frame>> {
    let decoder = decoder.map_err(|e| Error::decode(format, e))?;
    let frame_bytes = u64::from(width) * u64::from(height) * 4;
    let mut out = Vec::new();
    for frame in decoder.into_frames() {
        let frame = frame.map_err(|e| Error::decode(format, e))?;
        if (out.len() as u64 + 1) * frame_bytes > MAX_ANIMATION_BYTES {
            return Err(Error::decode(format, "the animation is too large to convert"));
        }
        let (num, den) = frame.delay().numer_denom_ms();
        let delay_ms = (num + den / 2).checked_div(den).unwrap_or(0);
        out.push(Frame { image: frame.into_buffer(), delay_ms });
    }
    Ok(out)
}

/// An `acTL` chunk before the first `IDAT` marks an animated PNG.
pub fn png_is_animated(bytes: &[u8]) -> bool {
    let mut at = 8;
    while at + 8 <= bytes.len() {
        let len = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        match &bytes[at + 4..at + 8] {
            b"acTL" => return true,
            b"IDAT" => return false,
            _ => at = at.saturating_add(12 + len),
        }
    }
    false
}

/// Ultra HDR (ISO 21496-1 / Android) and Apple gain-map JPEGs announce the gain map in XMP.
pub fn has_gain_map(bytes: &[u8]) -> bool {
    let find = |needle: &[u8]| bytes.windows(needle.len()).any(|w| w == needle);
    find(b"hdrgm:Version") || find(b"apple:photo:2020:aux:hdrgainmap")
}

/// Number of color components in the JPEG frame header (3 = YCbCr/RGB, 4 = CMYK/YCCK).
pub fn jpeg_component_count(bytes: &[u8]) -> Option<u8> {
    let mut i = 2;
    while i + 4 <= bytes.len() {
        if bytes[i] != 0xFF {
            return None;
        }
        let marker = bytes[i + 1];
        if marker == 0xFF {
            i += 1;
            continue;
        }
        let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
        // SOF0..SOF15 except DHT (C4), JPG (C8), DAC (CC).
        if (0xC0..=0xCF).contains(&marker) && ![0xC4, 0xC8, 0xCC].contains(&marker) {
            return bytes.get(i + 9).copied();
        }
        if marker == 0xDA {
            return None;
        }
        i += 2 + len;
    }
    None
}

/// VP8X header flag bit 1 marks an animated WebP.
pub fn webp_is_animated(bytes: &[u8]) -> bool {
    bytes.get(12..16) == Some(b"VP8X") && bytes.get(20).is_some_and(|flags| flags & 0x02 != 0)
}

/// Whether IFD0 of a TIFF file points to an EXIF sub-IFD (tag 34665).
pub fn tiff_has_exif_ifd(bytes: &[u8]) -> bool {
    crate::metadata::exif::ifd0_has_tag(bytes, 0x8769)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_jpeg_component_count() {
        // SOI, APP0 (len 4), SOF0 with 3 components.
        let jpeg = [0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 0, 0, 0xFF, 0xC0, 0, 17, 8, 0, 1, 0, 1, 3];
        assert_eq!(jpeg_component_count(&jpeg), Some(3));
    }

    #[test]
    fn detects_animated_webp_flag() {
        let mut header = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\x02\0\0\0".to_vec();
        assert!(webp_is_animated(&header));
        header[20] = 0;
        assert!(!webp_is_animated(&header));
    }
}
