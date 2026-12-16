//! Animated (and palette) output: GIF, APNG and animated WebP from composited frames.

use std::borrow::Cow;

use image::{
    Delay, DynamicImage,
    codecs::gif::{GifEncoder, Repeat},
};

use super::Frame;
use crate::{
    error::{Error, Result},
    metadata::Metadata,
    registry::FormatId,
};

/// Frames to write: the source's animation, or the still image as one frame.
pub fn frames_or_still(frames: &[Frame], still: &DynamicImage) -> Vec<Frame> {
    if frames.is_empty() { vec![Frame { image: still.to_rgba8(), delay_ms: 0 }] } else { frames.to_vec() }
}

/// GIF: each frame quantized to its own 256-color palette (NeuQuant); transparency is 1-bit.
pub fn encode_gif(frames: &[Frame]) -> Result<Vec<u8>> {
    let err = |e: image::ImageError| Error::encode(FormatId::Gif, e);
    let mut out = Vec::new();
    {
        // Speed 1–30: lower is a better palette. Large frames get a faster pass.
        let pixels = frames.first().map_or(0, |f| f.image.width() as u64 * f.image.height() as u64);
        let speed = if pixels > 4_000_000 { 10 } else { 3 };
        let mut encoder = GifEncoder::new_with_speed(&mut out, speed);
        if frames.len() > 1 {
            encoder.set_repeat(Repeat::Infinite).map_err(err)?;
        }
        for f in frames {
            let delay = Delay::from_numer_denom_ms(f.delay_ms, 1);
            encoder.encode_frame(image::Frame::from_parts(f.image.clone(), 0, 0, delay)).map_err(err)?;
        }
    }
    Ok(out)
}

/// APNG: lossless, full frames, with the ICC profile, EXIF and XMP of the source.
pub fn encode_apng(frames: &[Frame], meta: &Metadata) -> Result<Vec<u8>> {
    let err = |e: png::EncodingError| Error::encode(FormatId::Png, e);
    let first = &frames[0].image;
    let mut info = png::Info::with_size(first.width(), first.height());
    info.color_type = png::ColorType::Rgba;
    info.bit_depth = png::BitDepth::Eight;
    info.icc_profile = meta.icc.as_deref().map(Cow::Borrowed);
    info.exif_metadata = meta.exif.as_deref().map(Cow::Borrowed);
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::with_info(&mut out, info).map_err(err)?;
        encoder.set_compression(png::Compression::High);
        encoder.set_animated(frames.len() as u32, 0).map_err(err)?;
        if let Some(xmp) = &meta.xmp {
            encoder
                .add_itxt_chunk("XML:com.adobe.xmp".into(), String::from_utf8_lossy(xmp).into_owned())
                .map_err(err)?;
        }
        let mut writer = encoder.write_header().map_err(err)?;
        for f in frames {
            // Delays are in ms; APNG stores a fraction of a second.
            writer.set_frame_delay(f.delay_ms.min(65535) as u16, 1000).map_err(err)?;
            writer.write_image_data(f.image.as_raw()).map_err(err)?;
        }
        writer.finish().map_err(err)?;
    }
    Ok(out)
}

/// Animated WebP through libwebp's animation encoder, with exact frame durations. Metadata
/// chunks are added to the extended container afterwards.
pub fn encode_webp(frames: &[Frame], meta: &Metadata, lossless: bool, quality: u8) -> Result<Vec<u8>> {
    use libwebp_sys as w;
    let err = |e: String| Error::encode(FormatId::Webp, e);
    let first = &frames[0].image;
    let (width, height) = first.dimensions();
    if width > 16383 || height > 16383 {
        return Err(err(format!("WebP is limited to 16383×16383 pixels (this image is {width}×{height})")));
    }
    let config = super::webp::config(lossless, quality).map_err(err)?;
    let abi = w::WebPGetMuxABIVersion();
    unsafe {
        let mut options = std::mem::MaybeUninit::<w::WebPAnimEncoderOptions>::zeroed();
        if w::WebPAnimEncoderOptionsInitInternal(options.as_mut_ptr(), abi) == 0 {
            return Err(err("libwebp version mismatch".into()));
        }
        let mut options = options.assume_init();
        options.anim_params.loop_count = 0; // forever
        // Transparent background: decoders that honor the hint would otherwise show the
        // default (opaque) color through transparent areas.
        options.anim_params.bgcolor = 0;
        let encoder = w::WebPAnimEncoderNewInternal(width as i32, height as i32, &options, abi);
        if encoder.is_null() {
            return Err(err("could not create the animation encoder".into()));
        }
        struct Guard(*mut w::WebPAnimEncoder);
        impl Drop for Guard {
            fn drop(&mut self) {
                unsafe { w::WebPAnimEncoderDelete(self.0) };
            }
        }
        let guard = Guard(encoder);
        let last_error = || {
            let p = w::WebPAnimEncoderGetError(guard.0);
            if p.is_null() {
                "unknown error".to_string()
            } else {
                std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned()
            }
        };
        let mut timestamp: i32 = 0;
        for f in frames {
            let mut picture = std::mem::MaybeUninit::<w::WebPPicture>::zeroed();
            if !w::WebPPictureInit(picture.as_mut_ptr()) {
                return Err(err("could not initialize a frame".into()));
            }
            let mut picture = picture.assume_init();
            picture.use_argb = 1;
            picture.width = width as i32;
            picture.height = height as i32;
            let imported = w::WebPPictureImportRGBA(&mut picture, f.image.as_ptr(), width as i32 * 4);
            let added = imported != 0 && w::WebPAnimEncoderAdd(guard.0, &mut picture, timestamp, &config) != 0;
            w::WebPPictureFree(&mut picture);
            if !added {
                return Err(err(last_error()));
            }
            // Zero-length frames would be dropped; browsers show them for ~100 ms anyway.
            timestamp = timestamp.saturating_add(f.delay_ms.max(10).min(i32::MAX as u32) as i32);
        }
        // The end time fixes the last frame's duration.
        if w::WebPAnimEncoderAdd(guard.0, std::ptr::null_mut(), timestamp, std::ptr::null()) == 0 {
            return Err(err(last_error()));
        }
        let mut data = std::mem::MaybeUninit::<w::WebPData>::zeroed();
        if w::WebPAnimEncoderAssemble(guard.0, data.as_mut_ptr()) == 0 {
            return Err(err(last_error()));
        }
        let mut data = data.assume_init();
        let mut bytes = std::slice::from_raw_parts(data.bytes, data.size).to_vec();
        w::WebPDataClear(&mut data);
        // libwebp crops each frame to its changed, visible rectangle, so no frame may carry
        // alpha even though the canvas around them is transparent; without the alpha flag some
        // decoders then show that canvas opaque black.
        let transparent = frames.iter().any(|f| f.image.pixels().any(|p| p[3] != 255));
        if transparent && bytes.get(12..16) == Some(b"VP8X") {
            bytes[20] |= 0x10;
        }
        super::webp::add_metadata(&bytes, meta).ok_or_else(|| err("libwebp produced an unexpected stream".into()))
    }
}
