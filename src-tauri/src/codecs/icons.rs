//! Icon files. ICO (Windows) and ICNS (macOS) hold one image at several sizes: Pictotoy pads the
//! source to a square and resamples each size with Lanczos3 in linear light, never enlarging
//! past the source except to reach the smallest size. ICNS is read and written with the `icns`
//! crate (MIT); ICO is written with `image` (decoding goes through the generic path).

use image::{
    DynamicImage, RgbaImage,
    codecs::ico::{IcoEncoder, IcoFrame},
};

use super::Decoded;
use crate::{
    error::{Error, Result},
    registry::FormatId,
    resize,
};

pub const ICO_SIZES: &[u32] = &[16, 24, 32, 48, 64, 128, 256];
/// Pixel sizes ICNS stores; the 2× retina variants reuse the same images.
pub const ICNS_SIZES: &[u32] = &[16, 32, 64, 128, 256, 512, 1024];

/// The sizes an icon of `side` pixels gets: every standard size up to the source's own, or the
/// smallest standard size when the source is smaller than all of them.
pub fn sizes_for(side: u32, standard: &[u32]) -> Vec<u32> {
    let fitting: Vec<u32> = standard.iter().copied().filter(|&s| s <= side).collect();
    if fitting.is_empty() { vec![standard[0]] } else { fitting }
}

fn renditions(image: &DynamicImage, standard: &[u32]) -> Vec<RgbaImage> {
    let square = resize::pad_square(&image.to_rgba8());
    sizes_for(square.width(), standard).into_iter().map(|s| resize::lanczos(&square, s, s)).collect()
}

/// `image` should be RGBA8 in sRGB.
pub fn encode_ico(image: &DynamicImage) -> Result<Vec<u8>> {
    let err = |e: image::ImageError| Error::encode(FormatId::Ico, e);
    let frames: Vec<IcoFrame> = renditions(image, ICO_SIZES)
        .iter()
        .map(|r| IcoFrame::as_png(r.as_raw(), r.width(), r.height(), image::ExtendedColorType::Rgba8))
        .collect::<std::result::Result<_, _>>()
        .map_err(err)?;
    let mut out = Vec::new();
    IcoEncoder::new(&mut out).encode_images(&frames).map_err(err)?;
    Ok(out)
}

/// `image` should be RGBA8 in sRGB.
pub fn encode_icns(image: &DynamicImage) -> Result<Vec<u8>> {
    use icns::{IconFamily, IconType, Image, PixelFormat};
    let err = |e: std::io::Error| Error::encode(FormatId::Icns, e);
    let mut family = IconFamily::new();
    for r in renditions(image, ICNS_SIZES) {
        let img = Image::from_data(PixelFormat::RGBA, r.width(), r.height(), r.into_raw()).map_err(err)?;
        let types: &[IconType] = match img.width() {
            16 => &[IconType::RGBA32_16x16],
            32 => &[IconType::RGBA32_32x32, IconType::RGBA32_16x16_2x],
            64 => &[IconType::RGBA32_64x64, IconType::RGBA32_32x32_2x],
            128 => &[IconType::RGBA32_128x128],
            256 => &[IconType::RGBA32_256x256, IconType::RGBA32_128x128_2x],
            512 => &[IconType::RGBA32_512x512, IconType::RGBA32_256x256_2x],
            1024 => &[IconType::RGBA32_512x512_2x],
            _ => &[],
        };
        for &t in types {
            family.add_icon_with_type(&img, t).map_err(err)?;
        }
    }
    let mut out = Vec::new();
    family.write(&mut out).map_err(err)?;
    Ok(out)
}

/// The largest image in an ICNS file.
pub fn decode_icns(bytes: &[u8]) -> Result<Decoded> {
    let f = FormatId::Icns;
    let family = icns::IconFamily::read(std::io::Cursor::new(bytes)).map_err(|e| Error::decode(f, e))?;
    let best = family
        .available_icons()
        .into_iter()
        .max_by_key(|t| t.pixel_width() * t.pixel_height())
        .ok_or_else(|| Error::decode(f, "the file holds no icons"))?;
    let icon = family.get_icon_with_type(best).map_err(|e| Error::decode(f, e))?.convert_to(icns::PixelFormat::RGBA);
    let (w, h) = (icon.width(), icon.height());
    let rgba =
        RgbaImage::from_raw(w, h, icon.into_data().into_vec()).ok_or_else(|| Error::decode(f, "malformed icon"))?;
    Ok(Decoded::still(f, DynamicImage::ImageRgba8(rgba), Default::default(), "icns"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn picks_sizes_up_to_the_source() {
        assert_eq!(super::sizes_for(40, super::ICO_SIZES), vec![16, 24, 32]);
        assert_eq!(super::sizes_for(8, super::ICO_SIZES), vec![16]);
        assert_eq!(super::sizes_for(4000, super::ICO_SIZES).last(), Some(&256));
    }
}
