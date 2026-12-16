//! HEIF-family decoding and AVIF encoding.
//!
//! HEIC decode order: the operating system's codec first (Windows Imaging Component, Apple
//! ImageIO), then libheif + libde265. libheif is still used to read the container (ICC, nclx,
//! EXIF, XMP, gain-map presence) because the OS APIs expose those inconsistently. 10/12-bit
//! HEIC goes straight to libheif, because OS codecs may hand back 8-bit pixels for it.
//!
//! AVIF is decoded and encoded by libheif with its AV1 (aom) plugin.

use super::{Decoded, os_heic};
use crate::{
    error::{Error, Result},
    registry::FormatId,
};

/// (can decode AV1, can encode AV1) in this build.
pub fn av1_support() -> (bool, bool) {
    #[cfg(feature = "libheif")]
    {
        ffi::init();
        unsafe {
            (
                libheif_sys::heif_have_decoder_for_format(libheif_sys::heif_compression_format_heif_compression_AV1)
                    != 0,
                libheif_sys::heif_have_encoder_for_format(libheif_sys::heif_compression_format_heif_compression_AV1)
                    != 0,
            )
        }
    }
    #[cfg(not(feature = "libheif"))]
    {
        (false, false)
    }
}

pub fn decode_with_os_first(bytes: &[u8], format: FormatId) -> Result<Decoded> {
    // Container facts (dims after transforms, bit depth, metadata) from libheif when present.
    #[cfg(feature = "libheif")]
    let container = ffi::Container::read(bytes, format).ok();
    #[cfg(not(feature = "libheif"))]
    let container: Option<()> = None;

    let mut attempts: Vec<String> = Vec::new();

    if format == FormatId::Heic {
        #[cfg(feature = "libheif")]
        let high_bit_depth = container.as_ref().is_some_and(|c| c.luma_bits > 8);
        #[cfg(not(feature = "libheif"))]
        let high_bit_depth = false;

        if !high_bit_depth {
            match os_heic::decode(bytes) {
                Some(Ok(mut decoded)) => {
                    #[cfg(feature = "libheif")]
                    if let Some(c) = &container {
                        let (w, h) = upright_dims(&decoded);
                        if (w, h) == (c.width, c.height) {
                            c.fill(&mut decoded);
                            return Ok(decoded);
                        }
                        attempts.push(format!(
                            "{} returned {w}×{h} but the file is {}×{}; using libheif",
                            decoded.info.decoder, c.width, c.height
                        ));
                    } else {
                        return Ok(decoded);
                    }
                    #[cfg(not(feature = "libheif"))]
                    {
                        let _ = &container;
                        decoded.meta = Default::default();
                        return Ok(decoded);
                    }
                }
                Some(Err(reason)) => attempts.push(reason),
                None => {}
            }
        }
    }

    #[cfg(feature = "libheif")]
    {
        let _ = container;
        ffi::decode(bytes, format).map_err(|e| match e {
            Error::Decode { format, detail } if !attempts.is_empty() => {
                Error::Decode { format, detail: format!("{}; libheif: {detail}", attempts.join("; ")) }
            }
            other => other,
        })
    }
    #[cfg(not(feature = "libheif"))]
    {
        let _ = container;
        Err(Error::decode(
            format,
            if attempts.is_empty() {
                "this build has no libheif fallback".to_string()
            } else {
                format!("{}; this build has no libheif fallback", attempts.join("; "))
            },
        ))
    }
}

/// Dimensions after the decoder's orientation is applied (what libheif reports).
#[allow(dead_code)]
fn upright_dims(decoded: &Decoded) -> (u32, u32) {
    let (w, h) = (decoded.image.width(), decoded.image.height());
    if (5..=8).contains(&decoded.info.orientation) { (h, w) } else { (w, h) }
}

pub struct AvifOptions {
    pub lossless: bool,
    pub quality: u8,
    /// 8, 10 or 12.
    pub bit_depth: u8,
}

#[cfg(feature = "libheif")]
pub use ffi::encode_avif;

/// Decode with libheif only, skipping the OS codec (for cross-checking decoders).
#[cfg(feature = "libheif")]
pub fn decode_libheif_only(bytes: &[u8]) -> Result<Decoded> {
    let format = crate::registry::sniff(bytes).ok_or(Error::UnknownFormat)?;
    let mut decoded = ffi::decode(bytes, format)?;
    super::finish(&mut decoded);
    Ok(decoded)
}

#[cfg(not(feature = "libheif"))]
pub fn encode_avif(
    _image: &image::DynamicImage,
    _meta: &crate::metadata::Metadata,
    _cicp: Option<crate::color::Cicp>,
    _options: &AvifOptions,
) -> Result<Vec<u8>> {
    Err(Error::WriteUnsupported(FormatId::Avif))
}

#[cfg(feature = "libheif")]
mod ffi {
    use std::{ffi::CStr, ptr, sync::Once};

    use image::{DynamicImage, ImageBuffer, Luma, LumaA, Rgb, Rgba};
    use libheif_sys as lh;

    use super::AvifOptions;
    use crate::{
        codecs::{Decoded, SourceInfo, check_size},
        color::Cicp,
        error::{Error, Result},
        metadata::{self, Metadata},
        registry::FormatId,
    };

    pub fn init() {
        static INIT: Once = Once::new();
        INIT.call_once(|| unsafe {
            lh::heif_init(ptr::null_mut());
        });
    }

    fn check(err: lh::heif_error) -> std::result::Result<(), String> {
        if err.code == lh::heif_error_code_heif_error_Ok {
            return Ok(());
        }
        let message = if err.message.is_null() {
            "unknown libheif error".to_string()
        } else {
            unsafe { CStr::from_ptr(err.message) }.to_string_lossy().into_owned()
        };
        Err(message)
    }

    struct Context(*mut lh::heif_context);
    impl Drop for Context {
        fn drop(&mut self) {
            unsafe { lh::heif_context_free(self.0) }
        }
    }

    struct Handle(*mut lh::heif_image_handle);
    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe { lh::heif_image_handle_release(self.0) }
        }
    }

    struct Image(*mut lh::heif_image);
    impl Drop for Image {
        fn drop(&mut self) {
            unsafe { lh::heif_image_release(self.0) }
        }
    }

    /// A parsed HEIF file. Borrows `bytes` (libheif reads without copying).
    pub struct Container<'a> {
        _bytes: &'a [u8],
        _ctx: Context,
        handle: Handle,
        pub width: u32,
        pub height: u32,
        pub luma_bits: u8,
        pub alpha: bool,
        format: FormatId,
    }

    impl<'a> Container<'a> {
        pub fn read(bytes: &'a [u8], format: FormatId) -> Result<Self> {
            init();
            let err = |e: String| Error::decode(format, e);
            unsafe {
                let ctx = Context(lh::heif_context_alloc());
                check(lh::heif_context_read_from_memory_without_copy(
                    ctx.0,
                    bytes.as_ptr().cast(),
                    bytes.len(),
                    ptr::null(),
                ))
                .map_err(err)?;
                let mut handle = ptr::null_mut();
                check(lh::heif_context_get_primary_image_handle(ctx.0, &mut handle)).map_err(err)?;
                let handle = Handle(handle);
                let width = lh::heif_image_handle_get_width(handle.0).max(0) as u32;
                let height = lh::heif_image_handle_get_height(handle.0).max(0) as u32;
                let luma_bits = lh::heif_image_handle_get_luma_bits_per_pixel(handle.0).clamp(0, 16) as u8;
                let alpha = lh::heif_image_handle_has_alpha_channel(handle.0) != 0;
                Ok(Self { _bytes: bytes, _ctx: ctx, handle, width, height, luma_bits, alpha, format })
            }
        }

        fn icc(&self) -> Option<Vec<u8>> {
            unsafe {
                let ty = lh::heif_image_handle_get_color_profile_type(self.handle.0);
                if ty != lh::heif_color_profile_type_heif_color_profile_type_prof
                    && ty != lh::heif_color_profile_type_heif_color_profile_type_rICC
                {
                    return None;
                }
                let size = lh::heif_image_handle_get_raw_color_profile_size(self.handle.0);
                if size < 132 {
                    return None;
                }
                let mut data = vec![0u8; size];
                check(lh::heif_image_handle_get_raw_color_profile(self.handle.0, data.as_mut_ptr().cast())).ok()?;
                Some(data)
            }
        }

        fn cicp(&self) -> Option<Cicp> {
            unsafe {
                let mut nclx = ptr::null_mut();
                check(lh::heif_image_handle_get_nclx_color_profile(self.handle.0, &mut nclx)).ok()?;
                if nclx.is_null() {
                    return None;
                }
                let n = &*nclx;
                let cicp = Cicp {
                    primaries: n.color_primaries as u16,
                    transfer: n.transfer_characteristics as u16,
                    matrix: n.matrix_coefficients as u16,
                    full_range: n.full_range_flag != 0,
                };
                lh::heif_nclx_color_profile_free(nclx);
                Some(cicp)
            }
        }

        fn metadata_blocks(&self) -> Vec<(String, String, Vec<u8>)> {
            unsafe {
                let h = self.handle.0;
                let count = lh::heif_image_handle_get_number_of_metadata_blocks(h, ptr::null());
                if count <= 0 {
                    return Vec::new();
                }
                let mut ids = vec![0 as lh::heif_item_id; count as usize];
                let n = lh::heif_image_handle_get_list_of_metadata_block_IDs(h, ptr::null(), ids.as_mut_ptr(), count);
                ids.truncate(n.max(0) as usize);
                ids.into_iter()
                    .filter_map(|id| {
                        let cstr = |p: *const libc::c_char| {
                            (!p.is_null()).then(|| CStr::from_ptr(p).to_string_lossy().into_owned()).unwrap_or_default()
                        };
                        let ty = cstr(lh::heif_image_handle_get_metadata_type(h, id));
                        let content = cstr(lh::heif_image_handle_get_metadata_content_type(h, id));
                        let size = lh::heif_image_handle_get_metadata_size(h, id);
                        let mut data = vec![0u8; size];
                        check(lh::heif_image_handle_get_metadata(h, id, data.as_mut_ptr().cast())).ok()?;
                        Some((ty, content, data))
                    })
                    .collect()
            }
        }

        fn has_gain_map(&self) -> bool {
            unsafe {
                let h = self.handle.0;
                let count = lh::heif_image_handle_get_number_of_auxiliary_images(h, 0);
                if count <= 0 {
                    return false;
                }
                let mut ids = vec![0 as lh::heif_item_id; count as usize];
                let n = lh::heif_image_handle_get_list_of_auxiliary_image_IDs(h, 0, ids.as_mut_ptr(), count);
                ids.truncate(n.max(0) as usize);
                ids.into_iter().any(|id| {
                    let mut aux = ptr::null_mut();
                    if check(lh::heif_image_handle_get_auxiliary_image_handle(h, id, &mut aux)).is_err() {
                        return false;
                    }
                    let aux = Handle(aux);
                    let mut ty: *const libc::c_char = ptr::null();
                    if check(lh::heif_image_handle_get_auxiliary_type(aux.0, &mut ty)).is_err() || ty.is_null() {
                        return false;
                    }
                    let is_gain_map = CStr::from_ptr(ty).to_string_lossy().contains("hdrgainmap");
                    lh::heif_image_handle_release_auxiliary_type(aux.0, &mut ty);
                    is_gain_map
                })
            }
        }

        pub fn metadata(&self) -> Metadata {
            let mut meta = Metadata { icc: self.icc(), ..Default::default() };
            for (ty, content, data) in self.metadata_blocks() {
                if ty == "Exif" && meta.exif.is_none() {
                    meta.exif = metadata::normalize_exif(&data);
                } else if ty == "mime" && content.contains("rdf+xml") && meta.xmp.is_none() {
                    meta.xmp = metadata::normalize_xmp(&data);
                }
            }
            meta
        }

        /// Add container facts to pixels decoded by an OS codec.
        pub fn fill(&self, decoded: &mut Decoded) {
            decoded.meta = self.metadata();
            decoded.info.cicp = self.cicp();
            decoded.info.gain_map = self.has_gain_map();
            decoded.info.bit_depth = self.luma_bits.max(8);
        }

        fn is_monochrome(&self) -> bool {
            unsafe {
                let (mut cs, mut chroma) = (0, 0);
                check(lh::heif_image_handle_get_preferred_decoding_colorspace(self.handle.0, &mut cs, &mut chroma))
                    .is_ok()
                    && cs == lh::heif_colorspace_heif_colorspace_monochrome
            }
        }

        fn decode_pixels(&self) -> Result<DynamicImage> {
            let format = self.format;
            let err = |e: String| Error::decode(format, e);
            check_size(format, self.width, self.height)?;
            let high = self.luma_bits > 8;
            let mono = self.is_monochrome();
            unsafe {
                let options = lh::heif_decoding_options_alloc();
                (*options).convert_hdr_to_8bit = 0;
                (*options).ignore_transformations = 0;
                let (colorspace, chroma) = if mono {
                    (lh::heif_colorspace_heif_colorspace_monochrome, lh::heif_chroma_heif_chroma_monochrome)
                } else {
                    let chroma = match (high, self.alpha) {
                        (false, false) => lh::heif_chroma_heif_chroma_interleaved_RGB,
                        (false, true) => lh::heif_chroma_heif_chroma_interleaved_RGBA,
                        (true, false) => lh::heif_chroma_heif_chroma_interleaved_RRGGBB_LE,
                        (true, true) => lh::heif_chroma_heif_chroma_interleaved_RRGGBBAA_LE,
                    };
                    (lh::heif_colorspace_heif_colorspace_RGB, chroma)
                };
                let mut img = ptr::null_mut();
                let result = check(lh::heif_decode_image(self.handle.0, &mut img, colorspace, chroma, options));
                lh::heif_decoding_options_free(options);
                result.map_err(err)?;
                let img = Image(img);
                let premultiplied = lh::heif_image_is_premultiplied_alpha(img.0) != 0;

                let image = if mono {
                    let y = plane(&img, lh::heif_channel_heif_channel_Y)?;
                    let a = self.alpha.then(|| plane(&img, lh::heif_channel_heif_channel_Alpha)).transpose()?;
                    let bits = lh::heif_image_get_bits_per_pixel_range(img.0, lh::heif_channel_heif_channel_Y);
                    let (w, h) = (y.width, y.height);
                    let ch = if a.is_some() { 2 } else { 1 };
                    if bits > 8 {
                        let mut out = Vec::with_capacity(w * h * ch);
                        for row in 0..h {
                            for x in 0..w {
                                out.push(widen(y.u16(row, x), bits as u8));
                                if let Some(a) = &a {
                                    out.push(widen(a.u16(row, x), bits as u8));
                                }
                            }
                        }
                        if ch == 2 {
                            DynamicImage::ImageLumaA16(
                                ImageBuffer::<LumaA<u16>, _>::from_raw(w as u32, h as u32, out).unwrap(),
                            )
                        } else {
                            DynamicImage::ImageLuma16(
                                ImageBuffer::<Luma<u16>, _>::from_raw(w as u32, h as u32, out).unwrap(),
                            )
                        }
                    } else {
                        let mut out = Vec::with_capacity(w * h * ch);
                        for row in 0..h {
                            for x in 0..w {
                                out.push(y.row(row)[x]);
                                if let Some(a) = &a {
                                    out.push(a.row(row)[x]);
                                }
                            }
                        }
                        if ch == 2 {
                            DynamicImage::ImageLumaA8(
                                ImageBuffer::<LumaA<u8>, _>::from_raw(w as u32, h as u32, out).unwrap(),
                            )
                        } else {
                            DynamicImage::ImageLuma8(
                                ImageBuffer::<Luma<u8>, _>::from_raw(w as u32, h as u32, out).unwrap(),
                            )
                        }
                    }
                } else {
                    let p = plane(&img, lh::heif_channel_heif_channel_interleaved)?;
                    let ch = if self.alpha { 4 } else { 3 };
                    let (w, h) = (p.width, p.height);
                    if high {
                        let bits =
                            lh::heif_image_get_bits_per_pixel_range(img.0, lh::heif_channel_heif_channel_interleaved);
                        let mut out = Vec::with_capacity(w * h * ch);
                        for row in 0..h {
                            for i in 0..w * ch {
                                out.push(widen(p.u16(row, i), bits as u8));
                            }
                        }
                        if ch == 4 {
                            let mut b = ImageBuffer::<Rgba<u16>, _>::from_raw(w as u32, h as u32, out).unwrap();
                            if premultiplied {
                                for px in b.pixels_mut() {
                                    let a = px[3] as u32;
                                    if a != 0 && a != 65535 {
                                        for c in 0..3 {
                                            px[c] = ((px[c] as u32 * 65535 + a / 2) / a).min(65535) as u16;
                                        }
                                    }
                                }
                            }
                            DynamicImage::ImageRgba16(b)
                        } else {
                            DynamicImage::ImageRgb16(
                                ImageBuffer::<Rgb<u16>, _>::from_raw(w as u32, h as u32, out).unwrap(),
                            )
                        }
                    } else {
                        let mut out = Vec::with_capacity(w * h * ch);
                        for row in 0..h {
                            out.extend_from_slice(&p.row(row)[..w * ch]);
                        }
                        if ch == 4 {
                            let mut b = ImageBuffer::<Rgba<u8>, _>::from_raw(w as u32, h as u32, out).unwrap();
                            if premultiplied {
                                for px in b.pixels_mut() {
                                    let a = px[3] as u32;
                                    if a != 0 && a != 255 {
                                        for c in 0..3 {
                                            px[c] = ((px[c] as u32 * 255 + a / 2) / a).min(255) as u8;
                                        }
                                    }
                                }
                            }
                            DynamicImage::ImageRgba8(b)
                        } else {
                            DynamicImage::ImageRgb8(
                                ImageBuffer::<Rgb<u8>, _>::from_raw(w as u32, h as u32, out).unwrap(),
                            )
                        }
                    }
                };
                Ok(image)
            }
        }
    }

    /// Scale an n-bit sample to the full 16-bit range by bit replication (exact for 0 and max).
    fn widen(v: u16, bits: u8) -> u16 {
        if bits >= 16 || bits == 0 {
            return v;
        }
        let v = v as u32 & ((1 << bits) - 1);
        ((v << (16 - bits)) | (v >> (2 * bits as u32).saturating_sub(16))) as u16
    }

    /// Reduce a 16-bit sample to n bits with rounding.
    fn narrow(v: u16, bits: u8) -> u16 {
        let max = (1u32 << bits) - 1;
        ((v as u32 * max + 32767) / 65535) as u16
    }

    struct PlaneRef<'a> {
        data: &'a [u8],
        stride: usize,
        width: usize,
        height: usize,
    }

    impl PlaneRef<'_> {
        fn row(&self, y: usize) -> &[u8] {
            &self.data[y * self.stride..]
        }
        fn u16(&self, y: usize, i: usize) -> u16 {
            let at = y * self.stride + i * 2;
            u16::from_le_bytes([self.data[at], self.data[at + 1]])
        }
    }

    fn plane(img: &Image, channel: lh::heif_channel) -> Result<PlaneRef<'_>> {
        unsafe {
            let mut stride = 0;
            let data = lh::heif_image_get_plane_readonly(img.0, channel, &mut stride);
            // Interleaved planes report the image size; separate planes their own.
            let w = lh::heif_image_get_width(img.0, channel);
            let h = lh::heif_image_get_height(img.0, channel);
            if data.is_null() || stride <= 0 || w <= 0 || h <= 0 {
                return Err(Error::decode(FormatId::Heic, "decoder returned no pixel plane"));
            }
            let (stride, h) = (stride as usize, h as usize);
            Ok(PlaneRef { data: std::slice::from_raw_parts(data, stride * h), stride, width: w as usize, height: h })
        }
    }

    pub fn decode(bytes: &[u8], format: FormatId) -> Result<Decoded> {
        let container = Container::read(bytes, format)?;
        let image = container.decode_pixels()?;
        let (bit_depth, float, channels, alpha, grayscale) = crate::codecs::layout_of(&image);
        let _ = (bit_depth, float);
        let mut decoded = Decoded {
            info: SourceInfo {
                format,
                width: image.width(),
                height: image.height(),
                bit_depth: container.luma_bits.max(8),
                float: false,
                channels,
                alpha,
                grayscale,
                cicp: None,
                gain_map: false,
                animated: false,
                cmyk: false,
                decoder: "libheif",
                // libheif already applied irot/imir; the EXIF tag must not rotate again.
                orientation: 1,
                frames: 1,
                pages: None,
                rendered_dpi: None,
            },
            image,
            meta: Metadata::default(),
            frames: Vec::new(),
        };
        container.fill(&mut decoded);
        decoded.info.bit_depth = container.luma_bits.max(8);
        Ok(decoded)
    }

    unsafe extern "C" fn write_to_vec(
        _ctx: *mut lh::heif_context,
        data: *const libc::c_void,
        size: usize,
        userdata: *mut libc::c_void,
    ) -> lh::heif_error {
        let out = unsafe { &mut *userdata.cast::<Vec<u8>>() };
        out.extend_from_slice(unsafe { std::slice::from_raw_parts(data.cast::<u8>(), size) });
        lh::heif_error { code: lh::heif_error_code_heif_error_Ok, subcode: 0, message: c"ok".as_ptr() }
    }

    pub fn encode_avif(
        image: &DynamicImage,
        meta: &Metadata,
        cicp: Option<Cicp>,
        options: &AvifOptions,
    ) -> Result<Vec<u8>> {
        init();
        let fmt = FormatId::Avif;
        let err = |e: String| Error::encode(fmt, e);
        let (w, h) = (image.width() as i32, image.height() as i32);
        let gray = !image.color().has_color();
        let alpha = image.color().has_alpha();
        let bits = options.bit_depth;

        unsafe {
            let ctx = Context(lh::heif_context_alloc());
            let mut encoder = ptr::null_mut();
            check(lh::heif_context_get_encoder_for_format(
                ctx.0,
                lh::heif_compression_format_heif_compression_AV1,
                &mut encoder,
            ))
            .map_err(err)?;
            struct Encoder(*mut lh::heif_encoder);
            impl Drop for Encoder {
                fn drop(&mut self) {
                    unsafe { lh::heif_encoder_release(self.0) }
                }
            }
            let encoder = Encoder(encoder);
            if options.lossless {
                check(lh::heif_encoder_set_lossless(encoder.0, 1)).map_err(err)?;
            } else {
                check(lh::heif_encoder_set_lossless(encoder.0, 0)).map_err(err)?;
                check(lh::heif_encoder_set_lossy_quality(encoder.0, options.quality.min(100) as i32)).map_err(err)?;
            }
            // Full-resolution chroma: never subsample color detail away.
            if !gray {
                let _ = check(lh::heif_encoder_set_parameter_string(encoder.0, c"chroma".as_ptr(), c"444".as_ptr()));
            }

            let mut img = ptr::null_mut();
            let (colorspace, chroma) = if gray {
                (lh::heif_colorspace_heif_colorspace_monochrome, lh::heif_chroma_heif_chroma_monochrome)
            } else {
                let chroma = match (bits > 8, alpha) {
                    (false, false) => lh::heif_chroma_heif_chroma_interleaved_RGB,
                    (false, true) => lh::heif_chroma_heif_chroma_interleaved_RGBA,
                    (true, false) => lh::heif_chroma_heif_chroma_interleaved_RRGGBB_LE,
                    (true, true) => lh::heif_chroma_heif_chroma_interleaved_RRGGBBAA_LE,
                };
                (lh::heif_colorspace_heif_colorspace_RGB, chroma)
            };
            check(lh::heif_image_create(w, h, colorspace, chroma, &mut img)).map_err(err)?;
            let img = Image(img);

            let fill = |channel: lh::heif_channel, samples: &dyn Fn(usize, usize, &mut [u8])| -> Result<()> {
                check(lh::heif_image_add_plane(img.0, channel, w, h, bits as i32)).map_err(err)?;
                let mut stride = 0;
                let data = lh::heif_image_get_plane(img.0, channel, &mut stride);
                if data.is_null() {
                    return Err(err("could not allocate an image plane".into()));
                }
                let stride = stride as usize;
                let buf = std::slice::from_raw_parts_mut(data, stride * h as usize);
                for y in 0..h as usize {
                    samples(y, stride, &mut buf[y * stride..(y + 1) * stride]);
                }
                Ok(())
            };

            if gray {
                let la = image.to_luma_alpha16();
                let la = &la;
                let put = |c: usize| {
                    move |y: usize, _stride: usize, row: &mut [u8]| {
                        for x in 0..w as usize {
                            let v = la.get_pixel(x as u32, y as u32)[c];
                            if bits > 8 {
                                row[x * 2..x * 2 + 2].copy_from_slice(&narrow(v, bits).to_le_bytes());
                            } else {
                                row[x] = narrow(v, 8) as u8;
                            }
                        }
                    }
                };
                fill(lh::heif_channel_heif_channel_Y, &put(0))?;
                if alpha {
                    fill(lh::heif_channel_heif_channel_Alpha, &put(1))?;
                }
            } else if bits > 8 {
                let ch = if alpha { 4 } else { 3 };
                let src: Vec<u16> = if alpha { image.to_rgba16().into_raw() } else { image.to_rgb16().into_raw() };
                fill(lh::heif_channel_heif_channel_interleaved, &|y, _s, row: &mut [u8]| {
                    let line = &src[y * w as usize * ch..(y + 1) * w as usize * ch];
                    for (i, &v) in line.iter().enumerate() {
                        row[i * 2..i * 2 + 2].copy_from_slice(&narrow(v, bits).to_le_bytes());
                    }
                })?;
            } else {
                let ch = if alpha { 4 } else { 3 };
                let src: Vec<u8> = if alpha { image.to_rgba8().into_raw() } else { image.to_rgb8().into_raw() };
                fill(lh::heif_channel_heif_channel_interleaved, &|y, _s, row: &mut [u8]| {
                    let n = w as usize * ch;
                    row[..n].copy_from_slice(&src[y * n..(y + 1) * n]);
                })?;
            }

            if let Some(icc) = &meta.icc {
                check(lh::heif_image_set_raw_color_profile(img.0, c"prof".as_ptr(), icc.as_ptr().cast(), icc.len()))
                    .map_err(err)?;
            }
            let nclx = lh::heif_nclx_color_profile_alloc();
            {
                let n = &mut *nclx;
                // With an ICC profile, the profile is authoritative; nclx then only signals the
                // matrix. Without one, carry the source's CICP, or sRGB if it had none.
                let (p, t) = match (&meta.icc, cicp) {
                    (Some(_), _) => (2, 2),
                    (None, Some(c)) => (c.primaries, c.transfer),
                    (None, None) => (1, 13),
                };
                n.color_primaries = p as _;
                n.transfer_characteristics = t as _;
                // Lossless needs the identity matrix (RGB stored directly); lossy uses BT.601.
                // Monochrome has no chroma, and aom rejects identity with 4:0:0.
                n.matrix_coefficients = if options.lossless && !gray { 0 } else { 6 } as _;
                n.full_range_flag = 1;
            }
            let set = check(lh::heif_image_set_nclx_color_profile(img.0, nclx));
            lh::heif_nclx_color_profile_free(nclx);
            set.map_err(err)?;

            let enc_options = lh::heif_encoding_options_alloc();
            (*enc_options).save_alpha_channel = 1;
            (*enc_options).save_two_colr_boxes_when_ICC_and_nclx_available = 1;
            let mut handle = ptr::null_mut();
            let encoded = check(lh::heif_context_encode_image(ctx.0, img.0, encoder.0, enc_options, &mut handle));
            lh::heif_encoding_options_free(enc_options);
            encoded.map_err(err)?;
            let handle = Handle(handle);

            if let Some(exif) = &meta.exif {
                check(lh::heif_context_add_exif_metadata(ctx.0, handle.0, exif.as_ptr().cast(), exif.len() as i32))
                    .map_err(err)?;
            }
            if let Some(xmp) = &meta.xmp {
                check(lh::heif_context_add_XMP_metadata(ctx.0, handle.0, xmp.as_ptr().cast(), xmp.len() as i32))
                    .map_err(err)?;
            }

            let mut out: Vec<u8> = Vec::new();
            let mut writer = lh::heif_writer { writer_api_version: 1, write: Some(write_to_vec) };
            check(lh::heif_context_write(ctx.0, &mut writer, (&mut out as *mut Vec<u8>).cast())).map_err(err)?;
            Ok(out)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn widen_and_narrow_are_inverse_and_exact_at_ends() {
            for bits in [10u8, 12] {
                let max = (1u16 << bits) - 1;
                assert_eq!(widen(0, bits), 0);
                assert_eq!(widen(max, bits), 65535);
                for v in 0..=max {
                    assert_eq!(narrow(widen(v, bits), bits), v);
                }
            }
        }
    }
}
