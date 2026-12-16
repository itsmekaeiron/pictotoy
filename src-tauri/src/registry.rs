//! The format registry: one table describing what every format can hold. The conversion
//! planner derives its warnings from it and the UI builds its format picker from it.

use std::{fmt, path::Path};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FormatId {
    Jpeg,
    Png,
    Webp,
    Tiff,
    Avif,
    Heic,
}

impl fmt::Display for FormatId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(spec(*self).name)
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetadataSupport {
    pub exif: bool,
    pub xmp: bool,
    pub icc: bool,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FormatSpec {
    pub id: FormatId,
    pub name: &'static str,
    /// Lowercase, without the dot. The first one is used for output files.
    pub extensions: &'static [&'static str],
    pub mime: &'static str,
    pub alpha: bool,
    /// Integer bits per channel the encoder can write, ascending.
    pub bit_depths: &'static [u8],
    /// Can store 32-bit float samples.
    pub float: bool,
    pub animation: bool,
    pub lossless: bool,
    pub lossy: bool,
    /// What we produce when the user hasn't chosen: lossless wherever the format supports it.
    pub default_lossless: bool,
    pub default_quality: u8,
    /// What Pictotoy can write into this format (not everything the format could hold).
    pub metadata: MetadataSupport,
}

const ALL: [FormatId; 6] =
    [FormatId::Jpeg, FormatId::Png, FormatId::Webp, FormatId::Tiff, FormatId::Avif, FormatId::Heic];

pub const fn spec(id: FormatId) -> &'static FormatSpec {
    match id {
        FormatId::Jpeg => &FormatSpec {
            id: FormatId::Jpeg,
            name: "JPEG",
            extensions: &["jpg", "jpeg", "jpe", "jfif"],
            mime: "image/jpeg",
            alpha: false,
            bit_depths: &[8],
            float: false,
            animation: false,
            lossless: false,
            lossy: true,
            default_lossless: false,
            default_quality: 95,
            metadata: MetadataSupport { exif: true, xmp: true, icc: true },
        },
        FormatId::Png => &FormatSpec {
            id: FormatId::Png,
            name: "PNG",
            extensions: &["png"],
            mime: "image/png",
            alpha: true,
            bit_depths: &[8, 16],
            float: false,
            animation: false,
            lossless: true,
            lossy: false,
            default_lossless: true,
            default_quality: 100,
            metadata: MetadataSupport { exif: true, xmp: true, icc: true },
        },
        FormatId::Webp => &FormatSpec {
            id: FormatId::Webp,
            name: "WebP",
            extensions: &["webp"],
            mime: "image/webp",
            alpha: true,
            bit_depths: &[8],
            float: false,
            animation: false,
            lossless: true,
            lossy: true,
            default_lossless: true,
            default_quality: 92,
            metadata: MetadataSupport { exif: true, xmp: true, icc: true },
        },
        FormatId::Tiff => &FormatSpec {
            id: FormatId::Tiff,
            name: "TIFF",
            extensions: &["tif", "tiff"],
            mime: "image/tiff",
            alpha: true,
            bit_depths: &[8, 16],
            float: true,
            animation: false,
            lossless: true,
            lossy: false,
            default_lossless: true,
            default_quality: 100,
            // EXIF in TIFF needs a separate EXIF IFD; not written yet (the planner warns).
            metadata: MetadataSupport { exif: false, xmp: true, icc: true },
        },
        FormatId::Avif => &FormatSpec {
            id: FormatId::Avif,
            name: "AVIF",
            extensions: &["avif"],
            mime: "image/avif",
            alpha: true,
            bit_depths: &[8, 10, 12],
            float: false,
            animation: false,
            lossless: true,
            lossy: true,
            default_lossless: true,
            default_quality: 90,
            metadata: MetadataSupport { exif: true, xmp: true, icc: true },
        },
        FormatId::Heic => &FormatSpec {
            id: FormatId::Heic,
            name: "HEIC",
            extensions: &["heic", "heif", "hif"],
            mime: "image/heic",
            alpha: true,
            bit_depths: &[8, 10],
            float: false,
            animation: false,
            lossless: false,
            lossy: true,
            default_lossless: false,
            default_quality: 90,
            metadata: MetadataSupport { exif: true, xmp: true, icc: true },
        },
    }
}

/// Whether this build/OS can read or write a format right now (depends on native codecs).
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Availability {
    pub read: bool,
    pub write: bool,
    /// Why a capability is missing, if it is.
    pub note: Option<&'static str>,
}

pub fn availability(id: FormatId) -> Availability {
    match id {
        FormatId::Jpeg | FormatId::Png | FormatId::Webp | FormatId::Tiff => {
            Availability { read: true, write: true, note: None }
        }
        FormatId::Avif => {
            let (read, write) = crate::codecs::heif::av1_support();
            Availability {
                read,
                write,
                note: (!read || !write).then_some("Needs libheif built with the AV1 (aom) codec."),
            }
        }
        FormatId::Heic => Availability {
            read: true,
            // HEVC encoders are either GPL (x265) or patent-encumbered; Pictotoy ships none.
            write: false,
            note: Some("HEIC can be opened but not saved: no license-safe HEVC encoder is bundled."),
        },
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FormatEntry {
    #[serde(flatten)]
    pub spec: FormatSpec,
    #[serde(flatten)]
    pub availability: Availability,
}

pub fn all() -> Vec<FormatEntry> {
    ALL.iter().map(|&id| FormatEntry { spec: *spec(id), availability: availability(id) }).collect()
}

pub fn from_extension(path: &Path) -> Option<FormatId> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    ALL.into_iter().find(|&id| spec(id).extensions.contains(&ext.as_str()))
}

/// Identify a file by its magic bytes (the extension is only a hint and may lie).
pub fn sniff(bytes: &[u8]) -> Option<FormatId> {
    match bytes {
        [0xFF, 0xD8, 0xFF, ..] => Some(FormatId::Jpeg),
        [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, ..] => Some(FormatId::Png),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some(FormatId::Webp),
        [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..] | [b'I', b'I', 43, 0, ..] | [b'M', b'M', 0, 43, ..] => {
            Some(FormatId::Tiff)
        }
        [_, _, _, _, b'f', b't', b'y', b'p', rest @ ..] => sniff_isobmff(rest),
        _ => None,
    }
}

/// HEIF-family files carry their brand in the `ftyp` box: major brand, then compatible brands.
fn sniff_isobmff(ftyp: &[u8]) -> Option<FormatId> {
    let brands: Vec<&[u8]> = ftyp.chunks_exact(4).take(16).collect();
    let has = |b: &[u8]| brands.iter().any(|x| *x == b);
    if brands.first().is_some_and(|b| *b == b"avif" || *b == b"avis") {
        return Some(FormatId::Avif);
    }
    if ["heic", "heix", "heim", "heis", "hevc", "hevx"].iter().any(|b| has(b.as_bytes())) {
        return Some(FormatId::Heic);
    }
    if has(b"avif") {
        return Some(FormatId::Avif);
    }
    if has(b"mif1") || has(b"msf1") {
        return Some(FormatId::Heic);
    }
    None
}

/// The outcome of [`is_supported_path`] when scanning folders.
pub fn is_supported_path(path: &Path) -> bool {
    from_extension(path).is_some_and(|id| availability(id).read)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffs_magic_bytes() {
        assert_eq!(sniff(&[0xFF, 0xD8, 0xFF, 0xE0]), Some(FormatId::Jpeg));
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\n...."), Some(FormatId::Png));
        assert_eq!(sniff(b"RIFF\0\0\0\0WEBPVP8 "), Some(FormatId::Webp));
        assert_eq!(sniff(b"II*\0...."), Some(FormatId::Tiff));
        assert_eq!(sniff(b"\0\0\0\x18ftypheic\0\0\0\0mif1heic"), Some(FormatId::Heic));
        assert_eq!(sniff(b"\0\0\0\x18ftypmif1\0\0\0\0mif1heic"), Some(FormatId::Heic));
        assert_eq!(sniff(b"\0\0\0\x18ftypavif\0\0\0\0mif1miaf"), Some(FormatId::Avif));
        assert_eq!(sniff(b"GIF89a"), None);
    }

    #[test]
    fn extensions_are_unique_and_lowercase() {
        let mut seen = std::collections::HashSet::new();
        for id in ALL {
            for ext in spec(id).extensions {
                assert_eq!(*ext, ext.to_ascii_lowercase());
                assert!(seen.insert(*ext), "duplicate extension {ext}");
            }
        }
    }

    #[test]
    fn specs_are_consistent() {
        for id in ALL {
            let s = spec(id);
            assert!(s.lossless || s.lossy, "{id} has no compression mode");
            assert!(!s.default_lossless || s.lossless, "{id} defaults to an unsupported mode");
            assert!(s.bit_depths.windows(2).all(|w| w[0] < w[1]));
        }
    }
}
