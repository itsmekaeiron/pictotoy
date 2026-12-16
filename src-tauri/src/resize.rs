//! Resampling. Lanczos3 in linear light with premultiplied alpha, so downscaled edges neither
//! darken (gamma-incorrect averaging) nor grow dark fringes (unpremultiplied transparent pixels).

use image::{Rgba32FImage, RgbaImage, imageops::FilterType};

fn to_linear(v: u8) -> f32 {
    let v = v as f32 / 255.0;
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn from_linear(v: f32) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let s = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0).round() as u8
}

/// Resize sRGB(-curve) RGBA8 to exactly `width × height`.
pub fn lanczos(src: &RgbaImage, width: u32, height: u32) -> RgbaImage {
    if src.dimensions() == (width, height) {
        return src.clone();
    }
    let lut: Vec<f32> = (0..=255u8).map(to_linear).collect();
    let linear = Rgba32FImage::from_fn(src.width(), src.height(), |x, y| {
        let p = src.get_pixel(x, y);
        let a = p[3] as f32 / 255.0;
        image::Rgba([lut[p[0] as usize] * a, lut[p[1] as usize] * a, lut[p[2] as usize] * a, a])
    });
    let resized = image::imageops::resize(&linear, width, height, FilterType::Lanczos3);
    RgbaImage::from_fn(width, height, |x, y| {
        let p = resized.get_pixel(x, y);
        let a = p[3].clamp(0.0, 1.0);
        if a <= 0.0 {
            return image::Rgba([0, 0, 0, 0]);
        }
        image::Rgba([from_linear(p[0] / a), from_linear(p[1] / a), from_linear(p[2] / a), (a * 255.0).round() as u8])
    })
}

/// Center `src` on a transparent square canvas.
pub fn pad_square(src: &RgbaImage) -> RgbaImage {
    let (w, h) = src.dimensions();
    if w == h {
        return src.clone();
    }
    let side = w.max(h);
    let mut out = RgbaImage::new(side, side);
    image::imageops::overlay(&mut out, src, i64::from((side - w) / 2), i64::from((side - h) / 2));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn averages_in_linear_light() {
        // A black/white checkerboard halves to the linear midpoint (≈188), not to 128.
        let src = RgbaImage::from_fn(8, 8, |x, y| {
            if (x + y) % 2 == 0 { image::Rgba([255; 4]) } else { image::Rgba([0, 0, 0, 255]) }
        });
        let out = lanczos(&src, 2, 2);
        let v = out.get_pixel(0, 0)[0];
        assert!((180..=196).contains(&v), "got {v}");
    }

    #[test]
    fn transparent_pixels_do_not_darken_edges() {
        // Red next to fully transparent black stays pure red where it is visible.
        let src =
            RgbaImage::from_fn(
                8,
                8,
                |x, _| if x < 4 { image::Rgba([255, 0, 0, 255]) } else { image::Rgba([0, 0, 0, 0]) },
            );
        let out = lanczos(&src, 4, 4);
        let p = out.get_pixel(1, 1);
        assert!(p[0] >= 250 && p[1] <= 2, "got {p:?}");
    }

    #[test]
    fn pads_to_a_centered_square() {
        let src = RgbaImage::from_pixel(4, 2, image::Rgba([1, 2, 3, 255]));
        let out = pad_square(&src);
        assert_eq!(out.dimensions(), (4, 4));
        assert_eq!(out.get_pixel(0, 0)[3], 0);
        assert_eq!(out.get_pixel(0, 1)[3], 255);
    }
}
