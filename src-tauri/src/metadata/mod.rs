//! Image metadata carried through a conversion: EXIF, XMP and the ICC profile.
//!
//! EXIF is always held as a bare TIFF structure (starting `II*\0` or `MM\0*`); container
//! wrappers such as JPEG's `Exif\0\0` or HEIF's 4-byte offset are removed on the way in and
//! added back by each encoder.

pub mod exif;
pub mod exif_writer;
pub mod xmp;

use serde::Serialize;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Metadata {
    pub icc: Option<Vec<u8>>,
    pub exif: Option<Vec<u8>>,
    pub xmp: Option<Vec<u8>>,
}

impl Metadata {
    pub fn summary(&self) -> MetadataSummary {
        MetadataSummary {
            exif: self.exif.is_some(),
            xmp: self.xmp.is_some(),
            icc: self.icc.is_some(),
            gps: self.exif.as_deref().is_some_and(exif::has_gps) || self.xmp.as_deref().is_some_and(xmp::has_gps),
            icc_description: self.icc.as_deref().and_then(crate::color::icc_description),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetadataSummary {
    pub exif: bool,
    pub xmp: bool,
    pub icc: bool,
    pub gps: bool,
    pub icc_description: Option<String>,
}

const JPEG_EXIF_PREFIX: &[u8] = b"Exif\0\0";
const JPEG_XMP_PREFIX: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";

fn is_tiff_header(bytes: &[u8]) -> bool {
    bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*")
}

/// Bring EXIF from any container into bare TIFF form. Returns `None` if it isn't EXIF at all.
pub fn normalize_exif(raw: &[u8]) -> Option<Vec<u8>> {
    if is_tiff_header(raw) {
        return Some(raw.to_vec());
    }
    if let Some(rest) = raw.strip_prefix(JPEG_EXIF_PREFIX) {
        return is_tiff_header(rest).then(|| rest.to_vec());
    }
    // HEIF: 4-byte big-endian offset to the TIFF header, measured from after the offset field.
    if raw.len() > 4 {
        let offset = u32::from_be_bytes(raw[..4].try_into().unwrap()) as usize;
        let rest = raw.get(4 + offset..)?;
        if is_tiff_header(rest) {
            return Some(rest.to_vec());
        }
        if let Some(rest) = rest.strip_prefix(JPEG_EXIF_PREFIX) {
            return is_tiff_header(rest).then(|| rest.to_vec());
        }
    }
    None
}

/// Strip a JPEG APP1 XMP namespace prefix and trailing padding NULs.
pub fn normalize_xmp(raw: &[u8]) -> Option<Vec<u8>> {
    let body = raw.strip_prefix(JPEG_XMP_PREFIX).unwrap_or(raw);
    let end = body.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
    let body = &body[..end];
    (!body.is_empty()).then(|| body.to_vec())
}

pub fn jpeg_exif_payload(tiff: &[u8]) -> Vec<u8> {
    [JPEG_EXIF_PREFIX, tiff].concat()
}

pub fn jpeg_xmp_payload(xmp: &[u8]) -> Vec<u8> {
    [JPEG_XMP_PREFIX, xmp].concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_exif_containers() {
        let tiff = b"MM\0*\0\0\0\x08\0\0".to_vec();
        assert_eq!(normalize_exif(&tiff).unwrap(), tiff);
        assert_eq!(normalize_exif(&jpeg_exif_payload(&tiff)).unwrap(), tiff);
        let heif = [&[0, 0, 0, 0][..], &tiff].concat();
        assert_eq!(normalize_exif(&heif).unwrap(), tiff);
        let heif_with_prefix = [&[0, 0, 0, 6][..], b"Exif\0\0", &tiff].concat();
        assert_eq!(normalize_exif(&heif_with_prefix).unwrap(), tiff);
        assert_eq!(normalize_exif(b"garbage!"), None);
    }

    #[test]
    fn normalizes_xmp() {
        let xmp = b"<x:xmpmeta/>";
        assert_eq!(normalize_xmp(&jpeg_xmp_payload(xmp)).unwrap(), xmp);
        assert_eq!(normalize_xmp(b"<x/>\0\0").unwrap(), b"<x/>");
        assert_eq!(normalize_xmp(b"\0\0"), None);
    }
}
