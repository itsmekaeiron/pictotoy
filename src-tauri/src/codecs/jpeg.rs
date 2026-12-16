//! JPEG encoding with mozjpeg: 4:4:4 (no chroma subsampling), optimized progressive scans.

use image::DynamicImage;
use mozjpeg::{ColorSpace, Compress, Marker};

use crate::{
    error::{Error, Result},
    metadata::{self, Metadata},
    registry::FormatId,
};

/// `image` must already be `Luma8` or `Rgb8` (the pipeline flattens alpha and reduces depth).
pub fn encode(image: &DynamicImage, meta: &Metadata, quality: u8) -> Result<Vec<u8>> {
    let (color_space, pixels): (ColorSpace, &[u8]) = match image {
        DynamicImage::ImageLuma8(b) => (ColorSpace::JCS_GRAYSCALE, b.as_raw()),
        DynamicImage::ImageRgb8(b) => (ColorSpace::JCS_EXT_RGB, b.as_raw()),
        _ => return Err(Error::Internal("JPEG encoder received an unprepared buffer".into())),
    };
    let (w, h) = (image.width() as usize, image.height() as usize);
    let quality = quality.clamp(1, 100) as f32;

    // mozjpeg reports libjpeg errors by unwinding; turn that into an error, not a crash.
    std::panic::catch_unwind(|| -> std::io::Result<Vec<u8>> {
        let mut c = Compress::new(color_space);
        c.set_size(w, h);
        c.set_quality(quality);
        if color_space != ColorSpace::JCS_GRAYSCALE {
            c.set_chroma_sampling_pixel_sizes((1, 1), (1, 1));
        }
        let mut c = c.start_compress(Vec::new())?;
        if let Some(exif) = &meta.exif {
            let payload = metadata::jpeg_exif_payload(exif);
            if payload.len() <= 65533 {
                c.write_marker(Marker::APP(1), &payload);
            }
        }
        if let Some(xmp) = &meta.xmp {
            let payload = metadata::jpeg_xmp_payload(xmp);
            if payload.len() <= 65533 {
                c.write_marker(Marker::APP(1), &payload);
            }
        }
        if let Some(icc) = &meta.icc {
            for segment in icc_segments(icc) {
                c.write_marker(Marker::APP(2), &segment);
            }
        }
        c.write_scanlines(pixels)?;
        c.finish()
    })
    .map_err(|_| Error::encode(FormatId::Jpeg, "the JPEG library rejected the image"))?
    .map_err(|e| Error::encode(FormatId::Jpeg, e))
}

/// ICC profile split into APP2 segments. Sequence numbers are 1-based as the ICC spec requires
/// (mozjpeg's own `write_icc_profile` numbers from 0, which readers reject).
pub fn icc_segments(icc: &[u8]) -> Vec<Vec<u8>> {
    const MAX_DATA: usize = 65533 - 14;
    let chunks: Vec<&[u8]> = icc.chunks(MAX_DATA).collect();
    let count = chunks.len().min(255) as u8;
    chunks
        .into_iter()
        .take(255)
        .enumerate()
        .map(|(i, chunk)| [b"ICC_PROFILE\0".as_slice(), &[i as u8 + 1, count], chunk].concat())
        .collect()
}

/// Metadata that won't fit in one JPEG marker segment (64 KB) is dropped by `encode`;
/// the planner calls this to warn about it beforehand.
pub fn oversized_metadata(meta: &Metadata) -> Vec<&'static str> {
    let mut dropped = Vec::new();
    if meta.exif.as_ref().is_some_and(|e| metadata::jpeg_exif_payload(e).len() > 65533) {
        dropped.push("EXIF");
    }
    if meta.xmp.as_ref().is_some_and(|x| metadata::jpeg_xmp_payload(x).len() > 65533) {
        dropped.push("XMP");
    }
    dropped
}

#[cfg(test)]
mod tests {
    #[test]
    fn icc_segments_are_one_based() {
        let icc = vec![7u8; 70_000];
        let segs = super::icc_segments(&icc);
        assert_eq!(segs.len(), 2);
        assert_eq!(&segs[0][..14], b"ICC_PROFILE\0\x01\x02");
        assert_eq!(&segs[1][..14], b"ICC_PROFILE\0\x02\x02");
        assert_eq!(segs.iter().map(|s| s.len() - 14).sum::<usize>(), icc.len());
    }
}
