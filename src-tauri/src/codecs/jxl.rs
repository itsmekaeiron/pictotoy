//! JPEG XL. Decoding uses jxl-oxide (pure Rust, MIT/Apache-2.0); encoding uses libjxl
//! (BSD-3-Clause) through a small C shim (`native/jxl_shim.c`), when built with `libjxl`.

use std::io::Cursor;

use image::{DynamicImage, ImageBuffer};
use jxl_oxide::{AuxBoxData, JxlImage, image::BitDepth};

use super::{Decoded, check_size};
use crate::{
    color::Cicp,
    error::{Error, Result},
    metadata::{self, Metadata},
    registry::FormatId,
};

const F: FormatId = FormatId::Jxl;

pub fn decode(bytes: &[u8]) -> Result<Decoded> {
    let mut image = JxlImage::builder().read(Cursor::new(bytes)).map_err(|e| Error::decode(F, e))?;
    // Lossy (XYB) images render into their original color space only with a CMS.
    image.set_cms(jxl_oxide::Lcms2);
    // Lossy images are stored as XYB and converted on decode. Ask for the stored color space as
    // an ICC profile so Little CMS does that conversion: jxl-oxide's built-in path to enumerated
    // spaces clips wide-gamut colors (a saturated Display P3 green came back desaturated).
    if image.image_header().metadata.xyb_encoded {
        // jxl-oxide recognizes the profiles it synthesizes for enumerated spaces and would take
        // its own path again, so describe those with a profile of ours.
        let target = match image.original_icc() {
            Some(icc) => Some(icc.to_vec()),
            None => match enum_cicp(&image.image_header().metadata.colour_encoding) {
                Some(cicp) => crate::color::icc_from_cicp(cicp)?,
                None => None,
            },
        };
        if let Some(target) = target {
            image.request_icc(&target).map_err(|e| Error::decode(F, e))?;
        }
    }
    let (width, height) = (image.width(), image.height());
    check_size(F, width, height)?;
    let format = image.pixel_format();
    if format.has_black() {
        return Err(Error::decode(F, "CMYK JPEG XL images aren't supported"));
    }
    let (bits, float) = match image.image_header().metadata.bit_depth {
        BitDepth::IntegerSample { bits_per_sample } => (bits_per_sample as u8, false),
        BitDepth::FloatSample { .. } => (32, true),
    };
    let render = image.render_frame(0).map_err(|e| Error::decode(F, e))?;
    // The stream holds color + alpha only, with orientation applied.
    let mut stream = render.stream();
    let channels = stream.channels() as usize;
    let (w, h) = (stream.width(), stream.height());
    let n = w as usize * h as usize * channels;
    let alpha = format.has_alpha();
    let gray = format.is_grayscale();
    let bad = || Error::decode(F, "unexpected pixel layout");

    let decoded = if float {
        let mut buf = vec![0f32; n];
        stream.write_to_buffer(&mut buf);
        // DynamicImage has no float gray: expand to RGB, which renders identically.
        let rgb: Vec<f32> = if gray {
            buf.chunks_exact(channels)
                .flat_map(|p| if alpha { vec![p[0], p[0], p[0], p[1]] } else { vec![p[0]; 3] })
                .collect()
        } else {
            buf
        };
        if alpha {
            DynamicImage::ImageRgba32F(ImageBuffer::from_raw(w, h, rgb).ok_or_else(bad)?)
        } else {
            DynamicImage::ImageRgb32F(ImageBuffer::from_raw(w, h, rgb).ok_or_else(bad)?)
        }
    } else if bits <= 8 {
        let mut buf = vec![0u8; n];
        stream.write_to_buffer(&mut buf);
        match (gray, alpha) {
            (true, false) => DynamicImage::ImageLuma8(ImageBuffer::from_raw(w, h, buf).ok_or_else(bad)?),
            (true, true) => DynamicImage::ImageLumaA8(ImageBuffer::from_raw(w, h, buf).ok_or_else(bad)?),
            (false, false) => DynamicImage::ImageRgb8(ImageBuffer::from_raw(w, h, buf).ok_or_else(bad)?),
            (false, true) => DynamicImage::ImageRgba8(ImageBuffer::from_raw(w, h, buf).ok_or_else(bad)?),
        }
    } else {
        let mut buf = vec![0u16; n];
        stream.write_to_buffer(&mut buf);
        match (gray, alpha) {
            (true, false) => DynamicImage::ImageLuma16(ImageBuffer::from_raw(w, h, buf).ok_or_else(bad)?),
            (true, true) => DynamicImage::ImageLumaA16(ImageBuffer::from_raw(w, h, buf).ok_or_else(bad)?),
            (false, false) => DynamicImage::ImageRgb16(ImageBuffer::from_raw(w, h, buf).ok_or_else(bad)?),
            (false, true) => DynamicImage::ImageRgba16(ImageBuffer::from_raw(w, h, buf).ok_or_else(bad)?),
        }
    };

    let boxes = image.aux_boxes();
    let exif = match boxes.first_exif() {
        Ok(AuxBoxData::Data(raw)) => raw.payload().get(raw.tiff_header_offset() as usize..).map(<[u8]>::to_vec),
        _ => None,
    }
    .and_then(|e| metadata::normalize_exif(&e));
    let xmp = match boxes.first_xml() {
        AuxBoxData::Data(x) => metadata::normalize_xmp(x),
        _ => None,
    };
    // The profile that describes the rendered pixels: the embedded one for images stored in their
    // original color space, or an equivalent synthesized from the enumerated encoding.
    let icc = Some(image.rendered_icc()).filter(|p| p.len() >= 132);

    let mut out = Decoded::still(F, decoded, Metadata { icc, exif, xmp }, "jxl-oxide");
    out.info.bit_depth = if float { 32 } else { bits.max(8) };
    out.info.grayscale = gray;
    if let Some(hdr) = image.hdr_type() {
        let transfer = match hdr {
            jxl_oxide::HdrType::Pq => Cicp::TRANSFER_PQ,
            jxl_oxide::HdrType::Hlg => Cicp::TRANSFER_HLG,
        };
        let primaries = image.rendered_cicp().map_or(9, |c| u16::from(c[0]));
        out.info.cicp = Some(Cicp { primaries, transfer, matrix: 0, full_range: true });
    }
    Ok(out)
}

pub fn encoder_available() -> bool {
    cfg!(feature = "libjxl")
}

pub struct JxlOptions {
    pub lossless: bool,
    pub quality: u8,
}

/// `image` may be 8/16-bit gray or RGB with optional alpha, or 32-bit float RGB(A).
#[cfg(feature = "libjxl")]
pub fn encode(image: &DynamicImage, meta: &Metadata, opts: &JxlOptions) -> Result<Vec<u8>> {
    use std::ffi::{c_char, c_int, c_uint, c_void};

    unsafe extern "C" {
        fn pt_jxl_encode(
            pixels: *const c_void,
            pixels_len: usize,
            width: c_uint,
            height: c_uint,
            channels: c_uint,
            sample: c_int,
            bits: c_uint,
            lossless: c_int,
            quality: f32,
            effort: c_int,
            icc: *const u8,
            icc_len: usize,
            exif: *const u8,
            exif_len: usize,
            xmp: *const u8,
            xmp_len: usize,
            out: *mut *mut u8,
            out_len: *mut usize,
            err: *mut c_char,
            errlen: usize,
        ) -> c_int;
        fn pt_jxl_free(p: *mut u8);
    }

    let (ptr, len, sample, bits): (*const c_void, usize, c_int, c_uint) = match image {
        DynamicImage::ImageLuma8(b) => (b.as_ptr().cast(), b.len(), 0, 8),
        DynamicImage::ImageLumaA8(b) => (b.as_ptr().cast(), b.len(), 0, 8),
        DynamicImage::ImageRgb8(b) => (b.as_ptr().cast(), b.len(), 0, 8),
        DynamicImage::ImageRgba8(b) => (b.as_ptr().cast(), b.len(), 0, 8),
        DynamicImage::ImageLuma16(b) => (b.as_ptr().cast(), b.len() * 2, 1, 16),
        DynamicImage::ImageLumaA16(b) => (b.as_ptr().cast(), b.len() * 2, 1, 16),
        DynamicImage::ImageRgb16(b) => (b.as_ptr().cast(), b.len() * 2, 1, 16),
        DynamicImage::ImageRgba16(b) => (b.as_ptr().cast(), b.len() * 2, 1, 16),
        DynamicImage::ImageRgb32F(b) => (b.as_ptr().cast(), b.len() * 4, 2, 32),
        DynamicImage::ImageRgba32F(b) => (b.as_ptr().cast(), b.len() * 4, 2, 32),
        _ => return Err(Error::Internal("JPEG XL encoder received an unprepared buffer".into())),
    };
    let channels = image.color().channel_count() as c_uint;
    // JPEG XL's Exif box starts with the offset of the TIFF header (0: it follows directly).
    let exif = meta.exif.as_ref().map(|e| [&[0u8, 0, 0, 0][..], e].concat());
    let parts = |v: Option<&[u8]>| v.map_or((std::ptr::null(), 0), |b| (b.as_ptr(), b.len()));
    let (icc, icc_len) = parts(meta.icc.as_deref());
    let (exif_ptr, exif_len) = parts(exif.as_deref());
    let (xmp, xmp_len) = parts(meta.xmp.as_deref());
    let mut out: *mut u8 = std::ptr::null_mut();
    let mut out_len = 0usize;
    let mut err = [0 as c_char; 256];
    let rc = unsafe {
        pt_jxl_encode(
            ptr,
            len,
            image.width(),
            image.height(),
            channels,
            sample,
            bits,
            opts.lossless as c_int,
            f32::from(opts.quality.clamp(1, 100)),
            7,
            icc,
            icc_len,
            exif_ptr,
            exif_len,
            xmp,
            xmp_len,
            &mut out,
            &mut out_len,
            err.as_mut_ptr(),
            err.len(),
        )
    };
    if rc != 0 || out.is_null() {
        let msg = unsafe { std::ffi::CStr::from_ptr(err.as_ptr()) }.to_string_lossy().into_owned();
        return Err(Error::encode(F, msg));
    }
    let bytes = unsafe { std::slice::from_raw_parts(out, out_len) }.to_vec();
    unsafe { pt_jxl_free(out) };
    Ok(bytes)
}

#[cfg(not(feature = "libjxl"))]
pub fn encode(_image: &DynamicImage, _meta: &Metadata, _opts: &JxlOptions) -> Result<Vec<u8>> {
    Err(Error::WriteUnsupported(F))
}

/// CICP codes for an enumerated JPEG XL color encoding (D65 RGB with a standard curve).
pub(super) fn enum_cicp(encoding: &jxl_oxide::color::ColourEncoding) -> Option<Cicp> {
    use jxl_oxide::color::{ColourEncoding, ColourSpace, Primaries, TransferFunction, WhitePoint};
    let ColourEncoding::Enum(e) = encoding else { return None };
    if e.colour_space != ColourSpace::Rgb || e.white_point != WhitePoint::D65 {
        return None;
    }
    let primaries = match e.primaries {
        Primaries::Srgb => 1,
        Primaries::Bt2100 => 9,
        Primaries::P3 => 12,
        _ => return None,
    };
    let transfer = match e.tf {
        TransferFunction::Srgb => 13,
        TransferFunction::Bt709 => 1,
        TransferFunction::Linear => 8,
        TransferFunction::Pq => Cicp::TRANSFER_PQ,
        TransferFunction::Hlg => Cicp::TRANSFER_HLG,
        _ => return None,
    };
    Some(Cicp { primaries, transfer, matrix: 0, full_range: true })
}
