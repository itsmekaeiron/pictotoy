//! HEIC/HEIF decoding.
//!
//! Strategy: use the operating system's codec first (Windows Imaging Component on Windows,
//! Apple ImageIO on macOS), because it is hardware-accelerated and already licensed for HEVC.
//! When the OS codec is missing (e.g. Windows without the HEVC Video Extensions) or fails,
//! fall back to libheif + libde265 (both LGPL, dynamically linked). Linux goes straight to
//! libheif.
//!
//! This module currently produces an 8-bit RGBA *preview*. The Phase 2 conversion pipeline
//! decodes at source bit depth with ICC/EXIF through libheif's full API instead.

use std::{fmt, fs, path::Path};

/// Hard cap on a decoded preview buffer so a hostile header can't exhaust memory.
const MAX_PREVIEW_BYTES: usize = 512 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum HeicDecoder {
    WindowsWic,
    AppleImageIo,
    LibHeif,
}

#[derive(Debug, PartialEq, Eq)]
pub struct HeicRgba8Preview {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub decoder: HeicDecoder,
}

#[derive(Debug)]
pub enum HeicError {
    Io(std::io::Error),
    /// Every decoder that was tried failed; each entry is (decoder, reason).
    AllDecodersFailed(Vec<(&'static str, String)>),
}

impl fmt::Display for HeicError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "Could not read the HEIC file: {error}"),
            Self::AllDecodersFailed(attempts) => {
                write!(f, "No HEIC decoder could read this image")?;
                for (decoder, reason) in attempts {
                    write!(f, "; {decoder}: {reason}")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for HeicError {}

pub fn decode_preview(path: &Path) -> Result<HeicRgba8Preview, HeicError> {
    let bytes = fs::read(path).map_err(HeicError::Io)?;
    decode_preview_bytes(&bytes)
}

pub fn decode_preview_bytes(bytes: &[u8]) -> Result<HeicRgba8Preview, HeicError> {
    let mut attempts = Vec::new();

    if let Some((name, result)) = platform::decode(bytes) {
        match result {
            Ok(preview) => return Ok(preview),
            Err(reason) => attempts.push((name, reason)),
        }
    }

    match fallback::decode(bytes) {
        Ok(preview) => Ok(preview),
        Err(reason) => {
            attempts.push(("libheif", reason));
            Err(HeicError::AllDecodersFailed(attempts))
        }
    }
}

fn preview_buffer_len(width: u32, height: u32) -> Result<usize, String> {
    let len = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| "image dimensions overflow the address space".to_string())?;
    if width == 0 || height == 0 || len > MAX_PREVIEW_BYTES {
        return Err(format!(
            "image is {width}×{height}, which is empty or exceeds the {} MiB preview limit",
            MAX_PREVIEW_BYTES / (1024 * 1024)
        ));
    }
    Ok(len)
}

/// Copies `height` rows of `width` RGBA pixels out of a buffer whose rows are `stride` bytes apart.
#[cfg_attr(not(feature = "libheif"), allow(dead_code))]
fn copy_rgba_rows(width: u32, height: u32, stride: usize, source: &[u8]) -> Result<Vec<u8>, String> {
    let expected_len = preview_buffer_len(width, height)?;
    let row_len = width as usize * 4;
    if stride < row_len {
        return Err("decoder returned a row stride smaller than the image width".to_string());
    }
    // The last row does not need trailing padding.
    let needed = stride
        .checked_mul(height as usize - 1)
        .and_then(|n| n.checked_add(row_len))
        .ok_or_else(|| "decoder buffer dimensions overflowed".to_string())?;
    if source.len() < needed {
        return Err("decoder returned a truncated pixel buffer".to_string());
    }

    let mut rgba = Vec::new();
    rgba.try_reserve_exact(expected_len)
        .map_err(|error| format!("could not allocate preview buffer: {error}"))?;
    for row in 0..height as usize {
        let start = row * stride;
        rgba.extend_from_slice(&source[start..start + row_len]);
    }
    Ok(rgba)
}

#[cfg(feature = "libheif")]
mod fallback {
    use libheif_rs::{ColorSpace, HeifContext, LibHeif, RgbChroma};

    use super::{HeicDecoder, HeicRgba8Preview, copy_rgba_rows};

    pub(super) fn decode(bytes: &[u8]) -> Result<HeicRgba8Preview, String> {
        let context = HeifContext::read_from_bytes(bytes)
            .map_err(|error| format!("could not parse the HEIF container: {error}"))?;
        let handle = context
            .primary_image_handle()
            .map_err(|error| format!("no primary image: {error}"))?;
        let image = LibHeif::new()
            .decode(&handle, ColorSpace::Rgb(RgbChroma::Rgba), None)
            .map_err(|error| format!("libde265 could not decode the image: {error}"))?;
        // Use the decoded image's size: it reflects transformations (rotation/crop) libheif applied.
        let (width, height) = (image.width(), image.height());
        let plane = image
            .planes()
            .interleaved
            .ok_or_else(|| "libheif returned no interleaved RGBA plane".to_string())?;
        let rgba = copy_rgba_rows(width, height, plane.stride, plane.data)?;
        Ok(HeicRgba8Preview { width, height, rgba, decoder: HeicDecoder::LibHeif })
    }
}

#[cfg(not(feature = "libheif"))]
mod fallback {
    use super::HeicRgba8Preview;

    pub(super) fn decode(_bytes: &[u8]) -> Result<HeicRgba8Preview, String> {
        Err("this build was compiled without the libheif fallback".to_string())
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use windows::Win32::{
        Foundation::RPC_E_CHANGED_MODE,
        Graphics::Imaging::{
            CLSID_WICImagingFactory, GUID_WICPixelFormat32bppRGBA, IWICImagingFactory,
            WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
        },
        System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize},
    };

    use super::{HeicDecoder, HeicRgba8Preview, preview_buffer_len};

    const NAME: &str = "Windows Imaging Component";

    pub(super) fn decode(bytes: &[u8]) -> Option<(&'static str, Result<HeicRgba8Preview, String>)> {
        Some((NAME, decode_with_wic(bytes)))
    }

    /// Balances a successful CoInitializeEx. Not created when the thread already had a
    /// different apartment (RPC_E_CHANGED_MODE): COM is usable then, but we must not uninit it.
    struct ComGuard;

    impl Drop for ComGuard {
        fn drop(&mut self) {
            unsafe { CoUninitialize() };
        }
    }

    fn decode_with_wic(bytes: &[u8]) -> Result<HeicRgba8Preview, String> {
        if u32::try_from(bytes.len()).is_err() {
            return Err("file is larger than a WIC memory stream can hold".to_string());
        }

        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let _guard = if hr.is_ok() {
            Some(ComGuard)
        } else if hr == RPC_E_CHANGED_MODE {
            None
        } else {
            return Err(format!("could not initialize COM: {}", windows::core::Error::from(hr)));
        };

        unsafe {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| format!("could not create the imaging factory: {e}"))?;
            let stream = factory.CreateStream().map_err(|e| format!("could not create a stream: {e}"))?;
            // The stream borrows `bytes` without copying; `bytes` outlives every use below.
            stream
                .InitializeFromMemory(bytes)
                .map_err(|e| format!("could not wrap the file in a stream: {e}"))?;
            let decoder = factory
                .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
                .map_err(|e| {
                    format!("no installed codec can open it (the HEIF/HEVC Image Extensions may be missing): {e}")
                })?;
            let frame = decoder.GetFrame(0).map_err(|e| format!("could not read the first frame: {e}"))?;

            let (mut width, mut height) = (0u32, 0u32);
            frame
                .GetSize(&mut width, &mut height)
                .map_err(|e| format!("could not read the dimensions: {e}"))?;
            let len = preview_buffer_len(width, height)?;

            let converter = factory
                .CreateFormatConverter()
                .map_err(|e| format!("could not create a pixel converter: {e}"))?;
            converter
                .Initialize(
                    &frame,
                    &GUID_WICPixelFormat32bppRGBA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .map_err(|e| format!("could not convert pixels to RGBA: {e}"))?;

            let mut rgba = Vec::new();
            rgba.try_reserve_exact(len)
                .map_err(|e| format!("could not allocate the preview buffer: {e}"))?;
            rgba.resize(len, 0);
            converter
                .CopyPixels(std::ptr::null(), width * 4, &mut rgba)
                .map_err(|e| format!("could not copy the decoded pixels: {e}"))?;

            Ok(HeicRgba8Preview { width, height, rgba, decoder: HeicDecoder::WindowsWic })
        }
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use objc2_core_foundation::{CFData, CGPoint, CGRect, CGSize};
    use objc2_core_graphics::{
        CGBitmapContextCreate, CGBitmapContextGetData, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo,
    };
    use objc2_image_io::CGImageSource;

    use super::{HeicDecoder, HeicRgba8Preview, preview_buffer_len};

    const NAME: &str = "Apple ImageIO";

    pub(super) fn decode(bytes: &[u8]) -> Option<(&'static str, Result<HeicRgba8Preview, String>)> {
        Some((NAME, decode_with_image_io(bytes)))
    }

    fn decode_with_image_io(bytes: &[u8]) -> Result<HeicRgba8Preview, String> {
        let data = CFData::from_bytes(bytes);
        let source = unsafe { CGImageSource::with_data(&data, None) }
            .ok_or_else(|| "could not open the image".to_string())?;
        let image = unsafe { source.image_at_index(0, None) }
            .ok_or_else(|| "could not decode the first image".to_string())?;
        let width = CGImage::width(Some(&image));
        let height = CGImage::height(Some(&image));
        let width32 = u32::try_from(width).map_err(|_| "width exceeds supported dimensions".to_string())?;
        let height32 = u32::try_from(height).map_err(|_| "height exceeds supported dimensions".to_string())?;
        let len = preview_buffer_len(width32, height32)?;

        // Draw into an sRGB, non-premultiplied-equivalent RGBA8 bitmap we own.
        let color_space = CGColorSpace::new_device_rgb().ok_or_else(|| "could not create an RGB color space".to_string())?;
        let mut rgba = vec![0u8; len];
        let context = unsafe {
            CGBitmapContextCreate(
                rgba.as_mut_ptr().cast(),
                width,
                height,
                8,
                width * 4,
                Some(&color_space),
                CGImageAlphaInfo::PremultipliedLast.0,
            )
        }
        .ok_or_else(|| "could not create a bitmap context".to_string())?;
        let rect = CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: width as _, height: height as _ } };
        CGContext::draw_image(Some(&context), rect, Some(&image));
        debug_assert_eq!(unsafe { CGBitmapContextGetData(Some(&context)) }.cast::<u8>(), rgba.as_mut_ptr());
        drop(context);

        unpremultiply(&mut rgba);
        Ok(HeicRgba8Preview { width: width32, height: height32, rgba, decoder: HeicDecoder::AppleImageIo })
    }

    /// CoreGraphics only draws into premultiplied RGBA8; undo it so all decoders agree.
    fn unpremultiply(rgba: &mut [u8]) {
        for px in rgba.chunks_exact_mut(4) {
            let a = px[3] as u32;
            if a != 0 && a != 255 {
                for c in &mut px[..3] {
                    *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
mod platform {
    use super::HeicRgba8Preview;

    /// Linux has no system HEIC codec API; libheif is the primary decoder there.
    pub(super) fn decode(_bytes: &[u8]) -> Option<(&'static str, Result<HeicRgba8Preview, String>)> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_padding_between_rgba_rows() {
        let source = [1, 2, 3, 4, 5, 6, 7, 8, 99, 99, 9, 10, 11, 12, 13, 14, 15, 16, 99, 99];
        assert_eq!(
            copy_rgba_rows(2, 2, 10, &source).unwrap(),
            [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]
        );
    }

    #[test]
    fn accepts_last_row_without_padding() {
        let source = [1, 2, 3, 4, 0, 0, 5, 6, 7, 8];
        assert_eq!(copy_rgba_rows(1, 2, 6, &source).unwrap(), [1, 2, 3, 4, 5, 6, 7, 8]);
    }

    #[test]
    fn rejects_empty_or_oversized_previews() {
        assert!(preview_buffer_len(0, 10).is_err());
        assert!(preview_buffer_len(u32::MAX, u32::MAX).is_err());
    }

    #[test]
    fn rejects_truncated_decoder_rows() {
        assert!(copy_rgba_rows(2, 2, 8, &[0; 15]).is_err());
    }

    #[test]
    fn garbage_input_reports_every_decoder() {
        let error = decode_preview_bytes(b"definitely not an image").unwrap_err();
        let HeicError::AllDecodersFailed(attempts) = &error else { panic!("unexpected {error}") };
        assert_eq!(attempts.last().unwrap().0, "libheif");
        if cfg!(any(target_os = "windows", target_os = "macos")) {
            assert_eq!(attempts.len(), 2, "OS decoder should be tried first: {error}");
        }
    }

    /// Set PICTOTOY_HEIC_SAMPLE to a real .heic file to exercise the actual decoders.
    #[test]
    fn decodes_real_sample_when_provided() {
        let Ok(path) = std::env::var("PICTOTOY_HEIC_SAMPLE") else { return };
        let bytes = std::fs::read(&path).unwrap();
        let preview = decode_preview_bytes(&bytes).unwrap();
        assert_eq!(preview.rgba.len(), preview.width as usize * preview.height as usize * 4);
        #[cfg(feature = "libheif")]
        {
            let lib = fallback::decode(&bytes).unwrap();
            assert_eq!((lib.width, lib.height), (preview.width, preview.height));
        }
    }
}
