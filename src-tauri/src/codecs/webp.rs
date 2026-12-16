//! WebP encoding with libwebp. libwebp's simple API writes a bare VP8/VP8L stream, so the
//! extended (VP8X) container with ICCP, EXIF and XMP chunks is assembled here.

use image::DynamicImage;
use webp::{Encoder, WebPConfig};

use crate::{
    error::{Error, Result},
    metadata::Metadata,
    registry::FormatId,
};

/// `image` must be Rgb8 or Rgba8.
pub fn encode(image: &DynamicImage, meta: &Metadata, lossless: bool, quality: u8) -> Result<Vec<u8>> {
    let err = |e: String| Error::encode(FormatId::Webp, e);
    let (w, h) = (image.width(), image.height());
    if w > 16383 || h > 16383 {
        return Err(err(format!("WebP is limited to 16383×16383 pixels (this image is {w}×{h})")));
    }
    let (encoder, alpha) = match image {
        DynamicImage::ImageRgb8(b) => (Encoder::from_rgb(b.as_raw(), w, h), false),
        DynamicImage::ImageRgba8(b) => (Encoder::from_rgba(b.as_raw(), w, h), true),
        _ => return Err(Error::Internal("WebP encoder received an unprepared buffer".into())),
    };
    let mut config = WebPConfig::new().map_err(|_| err("could not initialize libwebp".into()))?;
    if lossless {
        config.lossless = 1;
        config.quality = 100.0; // effort, for lossless
        config.method = 5;
        config.exact = 1; // keep RGB under fully transparent pixels: lossless means lossless
    } else {
        config.lossless = 0;
        config.quality = quality.clamp(1, 100) as f32;
        config.method = 6;
        config.use_sharp_yuv = 1;
        config.alpha_quality = 100;
    }
    let bitstream = encoder.encode_advanced(&config).map_err(|e| err(format!("{e:?}")))?;
    mux(&bitstream, w, h, alpha, meta).ok_or_else(|| err("libwebp produced an unexpected stream".into()))
}

/// Wrap a simple-format WebP (RIFF/WEBP/VP8 or VP8L) into an extended VP8X file with metadata.
fn mux(simple: &[u8], width: u32, height: u32, alpha: bool, meta: &Metadata) -> Option<Vec<u8>> {
    if meta.icc.is_none() && meta.exif.is_none() && meta.xmp.is_none() {
        return Some(simple.to_vec());
    }
    if simple.get(..4)? != b"RIFF" || simple.get(8..12)? != b"WEBP" {
        return None;
    }
    // Chunks after the header: for lossy-with-alpha libwebp already emits VP8X+ALPH+VP8.
    let mut image_chunks: Vec<u8> = Vec::new();
    let mut at = 12;
    while at + 8 <= simple.len() {
        let fourcc = &simple[at..at + 4];
        let size = u32::from_le_bytes(simple[at + 4..at + 8].try_into().ok()?) as usize;
        let end = at + 8 + size + (size & 1);
        let chunk = simple.get(at..end.min(simple.len()))?;
        if fourcc != b"VP8X" {
            image_chunks.extend_from_slice(chunk);
        }
        at = end;
    }

    let mut flags = 0u8;
    if meta.icc.is_some() {
        flags |= 0x20;
    }
    if alpha {
        flags |= 0x10;
    }
    if meta.exif.is_some() {
        flags |= 0x08;
    }
    if meta.xmp.is_some() {
        flags |= 0x04;
    }
    let mut vp8x = vec![flags, 0, 0, 0];
    vp8x.extend_from_slice(&(width - 1).to_le_bytes()[..3]);
    vp8x.extend_from_slice(&(height - 1).to_le_bytes()[..3]);

    let mut body = b"WEBP".to_vec();
    push_chunk(&mut body, b"VP8X", &vp8x);
    if let Some(icc) = &meta.icc {
        push_chunk(&mut body, b"ICCP", icc);
    }
    body.extend_from_slice(&image_chunks);
    if let Some(exif) = &meta.exif {
        push_chunk(&mut body, b"EXIF", exif);
    }
    if let Some(xmp) = &meta.xmp {
        push_chunk(&mut body, b"XMP ", xmp);
    }
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&u32::try_from(body.len()).ok()?.to_le_bytes());
    out.extend_from_slice(&body);
    Some(out)
}

fn push_chunk(out: &mut Vec<u8>, fourcc: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(fourcc);
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
}
