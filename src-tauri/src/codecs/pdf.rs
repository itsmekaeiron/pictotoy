//! PDF. Pages are rasterized with PDFium (BSD-3-Clause/Apache-2.0), loaded at run time from
//! next to the executable, at [`RASTER_DPI`]. Writing is our own: one page holding the image,
//! Flate-compressed (lossless, 8/16-bit) or DCT (JPEG) for lossy, with its ICC profile as an
//! ICCBased color space, alpha as a soft mask and XMP as document metadata.

use std::{io::Write, sync::OnceLock};

use image::{DynamicImage, ImageBuffer};
use pdfium_render::prelude::*;

use super::{Decoded, RASTER_DPI, check_size};
use crate::{
    error::{Error, Result},
    metadata::Metadata,
    registry::FormatId,
};

const F: FormatId = FormatId::Pdf;
const MAX_RASTER_PIXELS: f32 = 200_000_000.0;

fn pdfium() -> Option<&'static Pdfium> {
    static PDFIUM: OnceLock<Option<Pdfium>> = OnceLock::new();
    PDFIUM
        .get_or_init(|| {
            let beside_exe = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf()));
            let bindings = beside_exe
                .map(|dir| Pdfium::bind_to_library(Pdfium::pdfium_platform_library_name_at_path(&dir)))
                .and_then(|b| b.ok())
                .or_else(|| Pdfium::bind_to_system_library().ok())?;
            Some(Pdfium::new(bindings))
        })
        .as_ref()
}

pub fn renderer_available() -> bool {
    pdfium().is_some()
}

fn load<'a>(pdfium: &'a Pdfium, bytes: &'a [u8]) -> Result<PdfDocument<'a>> {
    pdfium.load_pdf_from_byte_slice(bytes, None).map_err(|e| match e {
        PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError) => {
            Error::decode(F, "the PDF is password protected")
        }
        e => Error::decode(F, format!("{e:?}")),
    })
}

/// Number of pages, for splitting a document into queue entries.
pub fn page_count(bytes: &[u8]) -> Result<u32> {
    let pdfium = pdfium().ok_or(Error::ReadUnsupported(F))?;
    Ok(u32::try_from(load(pdfium, bytes)?.pages().len()).unwrap_or(0))
}

/// Rasterize one page (zero-based) on white, as PDF viewers show it.
pub fn decode(bytes: &[u8], page_index: u32) -> Result<Decoded> {
    let pdfium = pdfium().ok_or(Error::ReadUnsupported(F))?;
    let document = load(pdfium, bytes)?;
    let pages = document.pages();
    let count = u32::try_from(pages.len()).unwrap_or(0);
    let index = i32::try_from(page_index).ok().filter(|_| page_index < count);
    let page = pages
        .get(index.ok_or_else(|| Error::decode(F, format!("page {} doesn't exist", page_index + 1)))?)
        .map_err(|e| Error::decode(F, format!("{e:?}")))?;
    let (pw, ph) = (page.width().value, page.height().value);
    let mut scale = f32::from(RASTER_DPI) / 72.0;
    let area = pw * ph * scale * scale;
    if area > MAX_RASTER_PIXELS {
        scale *= (MAX_RASTER_PIXELS / area).sqrt();
    }
    let width = (pw * scale).round().max(1.0) as i32;
    let height = (ph * scale).round().max(1.0) as i32;
    check_size(F, width as u32, height as u32)?;
    let config = PdfRenderConfig::new()
        .set_target_size(width, height)
        .set_format(PdfBitmapFormat::BGRA)
        .set_clear_color(PdfColor::WHITE)
        .render_form_data(true);
    let bitmap = page.render_with_config(&config).map_err(|e| Error::decode(F, format!("{e:?}")))?;
    let rgba = bitmap.as_rgba_bytes();
    let (bw, bh) = (bitmap.width() as u32, bitmap.height() as u32);
    let rgba = image::RgbaImage::from_raw(bw, bh, rgba).ok_or_else(|| Error::decode(F, "unexpected bitmap size"))?;
    let image = DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(rgba).to_rgb8());
    let mut decoded = Decoded::still(F, image, Metadata::default(), "PDFium");
    decoded.info.rendered_dpi = Some((scale * 72.0).round() as u16);
    decoded.info.pages = (count > 1).then_some(count);
    Ok(decoded)
}

pub struct PdfOptions {
    pub lossless: bool,
    pub quality: u8,
}

/// `image` must be 8/16-bit gray or RGB, with optional alpha.
pub fn encode(image: &DynamicImage, meta: &Metadata, opts: &PdfOptions) -> Result<Vec<u8>> {
    use DynamicImage::*;
    let (w, h) = (image.width(), image.height());
    let gray = !image.color().has_color();
    let bits16 = matches!(image, ImageLuma16(_) | ImageLumaA16(_) | ImageRgb16(_) | ImageRgba16(_));
    let lossy = !opts.lossless;

    // Split color and alpha planes, big-endian for 16-bit.
    let (color, alpha): (Vec<u8>, Option<Vec<u8>>) = match image {
        ImageLuma8(b) => (b.as_raw().clone(), None),
        ImageRgb8(b) => (b.as_raw().clone(), None),
        ImageLumaA8(b) => split8(b.as_raw(), 2),
        ImageRgba8(b) => split8(b.as_raw(), 4),
        ImageLuma16(b) => (be(b.as_raw()), None),
        ImageRgb16(b) => (be(b.as_raw()), None),
        ImageLumaA16(b) => split16(b.as_raw(), 2),
        ImageRgba16(b) => split16(b.as_raw(), 4),
        _ => return Err(Error::Internal("PDF encoder received an unprepared buffer".into())),
    };
    let bpc = if bits16 && !lossy { 16 } else { 8 };
    let components = if gray { 1 } else { 3 };

    let (image_data, filter) = if lossy {
        let rgb = if bits16 { image.to_rgb8().into_raw() } else { color.clone() };
        let flat = if gray {
            DynamicImage::ImageLuma8(
                ImageBuffer::from_raw(w, h, if bits16 { image.to_luma8().into_raw() } else { color.clone() }).unwrap(),
            )
        } else {
            DynamicImage::ImageRgb8(ImageBuffer::from_raw(w, h, rgb).unwrap())
        };
        (super::jpeg::encode(&flat, &Metadata::default(), opts.quality)?, "/DCTDecode")
    } else {
        (deflate(&color)?, "/FlateDecode")
    };
    let alpha = match alpha {
        Some(a) if lossy && bits16 => Some(deflate(&a.chunks_exact(2).map(|c| c[0]).collect::<Vec<_>>())?),
        Some(a) => Some(deflate(&a)?),
        None => None,
    };

    // Page size: 96 dpi, or denser if the page would exceed PDF's 14400 pt (200 in) limit.
    let dpi = 96f64.max(f64::from(w.max(h)) / 200.0);
    let (pw, ph) = (f64::from(w) * 72.0 / dpi, f64::from(h) * 72.0 / dpi);

    let mut pdf = Writer::default();
    pdf.out.extend_from_slice(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n");
    let catalog = pdf.reserve();
    let pages = pdf.reserve();
    let page = pdf.reserve();
    let contents = pdf.reserve();
    let xobject = pdf.reserve();
    let icc_obj = meta.icc.as_ref().map(|_| pdf.reserve());
    let smask = alpha.as_ref().map(|_| pdf.reserve());
    let xmp_obj = meta.xmp.as_ref().map(|_| pdf.reserve());

    let metadata_ref = xmp_obj.map(|id| format!(" /Metadata {id} 0 R")).unwrap_or_default();
    pdf.object(catalog, &format!("<< /Type /Catalog /Pages {pages} 0 R{metadata_ref} >>"), None);
    pdf.object(pages, &format!("<< /Type /Pages /Kids [{page} 0 R] /Count 1 >>"), None);
    pdf.object(
        page,
        &format!(
            "<< /Type /Page /Parent {pages} 0 R /MediaBox [0 0 {pw:.4} {ph:.4}] /Resources << /XObject << /Im0 {xobject} 0 R >> >> /Contents {contents} 0 R >>"
        ),
        None,
    );
    let draw = format!("q {pw:.4} 0 0 {ph:.4} 0 0 cm /Im0 Do Q\n");
    pdf.object(contents, &format!("<< /Length {} >>", draw.len()), Some(draw.as_bytes()));
    let color_space = match icc_obj {
        Some(id) => format!("[/ICCBased {id} 0 R]"),
        None if gray => "/DeviceGray".into(),
        None => "/DeviceRGB".into(),
    };
    let smask_ref = smask.map(|id| format!(" /SMask {id} 0 R")).unwrap_or_default();
    pdf.object(
        xobject,
        &format!(
            "<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace {color_space} /BitsPerComponent {bpc} /Filter {filter} /Length {}{smask_ref} >>",
            image_data.len()
        ),
        Some(&image_data),
    );
    if let (Some(id), Some(icc)) = (icc_obj, &meta.icc) {
        let data = deflate(icc)?;
        pdf.object(id, &format!("<< /N {components} /Filter /FlateDecode /Length {} >>", data.len()), Some(&data));
    }
    if let (Some(id), Some(data)) = (smask, &alpha) {
        let abits = if bits16 && !lossy { 16 } else { 8 };
        pdf.object(
            id,
            &format!(
                "<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceGray /BitsPerComponent {abits} /Filter /FlateDecode /Length {} >>",
                data.len()
            ),
            Some(data),
        );
    }
    if let (Some(id), Some(xmp)) = (xmp_obj, &meta.xmp) {
        pdf.object(id, &format!("<< /Type /Metadata /Subtype /XML /Length {} >>", xmp.len()), Some(xmp));
    }
    Ok(pdf.finish(catalog))
}

fn split8(raw: &[u8], n: usize) -> (Vec<u8>, Option<Vec<u8>>) {
    let color = raw.chunks_exact(n).flat_map(|p| p[..n - 1].to_vec()).collect();
    let alpha = raw.chunks_exact(n).map(|p| p[n - 1]).collect();
    (color, Some(alpha))
}

fn split16(raw: &[u16], n: usize) -> (Vec<u8>, Option<Vec<u8>>) {
    let color =
        raw.chunks_exact(n).flat_map(|p| p[..n - 1].iter().flat_map(|v| v.to_be_bytes()).collect::<Vec<_>>()).collect();
    let alpha = raw.chunks_exact(n).flat_map(|p| p[n - 1].to_be_bytes()).collect();
    (color, Some(alpha))
}

fn be(raw: &[u16]) -> Vec<u8> {
    raw.iter().flat_map(|v| v.to_be_bytes()).collect()
}

fn deflate(data: &[u8]) -> Result<Vec<u8>> {
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    z.write_all(data).and_then(|_| z.finish()).map_err(|e| Error::encode(F, e))
}

/// Objects written in order, with their offsets for the cross-reference table.
#[derive(Default)]
struct Writer {
    out: Vec<u8>,
    offsets: Vec<usize>,
}

impl Writer {
    fn reserve(&mut self) -> usize {
        self.offsets.push(0);
        self.offsets.len()
    }

    fn object(&mut self, id: usize, dict: &str, stream: Option<&[u8]>) {
        self.offsets[id - 1] = self.out.len();
        self.out.extend_from_slice(format!("{id} 0 obj\n{dict}\n").as_bytes());
        if let Some(data) = stream {
            self.out.extend_from_slice(b"stream\n");
            self.out.extend_from_slice(data);
            self.out.extend_from_slice(b"\nendstream\n");
        }
        self.out.extend_from_slice(b"endobj\n");
    }

    fn finish(mut self, root: usize) -> Vec<u8> {
        let xref = self.out.len();
        let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", self.offsets.len() + 1);
        for offset in &self.offsets {
            table.push_str(&format!("{offset:010} 00000 n \n"));
        }
        table.push_str(&format!(
            "trailer\n<< /Size {} /Root {root} 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            self.offsets.len() + 1
        ));
        self.out.extend_from_slice(table.as_bytes());
        self.out
    }
}

/// Read back the image a PDF written by [`encode`] holds, exactly as stored (for Verify and the
/// compare view; rendering the page would resample it).
pub fn read_own(bytes: &[u8]) -> Result<Decoded> {
    let bad = || Error::decode(F, "not a single-image PDF written by Pictotoy");
    let objects = parse_objects(bytes);
    let find = |pred: &dyn Fn(&str) -> bool| objects.iter().find(|(_, d, _)| pred(d));
    let image_id: usize = find(&|d| d.contains("/Type /Page "))
        .and_then(|(_, d, _)| d.split("/Im0 ").nth(1)?.split_whitespace().next()?.parse().ok())
        .ok_or_else(bad)?;
    let (_, dict, data) = objects.iter().find(|(i, _, _)| *i == image_id).ok_or_else(bad)?;
    let num = |key: &str| -> Option<u32> {
        let at = dict.find(key)? + key.len();
        dict[at..].split_whitespace().next()?.parse().ok()
    };
    let (w, h, bpc) =
        (num("/Width ").ok_or_else(bad)?, num("/Height ").ok_or_else(bad)?, num("/BitsPerComponent ").ok_or_else(bad)?);
    let reference = |key: &str| -> Option<usize> {
        let at = dict.find(key)? + key.len();
        dict[at..].split_whitespace().next()?.parse().ok()
    };
    let object = |id: usize| objects.iter().find(|(i, _, _)| *i == id);

    let icc = reference("/ICCBased ").and_then(object).and_then(|(_, _, d)| inflate(d).ok());
    let gray = match &icc {
        Some(p) => crate::color::icc_color_space(p) == Some(*b"GRAY"),
        None => dict.contains("/DeviceGray"),
    };
    let color = if dict.contains("/DCTDecode") {
        image::load_from_memory_with_format(data, image::ImageFormat::Jpeg).map_err(|e| Error::decode(F, e))?
    } else {
        let raw = inflate(data)?;
        let px = |c: u32| (w * h * c) as usize;
        match (gray, bpc) {
            (true, 8) => DynamicImage::ImageLuma8(
                ImageBuffer::from_raw(w, h, raw.get(..px(1)).ok_or_else(bad)?.to_vec()).ok_or_else(bad)?,
            ),
            (false, 8) => DynamicImage::ImageRgb8(
                ImageBuffer::from_raw(w, h, raw.get(..px(3)).ok_or_else(bad)?.to_vec()).ok_or_else(bad)?,
            ),
            (true, 16) => DynamicImage::ImageLuma16(
                ImageBuffer::from_raw(w, h, from_be(raw.get(..px(2)).ok_or_else(bad)?)).ok_or_else(bad)?,
            ),
            (false, 16) => DynamicImage::ImageRgb16(
                ImageBuffer::from_raw(w, h, from_be(raw.get(..px(6)).ok_or_else(bad)?)).ok_or_else(bad)?,
            ),
            _ => return Err(bad()),
        }
    };
    let image = match reference("/SMask ").and_then(object) {
        Some((_, sdict, sdata)) => {
            let a = inflate(sdata)?;
            let a16: Vec<u16> = if sdict.contains("/BitsPerComponent 16") {
                from_be(&a)
            } else {
                a.iter().map(|&v| v as u16 * 257).collect()
            };
            let n = (w * h) as usize;
            if a16.len() < n {
                return Err(bad());
            }
            if bpc == 16 {
                let c = color.to_rgba16();
                let px: Vec<u16> = c.pixels().zip(&a16).flat_map(|(p, &a)| [p[0], p[1], p[2], a]).collect();
                let rgba = DynamicImage::ImageRgba16(ImageBuffer::from_raw(w, h, px).ok_or_else(bad)?);
                if gray { DynamicImage::ImageLumaA16(rgba.to_luma_alpha16()) } else { rgba }
            } else {
                let c = color.to_rgba8();
                let px: Vec<u8> = c.pixels().zip(&a16).flat_map(|(p, &a)| [p[0], p[1], p[2], (a >> 8) as u8]).collect();
                let rgba = DynamicImage::ImageRgba8(ImageBuffer::from_raw(w, h, px).ok_or_else(bad)?);
                if gray { DynamicImage::ImageLumaA8(rgba.to_luma_alpha8()) } else { rgba }
            }
        }
        None => color,
    };
    let xmp = find(&|d| d.contains("/Type /Metadata")).map(|(_, _, d)| d.to_vec());
    let mut decoded = Decoded::still(F, image, Metadata { icc, exif: None, xmp }, "Pictotoy PDF reader");
    decoded.info.bit_depth = bpc as u8;
    Ok(decoded)
}

/// `(id, dictionary, stream data)` for each `N 0 obj` in a file we wrote.
fn parse_objects(bytes: &[u8]) -> Vec<(usize, String, &[u8])> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(pos) = find(&bytes[at..], b" 0 obj\n") {
        let start = at + pos;
        let id_start = bytes[..start].iter().rposition(|b| !b.is_ascii_digit()).map_or(0, |p| p + 1);
        let id: usize = std::str::from_utf8(&bytes[id_start..start]).ok().and_then(|s| s.parse().ok()).unwrap_or(0);
        let body = start + 7;
        let Some(dict_end) = find(&bytes[body..], b"\n") else { break };
        let dict = String::from_utf8_lossy(&bytes[body..body + dict_end]).into_owned();
        let after = body + dict_end + 1;
        let mut data: &[u8] = &[];
        let mut next = after;
        if bytes[after..].starts_with(b"stream\n") {
            let len: usize = dict
                .find("/Length ")
                .and_then(|i| dict[i + 8..].split_whitespace().next()?.trim_end_matches(">>").parse().ok())
                .unwrap_or(0);
            let s = after + 7;
            data = bytes.get(s..s + len).unwrap_or(&[]);
            next = s + len;
        }
        out.push((id, dict, data));
        at = next.max(start + 1);
    }
    out
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn inflate(data: &[u8]) -> Result<Vec<u8>> {
    use std::io::Read;
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(data).read_to_end(&mut out).map_err(|e| Error::decode(F, e))?;
    Ok(out)
}

fn from_be(b: &[u8]) -> Vec<u16> {
    b.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect()
}
