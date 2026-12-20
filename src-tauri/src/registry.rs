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
    Avif,
    Jxl,
    Heic,
    Tiff,
    Gif,
    Bmp,
    Ico,
    Icns,
    Qoi,
    Exr,
    Pdf,
    // Read only.
    Raw,
    Psd,
    Svg,
    Cur,
    Tga,
    Dds,
    Pnm,
    Hdr,
    Jxr,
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

const ALL_META: MetadataSupport = MetadataSupport { exif: true, xmp: true, icc: true };
const NO_META: MetadataSupport = MetadataSupport { exif: false, xmp: false, icc: false };

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FormatSpec {
    pub id: FormatId,
    pub name: &'static str,
    /// Lowercase, without the dot. The first one is used for output files.
    pub extensions: &'static [&'static str],
    pub mime: &'static str,
    /// Pictotoy has an encoder for it (whether it works on this machine is [`Availability`]).
    pub writable: bool,
    pub alpha: bool,
    /// Integer bits per channel the encoder can write, ascending. Empty for float-only formats.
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
    /// Stores at most 256 colors (per frame): writing it quantizes.
    pub palette: bool,
}

const fn base(id: FormatId, name: &'static str, extensions: &'static [&'static str], mime: &'static str) -> FormatSpec {
    FormatSpec {
        id,
        name,
        extensions,
        mime,
        writable: false,
        alpha: true,
        bit_depths: &[8],
        float: false,
        animation: false,
        lossless: true,
        lossy: false,
        default_lossless: true,
        default_quality: 100,
        metadata: NO_META,
        palette: false,
    }
}

pub(crate) const ALL: [FormatId; 23] = [
    FormatId::Jpeg,
    FormatId::Png,
    FormatId::Webp,
    FormatId::Avif,
    FormatId::Jxl,
    FormatId::Heic,
    FormatId::Tiff,
    FormatId::Gif,
    FormatId::Bmp,
    FormatId::Ico,
    FormatId::Icns,
    FormatId::Qoi,
    FormatId::Exr,
    FormatId::Pdf,
    FormatId::Raw,
    FormatId::Psd,
    FormatId::Svg,
    FormatId::Cur,
    FormatId::Tga,
    FormatId::Dds,
    FormatId::Pnm,
    FormatId::Hdr,
    FormatId::Jxr,
];

/// Camera raw extensions. Most are TIFF containers, so the extension decides between TIFF and raw.
pub const RAW_EXTENSIONS: &[&str] = &[
    "dng", "cr2", "cr3", "crw", "nef", "nrw", "arw", "srf", "sr2", "raf", "orf", "rw2", "pef", "srw", "x3f", "3fr",
    "fff", "iiq", "mos", "mef", "mrw", "erf", "kdc", "dcr", "rwl", "raw",
];

const JPEG: FormatSpec = FormatSpec {
    writable: true,
    alpha: false,
    lossless: false,
    lossy: true,
    default_lossless: false,
    default_quality: 95,
    metadata: ALL_META,
    ..base(FormatId::Jpeg, "JPEG", &["jpg", "jpeg", "jpe", "jfif"], "image/jpeg")
};
const PNG: FormatSpec = FormatSpec {
    writable: true,
    bit_depths: &[8, 16],
    animation: true,
    metadata: ALL_META,
    ..base(FormatId::Png, "PNG", &["png", "apng"], "image/png")
};
const WEBP: FormatSpec = FormatSpec {
    writable: true,
    animation: true,
    lossy: true,
    default_quality: 92,
    metadata: ALL_META,
    ..base(FormatId::Webp, "WebP", &["webp"], "image/webp")
};
const AVIF: FormatSpec = FormatSpec {
    writable: true,
    bit_depths: &[8, 10, 12],
    lossy: true,
    default_quality: 90,
    metadata: ALL_META,
    ..base(FormatId::Avif, "AVIF", &["avif"], "image/avif")
};
const JXL: FormatSpec = FormatSpec {
    writable: true,
    bit_depths: &[8, 16],
    float: true,
    lossy: true,
    default_quality: 90,
    metadata: ALL_META,
    ..base(FormatId::Jxl, "JPEG XL", &["jxl"], "image/jxl")
};
const HEIC: FormatSpec = FormatSpec {
    bit_depths: &[8, 10],
    lossless: false,
    lossy: true,
    default_lossless: false,
    default_quality: 90,
    metadata: ALL_META,
    ..base(FormatId::Heic, "HEIC", &["heic", "heif", "hif"], "image/heic")
};
const TIFF: FormatSpec = FormatSpec {
    writable: true,
    bit_depths: &[8, 16],
    float: true,
    // EXIF in TIFF needs a separate EXIF IFD; not written yet (the planner warns).
    metadata: MetadataSupport { exif: false, xmp: true, icc: true },
    ..base(FormatId::Tiff, "TIFF", &["tif", "tiff"], "image/tiff")
};
const GIF: FormatSpec =
    FormatSpec { writable: true, animation: true, palette: true, ..base(FormatId::Gif, "GIF", &["gif"], "image/gif") };
const BMP: FormatSpec = FormatSpec { writable: true, ..base(FormatId::Bmp, "BMP", &["bmp", "dib"], "image/bmp") };
const ICO: FormatSpec = FormatSpec { writable: true, ..base(FormatId::Ico, "ICO", &["ico"], "image/x-icon") };
const ICNS: FormatSpec = FormatSpec { writable: true, ..base(FormatId::Icns, "ICNS", &["icns"], "image/icns") };
const QOI: FormatSpec = FormatSpec { writable: true, ..base(FormatId::Qoi, "QOI", &["qoi"], "image/qoi") };
const EXR: FormatSpec = FormatSpec {
    writable: true,
    bit_depths: &[],
    float: true,
    ..base(FormatId::Exr, "OpenEXR", &["exr"], "image/x-exr")
};
const PDF: FormatSpec = FormatSpec {
    writable: true,
    bit_depths: &[8, 16],
    lossy: true,
    default_quality: 95,
    metadata: MetadataSupport { exif: false, xmp: true, icc: true },
    ..base(FormatId::Pdf, "PDF", &["pdf"], "application/pdf")
};
const RAW: FormatSpec =
    FormatSpec { bit_depths: &[16], ..base(FormatId::Raw, "Camera raw", RAW_EXTENSIONS, "image/x-raw") };
const PSD: FormatSpec = FormatSpec {
    bit_depths: &[8, 16],
    float: true,
    ..base(FormatId::Psd, "PSD", &["psd", "psb"], "image/vnd.adobe.photoshop")
};
const SVG: FormatSpec = FormatSpec { ..base(FormatId::Svg, "SVG", &["svg", "svgz"], "image/svg+xml") };
const CUR: FormatSpec = FormatSpec { ..base(FormatId::Cur, "CUR", &["cur"], "image/x-win-bitmap") };
const TGA: FormatSpec = FormatSpec { ..base(FormatId::Tga, "TGA", &["tga", "icb", "vda", "vst"], "image/x-tga") };
const DDS: FormatSpec = FormatSpec { ..base(FormatId::Dds, "DDS", &["dds"], "image/vnd-ms.dds") };
const PNM: FormatSpec = FormatSpec {
    bit_depths: &[8, 16],
    ..base(FormatId::Pnm, "PNM", &["pnm", "pbm", "pgm", "ppm", "pam"], "image/x-portable-anymap")
};
const HDR: FormatSpec = FormatSpec {
    alpha: false,
    bit_depths: &[],
    float: true,
    ..base(FormatId::Hdr, "Radiance HDR", &["hdr", "rgbe", "pic"], "image/vnd.radiance")
};
const JXR: FormatSpec = FormatSpec {
    bit_depths: &[8, 16],
    float: true,
    ..base(FormatId::Jxr, "JPEG XR", &["jxr", "wdp", "hdp"], "image/jxr")
};

pub const fn spec(id: FormatId) -> &'static FormatSpec {
    match id {
        FormatId::Jpeg => &JPEG,
        FormatId::Png => &PNG,
        FormatId::Webp => &WEBP,
        FormatId::Avif => &AVIF,
        FormatId::Jxl => &JXL,
        FormatId::Heic => &HEIC,
        FormatId::Tiff => &TIFF,
        FormatId::Gif => &GIF,
        FormatId::Bmp => &BMP,
        FormatId::Ico => &ICO,
        FormatId::Icns => &ICNS,
        FormatId::Qoi => &QOI,
        FormatId::Exr => &EXR,
        FormatId::Pdf => &PDF,
        FormatId::Raw => &RAW,
        FormatId::Psd => &PSD,
        FormatId::Svg => &SVG,
        FormatId::Cur => &CUR,
        FormatId::Tga => &TGA,
        FormatId::Dds => &DDS,
        FormatId::Pnm => &PNM,
        FormatId::Hdr => &HDR,
        FormatId::Jxr => &JXR,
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
    let writable = spec(id).writable;
    let ok = Availability { read: true, write: writable, note: None };
    match id {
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
        FormatId::Jxl if !crate::codecs::jxl::encoder_available() => Availability {
            read: true,
            write: false,
            note: Some("JPEG XL can be opened, but saving needs libjxl, which this build doesn't include."),
        },
        FormatId::Raw if !crate::codecs::raw::available() => Availability {
            read: false,
            write: false,
            note: Some("Camera raw needs LibRaw, which this build doesn't include."),
        },
        FormatId::Pdf => {
            let read = crate::codecs::pdf::renderer_available();
            Availability {
                read,
                write: true,
                note: (!read)
                    .then_some("Opening PDFs needs the PDFium library next to the app; saving works without it."),
            }
        }
        FormatId::Jxr => Availability {
            read: cfg!(windows),
            write: false,
            note: Some(if cfg!(windows) {
                "JPEG XR is decoded by Windows; it can't be saved."
            } else {
                "JPEG XR can only be opened on Windows."
            }),
        },
        _ if !writable => Availability { note: Some("This format can be opened but not saved."), ..ok },
        _ => ok,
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

/// Identify a file by its magic bytes. The extension is only a tie-breaker: for formats whose
/// container is shared (camera raws are TIFF files) or that have no signature at all (TGA).
pub fn identify(bytes: &[u8], hint: Option<FormatId>) -> Option<FormatId> {
    match sniff(bytes) {
        Some(FormatId::Tiff) if hint == Some(FormatId::Raw) || is_raw_tiff(bytes) => Some(FormatId::Raw),
        Some(FormatId::Tiff) if hint == Some(FormatId::Psd) => Some(FormatId::Tiff),
        Some(found) => Some(found),
        None if hint == Some(FormatId::Tga) => Some(FormatId::Tga),
        // Raws with their own containers we don't sniff (X3F, MRW, …): LibRaw decides.
        None if hint == Some(FormatId::Raw) => Some(FormatId::Raw),
        None => None,
    }
}

/// TIFF-container raws that say so themselves: DNG (DNGVersion tag) and Canon CR2 ("CR").
fn is_raw_tiff(bytes: &[u8]) -> bool {
    bytes.get(8..10) == Some(b"CR") || crate::metadata::exif::ifd0_has_tag(bytes, 50706)
}

/// Identify a file by its magic bytes alone.
pub fn sniff(bytes: &[u8]) -> Option<FormatId> {
    match bytes {
        [0xFF, 0xD8, 0xFF, ..] => Some(FormatId::Jpeg),
        [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, ..] => Some(FormatId::Png),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some(FormatId::Webp),
        // Panasonic RW2 ("IIU") and Olympus ORF ("IIRO"/"IIRS"/"MMOR") are TIFF variants.
        [b'I', b'I', b'U', 0, ..]
        | [b'I', b'I', b'R', b'O', ..]
        | [b'I', b'I', b'R', b'S', ..]
        | [b'M', b'M', b'O', b'R', ..] => Some(FormatId::Raw),
        [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..] | [b'I', b'I', 43, 0, ..] | [b'M', b'M', 0, 43, ..] => {
            Some(FormatId::Tiff)
        }
        [b'I', b'I', 0xBC, 0x00 | 0x01, ..] => Some(FormatId::Jxr),
        [b'F', b'U', b'J', b'I', b'F', b'I', b'L', b'M', b'C', b'C', b'D', b'-', b'R', b'A', b'W', ..] => {
            Some(FormatId::Raw)
        }
        [_, _, _, _, b'f', b't', b'y', b'p', b'c', b'r', b'x', b' ', ..] => Some(FormatId::Raw),
        [_, _, _, _, b'f', b't', b'y', b'p', rest @ ..] => sniff_isobmff(rest),
        [0xFF, 0x0A, ..] | [0, 0, 0, 0x0C, b'J', b'X', b'L', b' ', 0x0D, 0x0A, 0x87, 0x0A, ..] => Some(FormatId::Jxl),
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some(FormatId::Gif),
        [b'B', b'M', ..] => Some(FormatId::Bmp),
        [0, 0, 1, 0, n, _, ..] if *n > 0 => Some(FormatId::Ico),
        [0, 0, 2, 0, n, _, ..] if *n > 0 => Some(FormatId::Cur),
        [b'i', b'c', b'n', b's', ..] => Some(FormatId::Icns),
        [b'q', b'o', b'i', b'f', ..] => Some(FormatId::Qoi),
        [0x76, 0x2F, 0x31, 0x01, ..] => Some(FormatId::Exr),
        [b'%', b'P', b'D', b'F', b'-', ..] => Some(FormatId::Pdf),
        [b'8', b'B', b'P', b'S', 0, 1 | 2, ..] => Some(FormatId::Psd),
        [b'D', b'D', b'S', b' ', ..] => Some(FormatId::Dds),
        [b'#', b'?', ..] if is_radiance(bytes) => Some(FormatId::Hdr),
        [b'P', b'1'..=b'7', c, ..] if c.is_ascii_whitespace() => Some(FormatId::Pnm),
        [0x1F, 0x8B, ..] => Some(FormatId::Svg), // gzip: svgz is the only gzipped format we read
        _ if is_svg(bytes) => Some(FormatId::Svg),
        _ => None,
    }
}

fn is_radiance(bytes: &[u8]) -> bool {
    bytes.starts_with(b"#?RADIANCE") || bytes.starts_with(b"#?RGBE")
}

/// SVG is XML: look for an `<svg` element near the start (after a BOM, prolog, comments, doctype).
fn is_svg(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(4096)];
    let text = String::from_utf8_lossy(head);
    let text = text.trim_start_matches('\u{feff}').trim_start();
    text.starts_with('<') && text.contains("<svg")
}

/// HEIF-family files carry their brand in the `ftyp` box: major brand, then compatible brands.
fn sniff_isobmff(ftyp: &[u8]) -> Option<FormatId> {
    let brands: Vec<&[u8]> = ftyp.chunks_exact(4).take(16).collect();
    let has = |b: &[u8]| brands.contains(&b);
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

/// Whether a file found while scanning folders should be added.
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
        assert_eq!(sniff(b"\0\0\0\x18ftypcrx \0\0\0\x01"), Some(FormatId::Raw));
        assert_eq!(sniff(b"GIF89a"), Some(FormatId::Gif));
        assert_eq!(sniff(b"BM\0\0"), Some(FormatId::Bmp));
        assert_eq!(sniff(&[0, 0, 1, 0, 2, 0]), Some(FormatId::Ico));
        assert_eq!(sniff(&[0, 0, 2, 0, 1, 0]), Some(FormatId::Cur));
        assert_eq!(sniff(b"icns\0\0"), Some(FormatId::Icns));
        assert_eq!(sniff(b"qoif"), Some(FormatId::Qoi));
        assert_eq!(sniff(&[0x76, 0x2F, 0x31, 0x01, 2, 0]), Some(FormatId::Exr));
        assert_eq!(sniff(b"%PDF-1.7"), Some(FormatId::Pdf));
        assert_eq!(sniff(b"8BPS\0\x01"), Some(FormatId::Psd));
        assert_eq!(sniff(b"DDS |"), Some(FormatId::Dds));
        assert_eq!(sniff(b"#?RADIANCE\n"), Some(FormatId::Hdr));
        assert_eq!(sniff(b"P6\n1 1\n255\n"), Some(FormatId::Pnm));
        assert_eq!(sniff(&[0xFF, 0x0A, 0x00]), Some(FormatId::Jxl));
        assert_eq!(sniff(b"\0\0\0\x0cJXL \r\n\x87\n"), Some(FormatId::Jxl));
        assert_eq!(sniff(b"\xef\xbb\xbf<?xml version=\"1.0\"?>\n<svg xmlns=\"\">"), Some(FormatId::Svg));
        assert_eq!(sniff(b"II\xbc\x01"), Some(FormatId::Jxr));
        assert_eq!(sniff(b"FUJIFILMCCD-RAW 0201"), Some(FormatId::Raw));
        assert_eq!(sniff(b"hello world"), None);
    }

    #[test]
    fn extension_breaks_ties() {
        assert_eq!(identify(b"II*\0....", Some(FormatId::Raw)), Some(FormatId::Raw));
        assert_eq!(identify(b"II*\0....", Some(FormatId::Tiff)), Some(FormatId::Tiff));
        assert_eq!(identify(b"\0\0\x02\0\0", Some(FormatId::Tga)), Some(FormatId::Tga));
        assert_eq!(identify(b"\0\0\x02\0\0", None), None);
        // A PNG named .tga is still a PNG.
        assert_eq!(identify(b"\x89PNG\r\n\x1a\n", Some(FormatId::Tga)), Some(FormatId::Png));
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
            assert_eq!(s.id, id);
            assert!(s.lossless || s.lossy, "{id} has no compression mode");
            assert!(!s.default_lossless || s.lossless, "{id} defaults to an unsupported mode");
            assert!(s.bit_depths.windows(2).all(|w| w[0] < w[1]));
            assert!(!s.bit_depths.is_empty() || s.float, "{id} can store nothing");
        }
    }
}
