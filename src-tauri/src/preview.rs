//! Previews and thumbnails are rendered in Rust, not the webview: the webview can't decode
//! HEIC, AVIF (everywhere) or TIFF, and would never see 16-bit data. Output is PNG when the
//! image has transparency and JPEG otherwise, with the source's ICC profile embedded so the
//! webview color-manages it.

use image::DynamicImage;

use crate::{
    codecs::{self, Decoded},
    color,
    error::Result,
    metadata::Metadata,
};

pub struct Preview {
    pub bytes: Vec<u8>,
    pub mime: &'static str,
}

pub fn render(decoded: &Decoded, max_edge: u32) -> Result<Preview> {
    let img = &decoded.image;
    let (w, h) = (img.width(), img.height());
    let scaled = if w.max(h) > max_edge {
        // Shrink first (an area average: fast, and plenty for a preview), then go to 8-bit, so
        // a large 16-bit image is never converted whole.
        let small = img.thumbnail(max_edge, max_edge);
        if small.color().has_alpha() {
            DynamicImage::ImageRgba8(small.to_rgba8())
        } else {
            DynamicImage::ImageRgb8(small.to_rgb8())
        }
    } else if img.color().has_alpha() {
        DynamicImage::ImageRgba8(img.to_rgba8())
    } else {
        DynamicImage::ImageRgb8(img.to_rgb8())
    };

    let mut icc = decoded.meta.icc.clone();
    if icc.is_none() {
        if let Some(cicp) = decoded.info.cicp {
            icc = color::icc_from_cicp(cicp)?;
        }
    }
    if icc.as_deref().and_then(color::icc_color_space) == Some(*b"GRAY") {
        icc = icc.as_deref().map(color::gray_icc_to_rgb).transpose()?;
    }
    let meta = Metadata { icc, exif: None, xmp: None };

    if scaled.color().has_alpha() {
        Ok(Preview { bytes: codecs::png::encode_fast(&scaled, &meta)?, mime: "image/png" })
    } else {
        Ok(Preview { bytes: codecs::jpeg::encode(&scaled, &meta, 90)?, mime: "image/jpeg" })
    }
}
