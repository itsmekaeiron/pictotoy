//! SVG/SVGZ, rasterized with resvg (Apache-2.0 OR MIT) at [`RASTER_DPI`]. Text uses the system's
//! fonts. External files referenced by the document are not loaded (only embedded data URLs),
//! so converting an SVG can't pull other files from disk into the output.

use std::sync::LazyLock;

use image::{DynamicImage, RgbaImage};
use resvg::{tiny_skia, usvg};

use super::{Decoded, RASTER_DPI, check_size};
use crate::{
    error::{Error, Result},
    registry::FormatId,
};

const F: FormatId = FormatId::Svg;
/// Keep rasterized vectors within a sane size whatever their declared dimensions.
const MAX_RASTER_PIXELS: f64 = 200_000_000.0;

static FONTS: LazyLock<usvg::FontdbResolver> = LazyLock::new(usvg::FontdbResolver::system);

pub fn decode(bytes: &[u8]) -> Result<Decoded> {
    let resolvers = usvg::Resolvers {
        image_href: usvg::ImageHrefResolver {
            resolve_data: usvg::ImageHrefResolver::default_data_resolver(),
            resolve_string: Box::new(|_, _, _| None),
        },
        font: &*FONTS,
    };
    let tree = usvg::Tree::from_data(bytes, &usvg::Options::default(), &resolvers).map_err(|e| Error::decode(F, e))?;
    let size = tree.size();
    // SVG user units are CSS pixels: 96 per inch.
    let mut scale = f64::from(RASTER_DPI) / 96.0;
    let area = f64::from(size.width()) * f64::from(size.height()) * scale * scale;
    if area > MAX_RASTER_PIXELS {
        scale *= (MAX_RASTER_PIXELS / area).sqrt();
    }
    let width = (f64::from(size.width()) * scale).ceil().max(1.0) as u32;
    let height = (f64::from(size.height()) * scale).ceil().max(1.0) as u32;
    check_size(F, width, height)?;
    let mut pixmap = tiny_skia::Pixmap::new(width, height).ok_or_else(|| Error::decode(F, "invalid size"))?;
    let transform = tiny_skia::Transform::from_scale(scale as f32, scale as f32);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let rgba = RgbaImage::from_raw(width, height, pixmap.take_demultiplied())
        .ok_or_else(|| Error::decode(F, "renderer returned a malformed image"))?;
    let image = if rgba.pixels().all(|p| p[3] == 255) {
        DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(rgba).to_rgb8())
    } else {
        DynamicImage::ImageRgba8(rgba)
    };
    // SVG colors are sRGB by definition, so no profile is needed to say so.
    let mut decoded = Decoded::still(F, image, Default::default(), "resvg");
    decoded.info.rendered_dpi = Some((scale * 96.0).round() as u16);
    Ok(decoded)
}
