//! Formats written through `image` with no options: BMP, QOI and OpenEXR.

use std::io::Cursor;

use image::{DynamicImage, ImageFormat};

use crate::{
    error::{Error, Result},
    registry::FormatId,
};

fn write(image: &DynamicImage, format: ImageFormat, id: FormatId) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    image.write_to(&mut Cursor::new(&mut out), format).map_err(|e| Error::encode(id, e))?;
    Ok(out)
}

/// `image` must be Rgb8 or Rgba8 (32-bit BMP keeps alpha).
pub fn encode_bmp(image: &DynamicImage) -> Result<Vec<u8>> {
    write(image, ImageFormat::Bmp, FormatId::Bmp)
}

/// `image` must be Rgb8 or Rgba8.
pub fn encode_qoi(image: &DynamicImage) -> Result<Vec<u8>> {
    write(image, ImageFormat::Qoi, FormatId::Qoi)
}

/// `image` must be Rgb32F or Rgba32F, linear light (scene-referred, values may exceed 1).
pub fn encode_exr(image: &DynamicImage) -> Result<Vec<u8>> {
    write(image, ImageFormat::OpenExr, FormatId::Exr)
}
