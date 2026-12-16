//! PNG encoding: 8/16-bit, gray/RGB with optional alpha, ICC (iCCP), EXIF (eXIf) and XMP
//! (iTXt), then recompressed losslessly with oxipng. Reductions that would change the stored
//! bit depth or color type are disabled so the output matches what the user asked for.

use std::borrow::Cow;

use image::DynamicImage;

use crate::{
    error::{Error, Result},
    metadata::Metadata,
    registry::FormatId,
};

/// `image` must be L8/La8/Rgb8/Rgba8 or their 16-bit variants.
pub fn encode(image: &DynamicImage, meta: &Metadata) -> Result<Vec<u8>> {
    optimize(&encode_fast(image, meta)?)
}

/// Like [`encode`] without the oxipng pass (for previews).
pub fn encode_fast(image: &DynamicImage, meta: &Metadata) -> Result<Vec<u8>> {
    use png::{BitDepth, ColorType};
    let err = |e: png::EncodingError| Error::encode(FormatId::Png, e);

    let (color, depth, data): (ColorType, BitDepth, Cow<[u8]>) = match image {
        DynamicImage::ImageLuma8(b) => (ColorType::Grayscale, BitDepth::Eight, Cow::Borrowed(b.as_raw())),
        DynamicImage::ImageLumaA8(b) => (ColorType::GrayscaleAlpha, BitDepth::Eight, Cow::Borrowed(b.as_raw())),
        DynamicImage::ImageRgb8(b) => (ColorType::Rgb, BitDepth::Eight, Cow::Borrowed(b.as_raw())),
        DynamicImage::ImageRgba8(b) => (ColorType::Rgba, BitDepth::Eight, Cow::Borrowed(b.as_raw())),
        DynamicImage::ImageLuma16(b) => (ColorType::Grayscale, BitDepth::Sixteen, be16(b.as_raw())),
        DynamicImage::ImageLumaA16(b) => (ColorType::GrayscaleAlpha, BitDepth::Sixteen, be16(b.as_raw())),
        DynamicImage::ImageRgb16(b) => (ColorType::Rgb, BitDepth::Sixteen, be16(b.as_raw())),
        DynamicImage::ImageRgba16(b) => (ColorType::Rgba, BitDepth::Sixteen, be16(b.as_raw())),
        _ => return Err(Error::Internal("PNG encoder received an unprepared buffer".into())),
    };

    let mut info = png::Info::with_size(image.width(), image.height());
    info.color_type = color;
    info.bit_depth = depth;
    info.icc_profile = meta.icc.as_deref().map(Cow::Borrowed);
    info.exif_metadata = meta.exif.as_deref().map(Cow::Borrowed);

    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::with_info(&mut out, info).map_err(err)?;
        encoder.set_compression(png::Compression::Fast);
        if let Some(xmp) = &meta.xmp {
            let text = String::from_utf8_lossy(xmp).into_owned();
            encoder.add_itxt_chunk("XML:com.adobe.xmp".into(), text).map_err(err)?;
        }
        let mut writer = encoder.write_header().map_err(err)?;
        writer.write_image_data(&data).map_err(err)?;
        writer.finish().map_err(err)?;
    }
    Ok(out)
}

/// PNG stores 16-bit samples big-endian.
fn be16(samples: &[u16]) -> Cow<'static, [u8]> {
    Cow::Owned(samples.iter().flat_map(|v| v.to_be_bytes()).collect())
}

fn optimize(png: &[u8]) -> Result<Vec<u8>> {
    let mut opts = oxipng::Options::from_preset(2);
    opts.strip = oxipng::StripChunks::None;
    opts.bit_depth_reduction = false;
    opts.color_type_reduction = false;
    opts.palette_reduction = false;
    opts.grayscale_reduction = false;
    opts.optimize_alpha = false;
    opts.deflater = oxipng::Deflater::Libdeflater { compression: 11 };
    oxipng::optimize_from_memory(png, &opts).map_err(|e| Error::encode(FormatId::Png, e))
}
