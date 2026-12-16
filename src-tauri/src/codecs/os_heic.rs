//! HEIC decoding through the operating system's codec: Windows Imaging Component on Windows
//! (needs the HEIF + HEVC Video Extensions), Apple ImageIO on macOS. Linux has none.
//!
//! These produce 8-bit RGBA pixels *as stored*, plus the orientation the OS reports; the
//! caller rotates them upright and cross-checks the result against libheif's dimensions.

use super::Decoded;

/// `None` if this OS has no HEIC codec API; otherwise the decode result or the reason it failed.
pub fn decode(bytes: &[u8]) -> Option<Result<Decoded, String>> {
    platform::decode(bytes)
}

#[allow(dead_code)]
fn decoded_rgba8(width: u32, height: u32, rgba: Vec<u8>, orientation: u16, decoder: &'static str) -> Decoded {
    let image = image::RgbaImage::from_raw(width, height, rgba).expect("buffer length checked by caller");
    let alpha = image.pixels().any(|p| p[3] != 255);
    let image = if alpha {
        image::DynamicImage::ImageRgba8(image)
    } else {
        image::DynamicImage::ImageRgb8(image::DynamicImage::ImageRgba8(image).to_rgb8())
    };
    let mut decoded = Decoded::still(crate::registry::FormatId::Heic, image, Default::default(), decoder);
    decoded.info.orientation = orientation;
    decoded
}

/// JPEG XR through Windows Imaging Component (the only JPEG XR decoder we can ship).
pub fn decode_jxr(bytes: &[u8]) -> crate::error::Result<Decoded> {
    #[cfg(target_os = "windows")]
    {
        platform::decode_jxr(bytes).map_err(|e| crate::error::Error::decode(crate::registry::FormatId::Jxr, e))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = bytes;
        Err(crate::error::Error::ReadUnsupported(crate::registry::FormatId::Jxr))
    }
}

#[allow(dead_code)]
fn rgba_len(width: u32, height: u32) -> Result<usize, String> {
    super::check_size(crate::registry::FormatId::Heic, width, height).map_err(|e| e.to_string())?;
    Ok(width as usize * height as usize * 4)
}

#[cfg(target_os = "windows")]
mod platform {
    use windows::{
        Win32::{
            Foundation::RPC_E_CHANGED_MODE,
            Graphics::Imaging::{
                CLSID_WICImagingFactory, GUID_WICPixelFormat32bppRGBA, IWICBitmapFrameDecode, IWICImagingFactory,
                WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
            },
            System::Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
                StructuredStorage::PROPVARIANT,
            },
        },
        core::w,
    };

    use super::{Decoded, decoded_rgba8, rgba_len};

    const NAME: &str = "Windows Imaging Component";

    pub(super) fn decode(bytes: &[u8]) -> Option<Result<Decoded, String>> {
        Some(decode_with_wic(bytes).map_err(|e| format!("{NAME}: {e}")))
    }

    /// Balances a successful CoInitializeEx. Not created when the thread already had a different
    /// apartment (RPC_E_CHANGED_MODE): COM is usable then, but we must not uninitialize it.
    struct ComGuard;

    impl Drop for ComGuard {
        fn drop(&mut self) {
            unsafe { CoUninitialize() };
        }
    }

    fn orientation(frame: &IWICBitmapFrameDecode) -> u16 {
        unsafe {
            let Ok(reader) = frame.GetMetadataQueryReader() else { return 1 };
            let mut value = PROPVARIANT::default();
            if reader.GetMetadataByName(w!("System.Photo.Orientation"), &mut value).is_err() {
                return 1;
            }
            u16::try_from(&value).ok().filter(|o| (1..=8).contains(o)).unwrap_or(1)
        }
    }

    /// Open the first frame of an image with WIC and hand it to `f`. The stream borrows `bytes`
    /// without copying, so everything WIC touches stays inside this call.
    fn with_frame<T>(
        bytes: &[u8],
        f: impl FnOnce(&IWICImagingFactory, &IWICBitmapFrameDecode) -> Result<T, String>,
    ) -> Result<T, String> {
        if u32::try_from(bytes.len()).is_err() {
            return Err("file is larger than a WIC memory stream can hold".into());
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
            let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("could not create the imaging factory: {e}"))?;
            let stream = factory.CreateStream().map_err(|e| format!("could not create a stream: {e}"))?;
            stream.InitializeFromMemory(bytes).map_err(|e| format!("could not wrap the file in a stream: {e}"))?;
            let decoder = factory
                .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
                .map_err(|e| format!("no installed codec can open it: {e}"))?;
            let frame = decoder.GetFrame(0).map_err(|e| format!("could not read the first frame: {e}"))?;
            f(&factory, &frame)
        }
    }

    /// Convert the frame to `format` and copy out `bytes_per_pixel`-sized pixels.
    unsafe fn copy_as(
        factory: &IWICImagingFactory,
        frame: &IWICBitmapFrameDecode,
        format: &windows::core::GUID,
        bytes_per_pixel: usize,
    ) -> Result<(u32, u32, Vec<u8>), String> {
        unsafe {
            let (mut width, mut height) = (0u32, 0u32);
            frame.GetSize(&mut width, &mut height).map_err(|e| format!("could not read the dimensions: {e}"))?;
            let len = rgba_len(width, height)? / 4 * bytes_per_pixel;
            let converter =
                factory.CreateFormatConverter().map_err(|e| format!("could not create a pixel converter: {e}"))?;
            converter
                .Initialize(frame, format, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)
                .map_err(|e| format!("could not convert the pixels: {e}"))?;
            let mut buf = Vec::new();
            buf.try_reserve_exact(len).map_err(|e| format!("could not allocate the pixel buffer: {e}"))?;
            buf.resize(len, 0);
            converter
                .CopyPixels(std::ptr::null(), width * bytes_per_pixel as u32, &mut buf)
                .map_err(|e| format!("could not copy the decoded pixels: {e}"))?;
            Ok((width, height, buf))
        }
    }

    fn decode_with_wic(bytes: &[u8]) -> Result<Decoded, String> {
        with_frame(bytes, |factory, frame| unsafe {
            let (width, height, rgba) = copy_as(factory, frame, &GUID_WICPixelFormat32bppRGBA, 4)?;
            Ok(decoded_rgba8(width, height, rgba, orientation(frame), NAME))
        })
        .map_err(|e| {
            if e.starts_with("no installed codec") {
                format!("{e} (the HEIF/HEVC extensions may be missing)")
            } else {
                e
            }
        })
    }

    /// JPEG XR keeps its precision: float and fixed-point (scRGB, linear) sources become 32-bit
    /// float, deeper integer sources 16-bit, everything else 8-bit. Untagged JPEG XR is sRGB.
    pub(super) fn decode_jxr(bytes: &[u8]) -> Result<Decoded, String> {
        use image::{DynamicImage, ImageBuffer};
        use windows::Win32::Graphics::Imaging::{
            GUID_WICPixelFormat64bppRGBA, GUID_WICPixelFormat128bppRGBAFloat, IWICPixelFormatInfo2,
            WICPixelFormatNumericRepresentationFixed, WICPixelFormatNumericRepresentationFloat,
        };
        use windows::core::Interface;
        with_frame(bytes, |factory, frame| unsafe {
            let pixel_format = frame.GetPixelFormat().map_err(|e| format!("could not read the pixel format: {e}"))?;
            let info: IWICPixelFormatInfo2 = factory
                .CreateComponentInfo(&pixel_format)
                .and_then(|c| c.cast())
                .map_err(|e| format!("unknown pixel format: {e}"))?;
            let numeric = info.GetNumericRepresentation().map_err(|e| e.to_string())?;
            let bits = info.GetBitsPerPixel().map_err(|e| e.to_string())?;
            let channels = info.GetChannelCount().map_err(|e| e.to_string())?.max(1);
            let alpha = info.SupportsTransparency().map(|b| b.as_bool()).unwrap_or(false);
            let float = numeric == WICPixelFormatNumericRepresentationFloat
                || numeric == WICPixelFormatNumericRepresentationFixed;
            let (image, cicp) = if float {
                let (w, h, buf) = copy_as(factory, frame, &GUID_WICPixelFormat128bppRGBAFloat, 16)?;
                let px: Vec<f32> = buf.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect();
                let img = ImageBuffer::from_raw(w, h, px).ok_or("pixel buffer size mismatch")?;
                let img = DynamicImage::ImageRgba32F(img);
                let img = if alpha { img } else { DynamicImage::ImageRgb32F(img.to_rgb32f()) };
                (img, Some(super::super::generic::LINEAR_709))
            } else if bits / channels > 8 {
                let (w, h, buf) = copy_as(factory, frame, &GUID_WICPixelFormat64bppRGBA, 8)?;
                let px: Vec<u16> = buf.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                let img =
                    DynamicImage::ImageRgba16(ImageBuffer::from_raw(w, h, px).ok_or("pixel buffer size mismatch")?);
                (if alpha { img } else { DynamicImage::ImageRgb16(img.to_rgb16()) }, None)
            } else {
                let (w, h, buf) = copy_as(factory, frame, &GUID_WICPixelFormat32bppRGBA, 4)?;
                let img =
                    DynamicImage::ImageRgba8(ImageBuffer::from_raw(w, h, buf).ok_or("pixel buffer size mismatch")?);
                (if alpha { img } else { DynamicImage::ImageRgb8(img.to_rgb8()) }, None)
            };
            let mut decoded = Decoded::still(crate::registry::FormatId::Jxr, image, Default::default(), NAME);
            decoded.info.cicp = cicp;
            decoded.info.orientation = orientation(frame);
            Ok(decoded)
        })
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use objc2_core_foundation::{CFData, CFDictionary, CFNumber, CFRetained, CFString, CGPoint, CGRect, CGSize};
    use objc2_core_graphics::{CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo};
    use objc2_image_io::{CGImageSource, kCGImagePropertyOrientation};

    use super::{Decoded, decoded_rgba8, rgba_len};

    const NAME: &str = "Apple ImageIO";

    pub(super) fn decode(bytes: &[u8]) -> Option<Result<Decoded, String>> {
        Some(decode_with_image_io(bytes).map_err(|e| format!("{NAME}: {e}")))
    }

    fn orientation(source: &CGImageSource) -> u16 {
        unsafe {
            let Some(props) = source.properties_at_index(0, None) else { return 1 };
            let props: CFRetained<CFDictionary<CFString, CFNumber>> = CFRetained::cast_unchecked(props);
            props
                .get(kCGImagePropertyOrientation)
                .and_then(|n| n.as_i32())
                .and_then(|o| u16::try_from(o).ok())
                .filter(|o| (1..=8).contains(o))
                .unwrap_or(1)
        }
    }

    fn decode_with_image_io(bytes: &[u8]) -> Result<Decoded, String> {
        let data = CFData::from_bytes(bytes);
        let source = unsafe { CGImageSource::with_data(&data, None) }.ok_or("could not open the image")?;
        let image = unsafe { source.image_at_index(0, None) }.ok_or("could not decode the first image")?;
        let width = CGImage::width(Some(&image));
        let height = CGImage::height(Some(&image));
        let w32 = u32::try_from(width).map_err(|_| "width exceeds supported dimensions")?;
        let h32 = u32::try_from(height).map_err(|_| "height exceeds supported dimensions")?;
        let len = rgba_len(w32, h32)?;

        // Draw in the image's own color space so no color conversion happens; the ICC profile
        // is carried separately by the container reader.
        let color_space = CGImage::color_space(Some(&image))
            .filter(|cs| CGColorSpace::number_of_components(Some(cs)) == 3)
            .ok_or("image is not RGB")?;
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
        .ok_or("could not create a bitmap context")?;
        let rect =
            CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: width as _, height: height as _ } };
        CGContext::draw_image(Some(&context), rect, Some(&image));
        drop(context);

        // CoreGraphics only draws premultiplied RGBA8; undo it so all decoders agree.
        for px in rgba.chunks_exact_mut(4) {
            let a = px[3] as u32;
            if a != 0 && a != 255 {
                for c in &mut px[..3] {
                    *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
        Ok(decoded_rgba8(w32, h32, rgba, orientation(&source), NAME))
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
mod platform {
    use super::Decoded;

    /// Linux has no system HEIC codec API; libheif is the primary decoder there.
    pub(super) fn decode(_bytes: &[u8]) -> Option<Result<Decoded, String>> {
        None
    }
}
