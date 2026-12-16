//! JPEG, PNG, WebP and TIFF decoding through the `image` crate (pure Rust).

use std::io::Cursor;

use image::{DynamicImage, ImageDecoder, ImageReader, Limits};

use super::{Decoded, SourceInfo, check_size, layout_of, read_metadata};
use crate::{
    error::{Error, Result},
    registry::FormatId,
};

pub fn decode(bytes: &[u8], format: FormatId) -> Result<Decoded> {
    let image_format = match format {
        FormatId::Jpeg => image::ImageFormat::Jpeg,
        FormatId::Png => image::ImageFormat::Png,
        FormatId::Webp => image::ImageFormat::WebP,
        FormatId::Tiff => image::ImageFormat::Tiff,
        other => return Err(Error::ReadUnsupported(other)),
    };
    let mut reader = ImageReader::with_format(Cursor::new(bytes), image_format);
    let mut limits = Limits::default();
    limits.max_alloc = Some(16 * 1024 * 1024 * 1024);
    reader.limits(limits);

    let mut decoder = reader.into_decoder().map_err(|e| Error::decode(format, e))?;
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

    let (bit_depth, float, channels, alpha, grayscale) = layout_of(&image);
    Ok(Decoded {
        info: SourceInfo {
            format,
            width,
            height,
            bit_depth,
            float,
            channels,
            alpha,
            grayscale,
            cicp: None,
            gain_map: false,
            animated: format == FormatId::Webp && webp_is_animated(bytes),
            cmyk,
            decoder: "image-rs",
            orientation,
        },
        image,
        meta,
    })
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
