//! Decoders and encoders. Every decoder produces a [`Decoded`]: pixels at the source's own
//! sample type (8/16-bit or float, never quietly reduced), plus metadata and facts about the
//! source that the planner needs to warn about anything a target can't hold.

pub mod anim;
pub mod dng;
pub mod generic;
pub mod heif;
pub mod icons;
pub mod jpeg;
pub mod jxl;
pub mod os_heic;
pub mod pdf;
pub mod png;
pub mod psd;
pub mod raw;
pub mod simple;
pub mod svg;
pub mod tiff;
pub mod webp;

use std::path::{Path, PathBuf};

use image::{DynamicImage, ImageDecoder, RgbaImage};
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
    /// Number of animation frames (1 for a still image).
    pub frames: u32,
    /// Pages in the source document (PDF), when it has more than one.
    pub pages: Option<u32>,
    /// Vector sources (SVG, PDF) are rasterized at this resolution.
    pub rendered_dpi: Option<u16>,
}

impl SourceInfo {
    /// Facts about a still image, read off its decoded buffer.
    pub fn of(format: FormatId, image: &DynamicImage, decoder: &'static str) -> Self {
        let (bit_depth, float, channels, alpha, grayscale) = layout_of(image);
        SourceInfo {
            format,
            width: image.width(),
            height: image.height(),
            bit_depth,
            float,
            channels,
            alpha,
            grayscale,
            cicp: None,
            gain_map: false,
            animated: false,
            cmyk: false,
            decoder,
            orientation: 1,
            frames: 1,
            pages: None,
            rendered_dpi: None,
        }
    }
}

/// One fully composited animation frame.
#[derive(Debug, Clone)]
pub struct Frame {
    pub image: RgbaImage,
    pub delay_ms: u32,
}

#[derive(Debug, Clone)]
pub struct Decoded {
    /// Upright pixels: any EXIF/irot orientation has been applied.
    pub image: DynamicImage,
    pub meta: Metadata,
    pub info: SourceInfo,
    /// All frames of an animation, composited, in order; empty for a still image. `image` is
    /// the first frame at its full precision.
    pub frames: Vec<Frame>,
}

impl Decoded {
    pub fn still(format: FormatId, image: DynamicImage, meta: Metadata, decoder: &'static str) -> Self {
        Decoded { info: SourceInfo::of(format, &image, decoder), image, meta, frames: Vec::new() }
    }
}

/// Vector formats are rasterized at this resolution.
pub const RASTER_DPI: u16 = 300;

#[derive(Debug, Clone, Copy, Default)]
pub struct DecodeOptions {
    /// The format the file name suggests: decides between formats that share a container
    /// (camera raws are TIFF files) and identifies formats without a signature (TGA).
    pub hint: Option<FormatId>,
    /// Zero-based page of a multi-page document.
    pub page: u32,
}

/// Decode bytes whose format is identified by their signature alone (encoder output, tests).
pub fn decode(bytes: &[u8]) -> Result<Decoded> {
    decode_with(bytes, &DecodeOptions::default())
}

pub fn decode_with(bytes: &[u8], opts: &DecodeOptions) -> Result<Decoded> {
    let format = registry::identify(bytes, opts.hint).ok_or(Error::UnknownFormat)?;
    if !registry::availability(format).read {
        return Err(Error::ReadUnsupported(format));
    }
    let mut decoded = match format {
        FormatId::Heic | FormatId::Avif => heif::decode_with_os_first(bytes, format)?,
        FormatId::Jxl => jxl::decode(bytes)?,
        FormatId::Icns => icons::decode_icns(bytes)?,
        FormatId::Psd => psd::decode(bytes)?,
        FormatId::Svg => svg::decode(bytes)?,
        FormatId::Pdf => pdf::decode(bytes, opts.page)?,
        FormatId::Raw if dng::is_jxl_linear_dng(bytes) => dng::decode(bytes)?,
        FormatId::Raw => raw::decode(bytes)?,
        FormatId::Jxr => os_heic::decode_jxr(bytes)?,
        _ => generic::decode(bytes, format)?,
    };
    finish(&mut decoded);
    Ok(decoded)
}

/// A queue entry names a file, or one page of a document as `file.pdf#page=3` (1-based).
pub fn split_page(path: &Path) -> (PathBuf, Option<u32>) {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else { return (path.to_path_buf(), None) };
    if let Some((file, page)) = name.rsplit_once("#page=") {
        if let Ok(page) = page.parse::<u32>() {
            if page >= 1 {
                return (path.with_file_name(file), Some(page));
            }
        }
    }
    (path.to_path_buf(), None)
}

pub fn page_path(file: &Path, page: u32) -> PathBuf {
    let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("document");
    file.with_file_name(format!("{name}#page={page}"))
}

/// Read and decode a queue entry (see [`split_page`]). Returns the file's bytes too.
pub fn open(path: &Path) -> Result<(Vec<u8>, Decoded)> {
    let (file, page) = split_page(path);
    let bytes = crate::pipeline::read(&file)?;
    let opts = DecodeOptions { hint: registry::from_extension(&file), page: page.map_or(0, |p| p - 1) };
    let decoded = decode_with(&bytes, &opts)?;
    Ok((bytes, decoded))
}

/// A decoded file, shared by the interactive paths (inspection, thumbnail, viewer, look
/// previews, result view) so a file is decoded once, not once for each of them.
pub struct Opened {
    pub bytes: Vec<u8>,
    pub decoded: Decoded,
}

/// Decoded files kept for the interactive paths: at most this many, and at most this many bytes.
const SHARED_ENTRIES: usize = 4;
const SHARED_BUDGET: usize = 1536 << 20;

struct Slot {
    key: String,
    cell: std::sync::Arc<std::sync::Mutex<Option<std::sync::Arc<Opened>>>>,
    size: usize,
    used: u64,
}

static SHARED: std::sync::Mutex<(u64, Vec<Slot>)> = std::sync::Mutex::new((0, Vec::new()));

pub(crate) fn shared_key(path: &Path) -> String {
    let (file, _) = split_page(path);
    let meta = std::fs::metadata(&file).ok();
    format!("{}|{:?}|{:?}", path.display(), meta.as_ref().and_then(|m| m.modified().ok()), meta.map(|m| m.len()))
}

/// [`open`], shared: the same file (unchanged on disk) is decoded once while it stays among the
/// recently used. Callers asking at the same time wait for the one decode instead of starting
/// their own. Conversions don't use this: they decode afresh and may consume the image.
pub fn open_shared(path: &Path) -> Result<std::sync::Arc<Opened>> {
    let key = shared_key(path);
    let cell = {
        let mut slots = SHARED.lock().unwrap_or_else(|e| e.into_inner());
        slots.0 += 1;
        let clock = slots.0;
        match slots.1.iter_mut().find(|s| s.key == key) {
            Some(slot) => {
                slot.used = clock;
                slot.cell.clone()
            }
            None => {
                let cell = std::sync::Arc::default();
                slots.1.push(Slot { key: key.clone(), cell: std::sync::Arc::clone(&cell), size: 0, used: clock });
                cell
            }
        }
    };
    let mut guard = cell.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(opened) = guard.as_ref() {
        return Ok(opened.clone());
    }
    let opened = match open(path) {
        Ok((bytes, decoded)) => std::sync::Arc::new(Opened { bytes, decoded }),
        Err(e) => {
            drop(guard);
            SHARED.lock().unwrap_or_else(|e| e.into_inner()).1.retain(|s| s.key != key);
            return Err(e);
        }
    };
    *guard = Some(opened.clone());
    drop(guard);
    let d = &opened.decoded;
    let size = opened.bytes.len() + d.image.as_bytes().len() + d.frames.iter().map(|f| f.image.as_raw().len()).sum::<usize>();
    let mut slots = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(slot) = slots.1.iter_mut().find(|s| s.key == key) {
        slot.size = size;
    }
    // Evict the least recently used, never the one just decoded.
    while slots.1.len() > SHARED_ENTRIES || (slots.1.iter().map(|s| s.size).sum::<usize>() > SHARED_BUDGET && slots.1.len() > 1) {
        let Some(oldest) = slots.1.iter().enumerate().filter(|(_, s)| s.key != key).min_by_key(|(_, s)| s.used).map(|(i, _)| i) else {
            break;
        };
        slots.1.remove(oldest);
    }
    Ok(opened)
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
    if !decoded.frames.is_empty() {
        decoded.info.frames = decoded.frames.len() as u32;
        decoded.info.animated = decoded.frames.len() > 1;
    }
}

/// Upper bound on the decoded size of all frames of an animation together.
pub const MAX_ANIMATION_BYTES: u64 = 4 << 30;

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
