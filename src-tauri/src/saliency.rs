//! Where the subject of a photo without faces is: a heuristic, no model.
//!
//! Frequency-tuned saliency (Achanta et al., 2009): on a small, slightly blurred copy, a pixel
//! stands out by how far its Lab colour is from the photo's average colour. The focus is the
//! centre of the pixels standing out more than three quarters of the photo, weighted by how much
//! more, with a gentle pull toward the middle so a busy edge doesn't win over a clear subject. A photo with
//! nothing standing out (a flat wall, an even sky) has no focus, and the crop stays centred.

use image::{DynamicImage, imageops::FilterType};

use crate::error::Result;

/// The long edge of the copy the saliency is measured on.
const SIDE: u32 = 128;
/// Below this mean distance from the average colour (ΔE-like units), nothing stands out.
const FLAT: f64 = 2.0;

fn lab(p: [u8; 3]) -> [f64; 3] {
    let lin = p.map(|v| f64::from(crate::looks::srgb_decode(f32::from(v) / 255.0)));
    let xyz = [
        0.412_390_8 * lin[0] + 0.357_584_3 * lin[1] + 0.180_480_8 * lin[2],
        0.212_639 * lin[0] + 0.715_168_7 * lin[1] + 0.072_192_3 * lin[2],
        0.019_330_8 * lin[0] + 0.119_194_8 * lin[1] + 0.950_532_2 * lin[2],
    ];
    let white = [0.950_47, 1.0, 1.088_83];
    let f = |t: f64| if t > 216.0 / 24389.0 { t.cbrt() } else { (24389.0 / 27.0 * t + 16.0) / 116.0 };
    let [fx, fy, fz] = [f(xyz[0] / white[0]), f(xyz[1] / white[1]), f(xyz[2] / white[2])];
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

/// The subject's centre in `img`'s pixels, or None when nothing stands out.
pub fn focus(img: &DynamicImage) -> Option<(f64, f64)> {
    let (w, h) = (img.width(), img.height());
    if w < 8 || h < 8 {
        return None;
    }
    let k = f64::from(SIDE) / f64::from(w.max(h));
    let (sw, sh) = (((f64::from(w) * k).round() as u32).max(4), ((f64::from(h) * k).round() as u32).max(4));
    // A small copy, then a light blur: detail and noise don't count, regions do.
    let small = img.resize_exact(sw, sh, FilterType::Triangle).to_rgb8();
    let small = image::imageops::blur(&small, 1.0);
    let labs: Vec<[f64; 3]> = small.pixels().map(|p| lab(p.0)).collect();
    let n = labs.len() as f64;
    let mean = labs.iter().fold([0.0; 3], |a, l| [a[0] + l[0] / n, a[1] + l[1] / n, a[2] + l[2] / n]);
    let sal: Vec<f64> = labs.iter().map(|l| ((l[0] - mean[0]).powi(2) + (l[1] - mean[1]).powi(2) + (l[2] - mean[2]).powi(2)).sqrt()).collect();
    let avg = sal.iter().sum::<f64>() / n;
    if avg < FLAT {
        return None;
    }
    // What stands out is what's above the photo's upper quarter: on a plain background that's
    // only the subject; in a busy photo, its most distinctive parts.
    let mut sorted = sal.clone();
    sorted.sort_by(f64::total_cmp);
    let floor = sorted[(sorted.len() * 3) / 4];
    let (mut sx, mut sy, mut sw_total) = (0.0, 0.0, 0.0);
    let (cx, cy) = (f64::from(sw) / 2.0, f64::from(sh) / 2.0);
    let reach = cx.hypot(cy);
    for (i, &s) in sal.iter().enumerate() {
        let s = s - floor;
        if s <= 0.0 {
            continue;
        }
        let (x, y) = ((i as u32 % sw) as f64 + 0.5, (i as u32 / sw) as f64 + 0.5);
        // The middle counts a little more than the corners (1.0 → 0.6).
        let prior = 1.0 - 0.4 * ((x - cx).hypot(y - cy) / reach);
        let weight = s * prior;
        sx += x * weight;
        sy += y * weight;
        sw_total += weight;
    }
    if sw_total <= 0.0 {
        return None;
    }
    Some((sx / sw_total / k, sy / sw_total / k))
}

/// The subject's centre in the file at `path` (cached, as faces are).
pub fn focus_file(path: &std::path::Path) -> Result<Option<(f64, f64)>> {
    type Cache = Vec<(String, Option<(f64, f64)>)>;
    static CACHE: std::sync::Mutex<Cache> = std::sync::Mutex::new(Vec::new());
    let key = crate::codecs::shared_key(path);
    if let Some((_, found)) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(k, _)| *k == key) {
        return Ok(*found);
    }
    let opened = crate::codecs::open_shared(path)?;
    let found = focus(&opened.decoded.image);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    cache.retain(|(k, _)| *k != key);
    cache.push((key, found));
    if cache.len() > 64 {
        cache.remove(0);
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    #[test]
    fn a_bright_subject_on_a_plain_background_is_found() {
        // A red disc right of centre and low, on grey-green.
        let img = RgbImage::from_fn(600, 400, |x, y| {
            let (dx, dy) = (f64::from(x) - 450.0, f64::from(y) - 280.0);
            if dx.hypot(dy) < 50.0 { Rgb([220, 30, 30]) } else { Rgb([110, 120, 105]) }
        });
        let (fx, fy) = focus(&DynamicImage::ImageRgb8(img)).unwrap();
        assert!((fx - 450.0).abs() < 25.0 && (fy - 280.0).abs() < 25.0, "{fx} {fy}");
    }

    #[test]
    fn a_flat_photo_has_no_focus() {
        let img = RgbImage::from_fn(300, 200, |x, _| Rgb([120 + (x % 3) as u8, 120, 120]));
        assert_eq!(focus(&DynamicImage::ImageRgb8(img)), None);
        assert_eq!(focus(&DynamicImage::ImageRgb8(RgbImage::new(4, 4))), None);
    }

    #[test]
    fn a_busy_landscape_still_has_a_focus() {
        // The sample photo: lake on the left, larches on the right. Nothing stands out twice as
        // much as the average, but the trees stand out most.
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/lake-khovsgol.jpg");
        let (x, y) = focus_file(&path).unwrap().expect("a focus");
        assert!(x > 1400.0 && y < 800.0, "{x} {y}");
    }
}
