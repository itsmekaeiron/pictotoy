//! Face detection, for skin retouching: where the people in a photo are.
//!
//! YuNet (libfacedetection, MIT, bundled: models/face_detection_yunet_2023mar.onnx) runs on the
//! CPU through tract, fully offline. The model sees faces of about 10–300 px in its 640 × 640
//! input, so the photo is searched twice: whole (large faces) and, when it is big enough, in
//! overlapping tiles at a higher resolution (small faces). Overlapping finds are merged.

use std::sync::OnceLock;

use image::{DynamicImage, RgbImage, imageops::FilterType};
use serde::{Deserialize, Serialize};
use tract_onnx::prelude::*;

use crate::error::{Error, Result};

/// A person to retouch: the face box and its five landmarks, in source pixels.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Subject {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// Right eye, left eye (as seen in the photo: left, then right), nose tip, mouth left,
    /// mouth right. `None` for a face the user drew; they're then estimated from the box.
    #[serde(default)]
    pub landmarks: Option<[[f32; 2]; 5]>,
    /// Detection confidence, 0–1 (1 for a face the user drew).
    #[serde(default = "one")]
    pub score: f32,
}

fn one() -> f32 {
    1.0
}

impl Subject {
    /// The landmarks, estimated from typical proportions when the face was drawn by hand.
    pub fn points(&self) -> [[f32; 2]; 5] {
        self.landmarks.unwrap_or_else(|| {
            let at = |fx: f32, fy: f32| [self.x + fx * self.width, self.y + fy * self.height];
            [at(0.32, 0.40), at(0.68, 0.40), at(0.5, 0.58), at(0.36, 0.76), at(0.64, 0.76)]
        })
    }
}

const SIZE: u32 = 640;
const THRESHOLD: f32 = 0.6;

type Model = std::sync::Arc<TypedSimplePlan>;

fn model() -> Result<&'static Model> {
    static MODEL: OnceLock<std::result::Result<Model, String>> = OnceLock::new();
    MODEL
        .get_or_init(|| {
            let bytes: &[u8] = include_bytes!("../models/face_detection_yunet_2023mar.onnx");
            tract_onnx::onnx()
                .model_for_read(&mut &bytes[..])
                .and_then(|m| m.into_optimized())
                .and_then(|m| m.into_runnable())
                .map_err(|e| e.to_string())
        })
        .as_ref()
        .map_err(|e| Error::Internal(format!("face detector: {e}")))
}

/// Faces in a file, cached per file version (the last few files).
pub fn detect_file(path: &std::path::Path) -> Result<Vec<Subject>> {
    static CACHE: std::sync::Mutex<Vec<(String, Vec<Subject>)>> = std::sync::Mutex::new(Vec::new());
    let key = crate::codecs::shared_key(path);
    if let Some((_, faces)) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(k, _)| *k == key) {
        return Ok(faces.clone());
    }
    let opened = crate::codecs::open_shared(path)?;
    let faces = detect(&opened.decoded.image)?;
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    cache.retain(|(k, _)| *k != key);
    cache.push((key, faces.clone()));
    if cache.len() > 32 {
        cache.remove(0);
    }
    Ok(faces)
}

/// Faces in `img`, largest first.
pub fn detect(img: &DynamicImage) -> Result<Vec<Subject>> {
    let (w, h) = (img.width(), img.height());
    if w < 16 || h < 16 {
        return Ok(Vec::new());
    }
    // Shrink once with a fast area average; both passes work from this copy.
    let long = w.max(h) as f32;
    let base: RgbImage = if long > 1280.0 { img.thumbnail(1280, 1280).to_rgb8() } else { img.to_rgb8() };
    let to_base = base.width() as f32 / w as f32;
    let base_long = base.width().max(base.height()) as f32;
    let mut found = Vec::new();
    // Whole: large faces.
    let s = (SIZE as f32 / base_long).min(1.0);
    let whole = image::imageops::resize(&base, ((base.width() as f32 * s).round() as u32).max(1), ((base.height() as f32 * s).round() as u32).max(1), FilterType::Triangle);
    found.extend(run(&whole, 0, 0, to_base * s)?);
    // Overlapping tiles of the larger copy: small faces.
    if base_long > SIZE as f32 * 1.4 {
        let step = SIZE - 160;
        let starts = |len: u32| {
            let mut v = vec![0];
            while v.last().unwrap() + SIZE < len {
                v.push((v.last().unwrap() + step).min(len.saturating_sub(SIZE)));
            }
            v
        };
        for ty in starts(base.height()) {
            for tx in starts(base.width()) {
                let tile = image::imageops::crop_imm(&base, tx, ty, SIZE.min(base.width() - tx), SIZE.min(base.height() - ty)).to_image();
                found.extend(run(&tile, tx, ty, to_base)?);
            }
        }
    }
    let mut faces = merge(found);
    for f in &mut faces {
        f.x = f.x.clamp(0.0, w as f32);
        f.y = f.y.clamp(0.0, h as f32);
        f.width = f.width.min(w as f32 - f.x);
        f.height = f.height.min(h as f32 - f.y);
    }
    faces.retain(|f| f.width >= 8.0 && f.height >= 8.0);
    faces.sort_by(|a, b| (b.width * b.height).total_cmp(&(a.width * a.height)));
    Ok(faces)
}

/// Detect in one ≤ 640 × 640 RGB image placed at (ox, oy) of an image `scale` times the source.
fn run(img: &RgbImage, ox: u32, oy: u32, scale: f32) -> Result<Vec<Subject>> {
    let s = SIZE as usize;
    // BGR, 0–255, zero padded at the right and bottom, as the model was trained.
    let input = tract_ndarray::Array4::from_shape_fn((1, 3, s, s), |(_, c, y, x)| {
        if (x as u32) < img.width() && (y as u32) < img.height() {
            f32::from(img.get_pixel(x as u32, y as u32)[2 - c])
        } else {
            0.0
        }
    });
    let outputs = model()?.run(tvec!(Tensor::from(input).into())).map_err(|e| Error::Internal(format!("face detector: {e}")))?;
    let view = |i: usize| outputs[i].to_plain_array_view::<f32>().map_err(|e| Error::Internal(format!("face detector: {e}")));
    let mut faces = Vec::new();
    for (k, stride) in [8usize, 16, 32].into_iter().enumerate() {
        let (cls, obj, bbox, kps) = (view(k)?, view(3 + k)?, view(6 + k)?, view(9 + k)?);
        let (cls, obj, bbox, kps) = (cls.as_slice().unwrap_or(&[]), obj.as_slice().unwrap_or(&[]), bbox.as_slice().unwrap_or(&[]), kps.as_slice().unwrap_or(&[]));
        let cols = s / stride;
        let cells = cols * cols;
        if cls.len() < cells || obj.len() < cells || bbox.len() < cells * 4 || kps.len() < cells * 10 {
            return Err(Error::Internal("face detector: unexpected output".into()));
        }
        for i in 0..cells {
            let score = (cls[i].clamp(0.0, 1.0) * obj[i].clamp(0.0, 1.0)).sqrt();
            if score < THRESHOLD {
                continue;
            }
            let (r, c) = ((i / cols) as f32, (i % cols) as f32);
            let st = stride as f32;
            let cx = (c + bbox[i * 4]) * st;
            let cy = (r + bbox[i * 4 + 1]) * st;
            let bw = bbox[i * 4 + 2].exp() * st;
            let bh = bbox[i * 4 + 3].exp() * st;
            let to_src = |x: f32, y: f32| [(x + ox as f32) / scale, (y + oy as f32) / scale];
            let lm: [[f32; 2]; 5] = std::array::from_fn(|n| to_src((kps[i * 10 + 2 * n] + c) * st, (kps[i * 10 + 2 * n + 1] + r) * st));
            let [x, y] = to_src(cx - bw / 2.0, cy - bh / 2.0);
            faces.push(Subject { x, y, width: bw / scale, height: bh / scale, landmarks: Some(lm), score });
        }
    }
    Ok(faces)
}

/// Keep the best of overlapping finds (the same face seen at two scales or in two tiles).
fn merge(mut found: Vec<Subject>) -> Vec<Subject> {
    found.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<Subject> = Vec::new();
    for f in found {
        let overlaps = kept.iter().any(|k| {
            let ix = (f.x + f.width).min(k.x + k.width) - f.x.max(k.x);
            let iy = (f.y + f.height).min(k.y + k.height) - f.y.max(k.y);
            if ix <= 0.0 || iy <= 0.0 {
                return false;
            }
            let inter = ix * iy;
            let (af, ak) = (f.width * f.height, k.width * k.height);
            inter / (af + ak - inter) > 0.3 || inter / af.min(ak) > 0.6
        });
        if !overlaps {
            kept.push(f);
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_loads_and_finds_nothing_in_noise() {
        let img = DynamicImage::ImageRgb8(RgbImage::from_fn(900, 700, |x, y| image::Rgb([(x * 7 % 251) as u8, (y * 13 % 241) as u8, ((x + y) % 256) as u8])));
        let faces = detect(&img).unwrap();
        assert!(faces.is_empty(), "found {faces:?}");
        assert!(detect(&DynamicImage::ImageRgb8(RgbImage::new(4, 4))).unwrap().is_empty());
    }

    #[test]
    fn overlapping_finds_merge() {
        let f = |x: f32, s: f32| Subject { x, y: 0.0, width: 100.0, height: 100.0, landmarks: None, score: s };
        let kept = merge(vec![f(0.0, 0.7), f(10.0, 0.9), f(300.0, 0.8)]);
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0].x, 10.0, "the more confident of two overlapping boxes");
    }

    /// PICTOTOY_FACE=photo: prints what's found, for checking by eye.
    #[test]
    #[ignore]
    fn detect_on_a_photo() {
        let path = std::env::var("PICTOTOY_FACE").expect("set PICTOTOY_FACE");
        let (_, decoded) = crate::codecs::open(std::path::Path::new(&path)).unwrap();
        let started = std::time::Instant::now();
        let faces = detect(&decoded.image).unwrap();
        println!("{} faces in {:?}", faces.len(), started.elapsed());
        for f in &faces {
            println!("{f:?}");
        }
        assert!(!faces.is_empty());
    }
}
