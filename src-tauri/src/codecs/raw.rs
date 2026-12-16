//! Camera raw (DNG, CR2/CR3, NEF, ARW, RAF, ORF, RW2, PEF, …) through LibRaw, which is
//! dynamically linked and used under CDDL-1.0. A C shim (`native/raw_shim.c`) develops the raw
//! data with as-shot white balance into 16-bit Rec.2020 (sRGB transfer curve), oriented upright,
//! and reports the camera facts, from which we rebuild EXIF.

use super::Decoded;
use crate::{
    error::{Error, Result},
    registry::FormatId,
};

const F: FormatId = FormatId::Raw;

/// Rec.2020 primaries with the sRGB curve: what the shim asks LibRaw to produce.
pub const OUTPUT_CICP: crate::color::Cicp =
    crate::color::Cicp { primaries: 9, transfer: 13, matrix: 0, full_range: true };

pub fn available() -> bool {
    cfg!(feature = "libraw")
}

#[cfg(feature = "libraw")]
mod ffi {
    use std::ffi::{c_char, c_int, c_ushort};

    #[repr(C)]
    pub struct Info {
        pub make: [c_char; 64],
        pub model: [c_char; 64],
        pub lens: [c_char; 128],
        pub artist: [c_char; 64],
        pub iso: f32,
        pub shutter: f32,
        pub aperture: f32,
        pub focal_len: f32,
        pub datetime: [c_char; 20],
        pub has_gps: c_int,
        pub latitude: [f32; 3],
        pub longitude: [f32; 3],
        pub altitude: f32,
        pub latref: c_char,
        pub longref: c_char,
        pub altref: c_char,
        pub flip: c_int,
    }

    unsafe extern "C" {
        pub fn pt_raw_decode(
            buf: *const u8,
            size: usize,
            pixels: *mut *mut c_ushort,
            width: *mut c_int,
            height: *mut c_int,
            colors: *mut c_int,
            info: *mut Info,
            err: *mut c_char,
            errlen: usize,
        ) -> c_int;
        pub fn pt_raw_free(p: *mut c_ushort);
    }
}

#[cfg(feature = "libraw")]
pub fn decode(bytes: &[u8]) -> Result<Decoded> {
    use std::{ffi::CStr, mem::MaybeUninit};

    use image::{DynamicImage, ImageBuffer};

    let mut pixels = std::ptr::null_mut();
    let (mut width, mut height, mut colors) = (0, 0, 0);
    let mut info = MaybeUninit::<ffi::Info>::zeroed();
    let mut err = [0 as std::ffi::c_char; 256];
    let rc = unsafe {
        ffi::pt_raw_decode(
            bytes.as_ptr(),
            bytes.len(),
            &mut pixels,
            &mut width,
            &mut height,
            &mut colors,
            info.as_mut_ptr(),
            err.as_mut_ptr(),
            err.len(),
        )
    };
    if rc != 0 || pixels.is_null() {
        let msg = unsafe { CStr::from_ptr(err.as_ptr()) }.to_string_lossy().into_owned();
        return Err(Error::decode(F, format!("LibRaw: {msg}")));
    }
    let info = unsafe { info.assume_init() };
    let (w, h, c) = (width as u32, height as u32, colors as usize);
    let len = w as usize * h as usize * c;
    let data = unsafe { std::slice::from_raw_parts(pixels, len) }.to_vec();
    unsafe { ffi::pt_raw_free(pixels) };
    super::check_size(F, w, h)?;
    let bad = || Error::decode(F, "LibRaw returned a malformed image");
    let image = match c {
        1 => DynamicImage::ImageLuma16(ImageBuffer::from_raw(w, h, data).ok_or_else(bad)?),
        _ => DynamicImage::ImageRgb16(ImageBuffer::from_raw(w, h, data).ok_or_else(bad)?),
    };

    let meta = crate::metadata::Metadata {
        // The pixels are in Rec.2020 with the sRGB curve: say so with a real profile.
        icc: crate::color::icc_from_cicp(OUTPUT_CICP)?,
        exif: Some(exif_from(&info)),
        xmp: None,
    };
    let mut decoded = Decoded::still(F, image, meta, "LibRaw");
    decoded.info.bit_depth = 16;
    Ok(decoded)
}

#[cfg(not(feature = "libraw"))]
pub fn decode(_bytes: &[u8]) -> Result<Decoded> {
    Err(Error::ReadUnsupported(F))
}

#[cfg(feature = "libraw")]
fn exif_from(info: &ffi::Info) -> Vec<u8> {
    use crate::metadata::exif_writer::{Value, build, rational};

    let text = |raw: &[std::ffi::c_char]| -> Option<String> {
        let bytes: Vec<u8> = raw.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
        let s = String::from_utf8_lossy(&bytes).trim().to_string();
        (!s.is_empty()).then_some(s)
    };
    let mut ifd0 = vec![(0x0112, Value::Short(1))];
    if let Some(make) = text(&info.make) {
        ifd0.push((0x010F, Value::Ascii(make)));
    }
    if let Some(model) = text(&info.model) {
        ifd0.push((0x0110, Value::Ascii(model)));
    }
    if let Some(artist) = text(&info.artist) {
        ifd0.push((0x013B, Value::Ascii(artist)));
    }
    ifd0.push((0x0131, Value::Ascii("Pictotoy (LibRaw)".into())));

    let mut exif = Vec::new();
    if info.shutter > 0.0 {
        exif.push((0x829A, Value::Rational(vec![rational(f64::from(info.shutter))])));
    }
    if info.aperture > 0.0 {
        exif.push((0x829D, Value::Rational(vec![rational(f64::from(info.aperture))])));
    }
    if info.iso > 0.0 {
        exif.push((0x8827, Value::Short(info.iso.round().min(65535.0) as u16)));
    }
    if info.focal_len > 0.0 {
        exif.push((0x920A, Value::Rational(vec![rational(f64::from(info.focal_len))])));
    }
    if let Some(lens) = text(&info.lens) {
        exif.push((0xA434, Value::Ascii(lens)));
    }
    if let Some(when) = text(&info.datetime) {
        exif.push((0x9003, Value::Ascii(when.clone())));
        ifd0.push((0x0132, Value::Ascii(when)));
    }

    let mut gps = Vec::new();
    if info.has_gps != 0 {
        let dms = |v: [f32; 3]| Value::Rational(v.iter().map(|&x| rational(f64::from(x).max(0.0))).collect());
        let reference = |c: std::ffi::c_char, fallback: &str| {
            let c = c as u8 as char;
            if c.is_ascii_alphabetic() { c.to_string() } else { fallback.to_string() }
        };
        gps.push((0x0000, Value::Byte(vec![2, 3, 0, 0])));
        gps.push((0x0001, Value::Ascii(reference(info.latref, "N"))));
        gps.push((0x0002, dms(info.latitude)));
        gps.push((0x0003, Value::Ascii(reference(info.longref, "E"))));
        gps.push((0x0004, dms(info.longitude)));
        if info.altitude != 0.0 {
            gps.push((0x0005, Value::Byte(vec![u8::from(info.altref != 0)])));
            gps.push((0x0006, Value::Rational(vec![rational(f64::from(info.altitude.abs()))])));
        }
    }
    build(ifd0, exif, gps)
}
