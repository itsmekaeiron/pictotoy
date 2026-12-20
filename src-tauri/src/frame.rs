//! Framing a photo: quarter turns, flips, straightening and cropping.
//!
//! Coordinates follow the order the steps run in. The source is turned clockwise in quarter
//! turns, then flipped (the "turned" image, `tw × th`). Straightening rotates the turned image
//! about its centre on a canvas of the same size; the crop is an upright rectangle on that
//! canvas, kept inside the rotated photo so no empty corners are ever saved.
//!
//! Turns, flips and an unstraightened crop move whole pixels and are exact at every depth.
//! Straightening resamples once (Keys cubic, premultiplied linear light) and keeps the source's
//! depth, layout and alpha. `src/frame.ts` mirrors [`resolve`] for the viewer's overlay; the
//! two must agree.

use std::borrow::Cow;

use image::{DynamicImage, Rgba32FImage};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::{
    faces::Subject,
    upscale::{from_linear, restore_depth, to_linear},
};

/// The largest straightening angle, in degrees either way.
pub const MAX_ANGLE: f32 = 45.0;

/// Where an automatic crop sits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Anchor {
    #[default]
    Center,
    /// Centred on the people in the photo, as far as the photo allows.
    Faces,
}

/// What goes around the photo when its shape doesn't fit: instead of cropping, the whole photo
/// is kept and the rest of the shape is filled. Never invented content: a blur of the photo
/// itself, its edges mirrored, or one colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum Fill {
    Blur,
    Mirror,
    Color { color: [u8; 3] },
}

/// A crop on the straightened canvas, in fractions of the turned image's width and height.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CropRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FrameSettings {
    /// Clockwise quarter turns, 0–3.
    pub quarter: u8,
    /// Mirror left–right, after the turn.
    pub flip_h: bool,
    /// Mirror top–bottom, after the turn.
    pub flip_v: bool,
    /// Straightening in degrees; positive turns the picture clockwise.
    pub angle: f32,
    /// Width : height of the crop. `None` keeps the photo's own shape.
    pub aspect: Option<[u32; 2]>,
    /// A crop the user placed. `None` lets [`resolve`] place the largest crop that fits.
    pub crop: Option<CropRect>,
    pub anchor: Anchor,
    /// Keep the whole photo and fill around it, instead of cropping to `aspect`.
    pub fill: Option<Fill>,
}

impl FrameSettings {
    pub fn is_identity(&self) -> bool {
        self.quarter % 4 == 0
            && !self.flip_h
            && !self.flip_v
            && self.angle() == 0.0
            && self.aspect.is_none()
            && self.crop.is_none()
    }

    fn angle(&self) -> f32 {
        if self.angle.is_finite() {
            self.angle.clamp(-MAX_ANGLE, MAX_ANGLE)
        } else {
            0.0
        }
    }

    /// The size after the quarter turns.
    pub fn turned_size(&self, w: u32, h: u32) -> (u32, u32) {
        if self.quarter % 2 == 1 {
            (h, w)
        } else {
            (w, h)
        }
    }

    /// Whether the photo is kept whole and filled around (a shape, no crop placed by hand).
    pub fn fills(&self) -> bool {
        self.fill.is_some() && self.crop.is_none() && matches!(self.aspect, Some([a, b]) if a > 0 && b > 0)
    }

    /// Whether the automatic crop looks at the subject: faces, or else the part that stands out
    /// (so they must be found first).
    pub fn wants_faces(&self) -> bool {
        self.crop.is_none() && self.anchor == Anchor::Faces && !self.is_identity() && !self.fills()
    }
}

/// Where the crop sits, resolved for one photo.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Placement {
    /// The turned image's size.
    pub turned: (u32, u32),
    /// Straightening in degrees (clamped).
    pub angle: f32,
    /// The crop on the straightened canvas, in pixels: x, y, width, height. Whole pixels when
    /// the angle is 0.
    pub rect: [f64; 4],
    /// The saved size: the crop, or with a fill the shape around it.
    pub out: (u32, u32),
    /// Where the photo sits in `out` when it's filled around (0, 0 otherwise).
    pub pad: (u32, u32),
    /// Faces not wholly inside the crop.
    pub cut_faces: u32,
}

impl Placement {
    pub fn is_identity(&self) -> bool {
        self.angle == 0.0 && self.rect == [0.0, 0.0, f64::from(self.turned.0), f64::from(self.turned.1)] && self.out == self.turned
    }

    /// The photo's own size inside `out`.
    pub fn inner(&self) -> (u32, u32) {
        if self.angle == 0.0 {
            (self.rect[2] as u32, self.rect[3] as u32)
        } else {
            ((self.rect[2].round() as u32).max(1), (self.rect[3].round() as u32).max(1))
        }
    }
}

/// The size of `aspect` that holds `inner` whole, and where `inner` sits in it (centred).
pub fn padded(inner: (u32, u32), aspect: [u32; 2]) -> ((u32, u32), (u32, u32)) {
    let (iw, ih) = inner;
    let a = f64::from(aspect[0].max(1)) / f64::from(aspect[1].max(1));
    let (w, h) = if f64::from(iw) / f64::from(ih) < a {
        (((f64::from(ih) * a).round() as u32).max(iw), ih)
    } else {
        (iw, ((f64::from(iw) / a).round() as u32).max(ih))
    };
    ((w, h), ((w - iw) / 2, (h - ih) / 2))
}

const EPS: f64 = 1e-6;

struct Canvas {
    tw: f64,
    th: f64,
    cos: f64,
    sin: f64,
}

impl Canvas {
    fn new(tw: u32, th: u32, angle: f32) -> Self {
        let r = f64::from(angle).to_radians();
        Canvas { tw: f64::from(tw), th: f64::from(th), cos: r.cos(), sin: r.sin() }
    }

    /// A canvas point back in the turned image.
    fn unrotate(&self, x: f64, y: f64) -> (f64, f64) {
        let (dx, dy) = (x - self.tw / 2.0, y - self.th / 2.0);
        (self.cos * dx + self.sin * dy + self.tw / 2.0, -self.sin * dx + self.cos * dy + self.th / 2.0)
    }

    /// A turned-image point on the canvas.
    fn rotate(&self, x: f64, y: f64) -> (f64, f64) {
        let (dx, dy) = (x - self.tw / 2.0, y - self.th / 2.0);
        (self.cos * dx - self.sin * dy + self.tw / 2.0, self.sin * dx + self.cos * dy + self.th / 2.0)
    }

    fn holds(&self, r: [f64; 4]) -> bool {
        let [x, y, w, h] = r;
        let tol = EPS * self.tw.max(self.th);
        [(x, y), (x + w, y), (x, y + h), (x + w, y + h)].iter().all(|&(px, py)| {
            let (u, v) = self.unrotate(px, py);
            u >= -tol && v >= -tol && u <= self.tw + tol && v <= self.th + tol
        })
    }

    /// The largest `aspect` (width / height) crop centred on the canvas.
    fn largest(&self, aspect: f64) -> (f64, f64) {
        let (c, s) = (self.cos.abs(), self.sin.abs());
        let w = (self.tw / (c + s / aspect)).min(self.th / (s + c / aspect));
        (w, w / aspect)
    }

    /// `w × h` centred as near `(cx, cy)` as fits (it must fit at the canvas centre).
    fn place(&self, w: f64, h: f64, cx: f64, cy: f64) -> [f64; 4] {
        let rect = |x: f64, y: f64| [x - w / 2.0, y - h / 2.0, w, h];
        if self.holds(rect(cx, cy)) {
            return rect(cx, cy);
        }
        // The centres that fit form a convex region holding the canvas centre, so along any
        // segment from a centre that fits, those that fit are one stretch: binary search it.
        let reach = |from: (f64, f64), to: (f64, f64)| {
            let at = |t: f64| (from.0 + t * (to.0 - from.0), from.1 + t * (to.1 - from.1));
            let (mut lo, mut hi) = (0.0, 1.0);
            if self.holds({
                let p = at(1.0);
                rect(p.0, p.1)
            }) {
                return to;
            }
            for _ in 0..48 {
                let mid = (lo + hi) / 2.0;
                let p = at(mid);
                if self.holds(rect(p.0, p.1)) {
                    lo = mid
                } else {
                    hi = mid
                }
            }
            at(lo)
        };
        // As far toward the target as fits, then on toward it along each axis.
        let mut p = reach((self.tw / 2.0, self.th / 2.0), (cx, cy));
        for _ in 0..3 {
            let p0 = p;
            p = reach(p, (cx, p.1));
            p = reach(p, (p.0, cy));
            if (p.0 - p0.0).abs() + (p.1 - p0.1).abs() < 1e-9 {
                break;
            }
        }
        rect(p.0, p.1)
    }
}

/// A point in the source moved by the quarter turns and flips (continuous coordinates).
fn turn_point(f: &FrameSettings, w: u32, h: u32, x: f64, y: f64) -> (f64, f64) {
    let (mut x, mut y, mut w, mut h) = (x, y, f64::from(w), f64::from(h));
    for _ in 0..f.quarter % 4 {
        (x, y) = (h - y, x);
        (w, h) = (h, w);
    }
    if f.flip_h {
        x = w - x;
    }
    if f.flip_v {
        y = h - y;
    }
    (x, y)
}

/// A face's box on the straightened canvas.
fn face_box(f: &FrameSettings, canvas: &Canvas, w: u32, h: u32, s: &Subject) -> [f64; 4] {
    let (x0, y0) = (f64::from(s.x), f64::from(s.y));
    let (x1, y1) = (x0 + f64::from(s.width), y0 + f64::from(s.height));
    let pts = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].map(|(x, y)| {
        let (tx, ty) = turn_point(f, w, h, x, y);
        canvas.rotate(tx, ty)
    });
    let min_x = pts.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
    let min_y = pts.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
    let max_x = pts.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
    let max_y = pts.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
    [min_x, min_y, max_x - min_x, max_y - min_y]
}

/// Where `f`'s crop sits on a `w × h` source whose faces are `faces` (source pixels).
pub fn resolve(f: &FrameSettings, w: u32, h: u32, faces: &[Subject]) -> Placement {
    resolve_focus(f, w, h, faces, None)
}

/// [`resolve`], with the subject's centre (source pixels) to follow when there are no faces.
pub fn resolve_focus(f: &FrameSettings, w: u32, h: u32, faces: &[Subject], focus: Option<(f64, f64)>) -> Placement {
    let (tw, th) = f.turned_size(w.max(1), h.max(1));
    let angle = f.angle();
    let canvas = Canvas::new(tw, th, angle);
    let boxes: Vec<[f64; 4]> = faces.iter().map(|s| face_box(f, &canvas, w, h, s)).collect();

    let mut rect = match f.crop {
        Some(c) if c.w > 0.0 && c.h > 0.0 => {
            let (cw, ch) = (c.w * canvas.tw, c.h * canvas.th);
            let (cx, cy) = (c.x * canvas.tw + cw / 2.0, c.y * canvas.th + ch / 2.0);
            // Too big to fit anywhere: shrink to the largest of its shape, then slide in.
            let (mw, _) = canvas.largest(cw / ch);
            let k = (mw / cw).min(1.0);
            canvas.place(cw * k, ch * k, cx, cy)
        }
        _ => {
            let aspect = match f.aspect {
                // Filled around: the whole (straightened) photo, its own shape.
                Some([aw, ah]) if aw > 0 && ah > 0 && !f.fills() => f64::from(aw) / f64::from(ah),
                _ => canvas.tw / canvas.th,
            };
            let (cw, ch) = canvas.largest(aspect);
            let (mut cx, mut cy) = (canvas.tw / 2.0, canvas.th / 2.0);
            if f.anchor == Anchor::Faces && !boxes.is_empty() {
                let x0 = boxes.iter().map(|b| b[0]).fold(f64::INFINITY, f64::min);
                let y0 = boxes.iter().map(|b| b[1]).fold(f64::INFINITY, f64::min);
                let x1 = boxes.iter().map(|b| b[0] + b[2]).fold(f64::NEG_INFINITY, f64::max);
                let y1 = boxes.iter().map(|b| b[1] + b[3]).fold(f64::NEG_INFINITY, f64::max);
                (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
            } else if let (Anchor::Faces, Some((fx, fy))) = (f.anchor, focus) {
                let (tx, ty) = turn_point(f, w, h, fx, fy);
                (cx, cy) = canvas.rotate(tx, ty);
            }
            canvas.place(cw, ch, cx, cy)
        }
    };

    let out = if angle == 0.0 {
        // Whole pixels, inside the image.
        let x = rect[0].round().clamp(0.0, canvas.tw - 1.0);
        let y = rect[1].round().clamp(0.0, canvas.th - 1.0);
        let rw = rect[2].round().clamp(1.0, canvas.tw - x);
        let rh = rect[3].round().clamp(1.0, canvas.th - y);
        rect = [x, y, rw, rh];
        (rw as u32, rh as u32)
    } else {
        ((rect[2].round() as u32).max(1), (rect[3].round() as u32).max(1))
    };

    let cut_faces = boxes
        .iter()
        .filter(|b| {
            let tol = 0.5;
            b[0] < rect[0] - tol
                || b[1] < rect[1] - tol
                || b[0] + b[2] > rect[0] + rect[2] + tol
                || b[1] + b[3] > rect[1] + rect[3] + tol
        })
        .count() as u32;

    let (out, pad) = match f.aspect {
        Some(aspect) if f.fills() => padded(out, aspect),
        _ => (out, (0, 0)),
    };
    Placement { turned: (tw, th), angle, rect, out, pad, cut_faces }
}

/// `img` turned and flipped (exact).
fn turned<'a>(img: &'a DynamicImage, f: &FrameSettings) -> Cow<'a, DynamicImage> {
    let mut out = match f.quarter % 4 {
        1 => Cow::Owned(img.rotate90()),
        2 => Cow::Owned(img.rotate180()),
        3 => Cow::Owned(img.rotate270()),
        _ => Cow::Borrowed(img),
    };
    if f.flip_h {
        out = Cow::Owned(out.fliph());
    }
    if f.flip_v {
        out = Cow::Owned(out.flipv());
    }
    out
}

/// `img` framed as `p` places it.
pub fn apply(img: &DynamicImage, f: &FrameSettings, p: &Placement) -> DynamicImage {
    let t = turned(img, f);
    let inner = if p.angle == 0.0 {
        let [x, y, w, h] = p.rect.map(|v| v as u32);
        if (x, y, w, h) == (0, 0, t.width(), t.height()) { t.into_owned() } else { t.crop_imm(x, y, w, h) }
    } else {
        straighten(&t, p)
    };
    match f.fill {
        Some(fill) if f.fills() && p.out != (inner.width(), inner.height()) => fill_around(&inner, fill, p.out, p.pad),
        _ => inner,
    }
}

/// `inner` on a `size` canvas at `at`, the rest filled. The photo's own pixels are copied
/// exactly; the fill is made in float and stored at the photo's depth.
fn fill_around(inner: &DynamicImage, fill: Fill, size: (u32, u32), at: (u32, u32)) -> DynamicImage {
    let (w, h) = size;
    // A coloured fill around a grey photo: the photo becomes colour (same values) so the fill
    // keeps its colour.
    let promoted;
    let inner = match fill {
        Fill::Color { color } if !(color[0] == color[1] && color[1] == color[2]) && !inner.color().has_color() => {
            promoted = match inner {
                DynamicImage::ImageLuma8(_) => DynamicImage::ImageRgb8(inner.to_rgb8()),
                DynamicImage::ImageLumaA8(_) => DynamicImage::ImageRgba8(inner.to_rgba8()),
                DynamicImage::ImageLuma16(_) => DynamicImage::ImageRgb16(inner.to_rgb16()),
                _ => DynamicImage::ImageRgba16(inner.to_rgba16()),
            };
            &promoted
        }
        _ => inner,
    };
    let (iw, ih) = (inner.width(), inner.height());
    let src = inner.to_rgba32f();
    let background: Rgba32FImage = match fill {
        Fill::Color { color } => {
            let px = image::Rgba([f32::from(color[0]) / 255.0, f32::from(color[1]) / 255.0, f32::from(color[2]) / 255.0, 1.0]);
            Rgba32FImage::from_pixel(w, h, px)
        }
        Fill::Mirror => {
            // Reflected about each edge (period 2n, so any amount of padding works).
            let reflect = |v: i64, n: i64| {
                let m = v.rem_euclid(2 * n);
                if m < n { m } else { 2 * n - 1 - m }
            };
            Rgba32FImage::from_fn(w, h, |x, y| {
                let u = reflect(i64::from(x) - i64::from(at.0), i64::from(iw));
                let v = reflect(i64::from(y) - i64::from(at.1), i64::from(ih));
                *src.get_pixel(u as u32, v as u32)
            })
        }
        Fill::Blur => {
            // The photo scaled to cover the canvas, very soft and a little darker, so the photo
            // itself stands out in front of it.
            let k = (f64::from(w) / f64::from(iw)).max(f64::from(h) / f64::from(ih));
            let (cw, ch) = (((f64::from(iw) * k).ceil() as u32).max(w), ((f64::from(ih) * k).ceil() as u32).max(h));
            let tiny = image::imageops::resize(&src, (cw / 40).max(2), (ch / 40).max(2), image::imageops::FilterType::Triangle);
            let tiny = image::imageops::blur(&tiny, 1.5);
            let cover = image::imageops::resize(&tiny, cw, ch, image::imageops::FilterType::CatmullRom);
            let (ox, oy) = ((cw - w) / 2, (ch - h) / 2);
            Rgba32FImage::from_fn(w, h, |x, y| {
                let p = cover.get_pixel(x + ox, y + oy).0;
                image::Rgba([p[0].clamp(0.0, 1.0) * 0.85, p[1].clamp(0.0, 1.0) * 0.85, p[2].clamp(0.0, 1.0) * 0.85, 1.0])
            })
        }
    };
    let mut out = restore_depth(inner, background);
    paste(&mut out, inner, at);
    out
}

/// `inner` copied onto `onto` (the same pixel layout) at `at`, pixel for pixel.
fn paste(onto: &mut DynamicImage, inner: &DynamicImage, at: (u32, u32)) {
    use image::imageops::replace;
    let (x, y) = (i64::from(at.0), i64::from(at.1));
    match (onto, inner) {
        (DynamicImage::ImageLuma8(a), DynamicImage::ImageLuma8(b)) => replace(a, b, x, y),
        (DynamicImage::ImageLumaA8(a), DynamicImage::ImageLumaA8(b)) => replace(a, b, x, y),
        (DynamicImage::ImageRgb8(a), DynamicImage::ImageRgb8(b)) => replace(a, b, x, y),
        (DynamicImage::ImageRgba8(a), DynamicImage::ImageRgba8(b)) => replace(a, b, x, y),
        (DynamicImage::ImageLuma16(a), DynamicImage::ImageLuma16(b)) => replace(a, b, x, y),
        (DynamicImage::ImageLumaA16(a), DynamicImage::ImageLumaA16(b)) => replace(a, b, x, y),
        (DynamicImage::ImageRgb16(a), DynamicImage::ImageRgb16(b)) => replace(a, b, x, y),
        (DynamicImage::ImageRgba16(a), DynamicImage::ImageRgba16(b)) => replace(a, b, x, y),
        (DynamicImage::ImageRgb32F(a), DynamicImage::ImageRgb32F(b)) => replace(a, b, x, y),
        (DynamicImage::ImageRgba32F(a), DynamicImage::ImageRgba32F(b)) => replace(a, b, x, y),
        (onto, inner) => {
            // restore_depth gives one of the layouts above, so this isn't reached; just in case,
            // through float.
            let mut big = onto.to_rgba32f();
            replace(&mut big, &inner.to_rgba32f(), x, y);
            *onto = restore_depth(inner, big);
        }
    }
}

/// Keys cubic convolution weights (a = −0.5) for a sample `t` past the left tap pair.
fn keys(t: f32) -> [f32; 4] {
    const A: f32 = -0.5;
    let near = |x: f32| ((A + 2.0) * x - (A + 3.0)) * x * x + 1.0;
    let far = |x: f32| ((A * x - 5.0 * A) * x + 8.0 * A) * x - 4.0 * A;
    [far(1.0 + t), near(t), near(1.0 - t), far(2.0 - t)]
}

fn straighten(img: &DynamicImage, p: &Placement) -> DynamicImage {
    let float = matches!(img, DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_));
    let (tw, th) = (img.width() as usize, img.height() as usize);
    // Premultiplied, and in linear light unless the values already are.
    let mut src = img.to_rgba32f();
    src.par_chunks_mut(4).for_each(|px| {
        let a = px[3].clamp(0.0, 1.0);
        for v in &mut px[..3] {
            *v = if float { *v } else { to_linear(v.clamp(0.0, 1.0)) } * a;
        }
        px[3] = a;
    });
    let src = src.as_raw();
    let canvas = Canvas::new(tw as u32, th as u32, p.angle);
    let (ow, oh) = p.out;
    let [rx, ry, rw, rh] = p.rect;
    let (sx, sy) = (rw / f64::from(ow), rh / f64::from(oh));
    let mut out = vec![0f32; ow as usize * oh as usize * 4];
    out.par_chunks_mut(ow as usize * 4).enumerate().for_each(|(j, row)| {
        let py = ry + (j as f64 + 0.5) * sy;
        for i in 0..ow as usize {
            let px = rx + (i as f64 + 0.5) * sx;
            let (u, v) = canvas.unrotate(px, py);
            let (u, v) = (u - 0.5, v - 0.5);
            let (fu, fv) = (u.floor(), v.floor());
            let (wx, wy) = (keys((u - fu) as f32), keys((v - fv) as f32));
            let mut acc = [0f32; 4];
            for (dy, wyk) in wy.iter().enumerate() {
                let y = (fv as isize - 1 + dy as isize).clamp(0, th as isize - 1) as usize;
                for (dx, wxk) in wx.iter().enumerate() {
                    let x = (fu as isize - 1 + dx as isize).clamp(0, tw as isize - 1) as usize;
                    let w = wxk * wyk;
                    let s = &src[(y * tw + x) * 4..(y * tw + x) * 4 + 4];
                    for c in 0..4 {
                        acc[c] += s[c] * w;
                    }
                }
            }
            let a = acc[3].clamp(0.0, 1.0);
            let d = &mut row[i * 4..i * 4 + 4];
            for c in 0..3 {
                let v = if a > 0.0 { acc[c] / a } else { 0.0 };
                d[c] = if float { v } else { from_linear(v.clamp(0.0, 1.0)) };
            }
            d[3] = a;
        }
    });
    let rgba: Rgba32FImage = image::ImageBuffer::from_raw(ow, oh, out).expect("sized buffer");
    restore_depth(img, rgba)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{GenericImageView, ImageBuffer, Luma, LumaA, Rgb, Rgba};

    fn numbered(w: u32, h: u32) -> DynamicImage {
        DynamicImage::ImageRgba16(ImageBuffer::from_fn(w, h, |x, y| {
            Rgba([(x * 1000) as u16, (y * 1000) as u16, ((x + y * w) * 97) as u16, 40000])
        }))
    }

    fn face(x: f32, y: f32, s: f32) -> Subject {
        Subject { x, y, width: s, height: s, landmarks: None, score: 1.0 }
    }

    fn frame(f: &FrameSettings, img: &DynamicImage, faces: &[Subject]) -> (Placement, DynamicImage) {
        let p = resolve(f, img.width(), img.height(), faces);
        let out = apply(img, f, &p);
        (p, out)
    }

    #[test]
    fn nothing_set_is_the_whole_photo() {
        let img = numbered(5, 3);
        let f = FrameSettings::default();
        assert!(f.is_identity());
        let (p, out) = frame(&f, &img, &[]);
        assert!(p.is_identity());
        assert_eq!(out, img);
    }

    #[test]
    fn quarter_turns_and_flips_move_pixels_exactly() {
        let img = numbered(3, 2);
        let px = |i: &DynamicImage, x, y| i.get_pixel(x, y);
        // One clockwise turn: the top-left corner goes to the top-right.
        let f = FrameSettings { quarter: 1, ..Default::default() };
        let (p, out) = frame(&f, &img, &[]);
        assert_eq!((out.width(), out.height()), (2, 3));
        assert_eq!(p.out, (2, 3));
        assert_eq!(px(&out, 1, 0), px(&img, 0, 0));
        assert_eq!(px(&out, 0, 2), px(&img, 2, 1));
        // Four turns are none.
        let f4 = FrameSettings { quarter: 4, ..Default::default() };
        assert!(f4.is_identity());
        // Flip left–right after a half turn is a flip top–bottom.
        let a = frame(&FrameSettings { quarter: 2, flip_h: true, ..Default::default() }, &img, &[]).1;
        let b = frame(&FrameSettings { flip_v: true, ..Default::default() }, &img, &[]).1;
        assert_eq!(a, b);
        // Turn back: three more quarters.
        let f3 = FrameSettings { quarter: 3, ..Default::default() };
        let back = frame(&f3, &frame(&f, &img, &[]).1, &[]).1;
        assert_eq!(back, frame(&FrameSettings { quarter: 0, ..Default::default() }, &img, &[]).1);
    }

    #[test]
    fn an_aspect_takes_the_largest_centred_crop() {
        let img = numbered(400, 300);
        let f = FrameSettings { aspect: Some([1, 1]), ..Default::default() };
        let (p, out) = frame(&f, &img, &[]);
        assert_eq!(p.rect, [50.0, 0.0, 300.0, 300.0]);
        assert_eq!((out.width(), out.height()), (300, 300));
        assert_eq!(out.get_pixel(0, 0), img.get_pixel(50, 0));
        // 16:9 on a 4:3 photo keeps the width.
        let f = FrameSettings { aspect: Some([16, 9]), ..Default::default() };
        let p = resolve(&f, 400, 300, &[]);
        assert_eq!(p.out, (400, 225));
        assert_eq!(p.rect[1], 38.0); // (300 − 225) / 2 = 37.5, rounded
    }

    #[test]
    fn crops_keep_depth_layout_and_alpha() {
        let f = FrameSettings { aspect: Some([1, 1]), ..Default::default() };
        let images = [
            DynamicImage::ImageLuma8(ImageBuffer::from_fn(6, 4, |x, y| Luma([(x * 40 + y) as u8]))),
            DynamicImage::ImageLumaA16(ImageBuffer::from_fn(6, 4, |x, _| LumaA([x as u16 * 9000, 1234]))),
            DynamicImage::ImageRgb32F(ImageBuffer::from_fn(6, 4, |x, _| Rgb([x as f32 * 3.5, -0.25, 7.0]))),
            DynamicImage::ImageRgba8(ImageBuffer::from_fn(6, 4, |x, _| Rgba([x as u8, 2, 3, 77]))),
        ];
        for img in images {
            let (_, out) = frame(&f, &img, &[]);
            assert_eq!(out.color(), img.color());
            assert_eq!(out, img.crop_imm(1, 0, 4, 4));
        }
    }

    #[test]
    fn a_straightened_crop_never_shows_corners() {
        for angle in [-45.0f32, -12.5, -0.3, 3.0, 30.0, 45.0] {
            for aspect in [None, Some([1, 1]), Some([16, 9]), Some([4, 5])] {
                let f = FrameSettings { angle, aspect, ..Default::default() };
                let p = resolve(&f, 600, 400, &[]);
                let canvas = Canvas::new(600, 400, angle);
                assert!(canvas.holds(p.rect), "{angle} {aspect:?}");
                // And it's the largest: a little bigger no longer fits.
                let [x, y, w, h] = p.rect;
                let grown = [x - w * 0.005, y - h * 0.005, w * 1.01, h * 1.01];
                assert!(!canvas.holds(grown), "{angle} {aspect:?}");
            }
        }
    }

    #[test]
    fn straightening_keeps_flat_colour_and_depth() {
        let img = DynamicImage::ImageRgba16(ImageBuffer::from_pixel(90, 60, Rgba([12345, 40000, 65535, 50000])));
        let f = FrameSettings { angle: 7.0, ..Default::default() };
        let (p, out) = frame(&f, &img, &[]);
        assert_eq!(out.color(), img.color());
        assert_eq!((out.width(), out.height()), p.out);
        for px in out.to_rgba16().pixels() {
            for c in 0..4 {
                assert!((i32::from(px[c]) - i32::from(img.to_rgba16().get_pixel(0, 0)[c])).abs() <= 2, "{px:?}");
            }
        }
        // Float values outside 0–1 come through.
        let hdr = DynamicImage::ImageRgb32F(ImageBuffer::from_pixel(40, 40, Rgb([4.0, -0.5, 1.0])));
        let (_, out) = frame(&FrameSettings { angle: -20.0, ..Default::default() }, &hdr, &[]);
        assert!(matches!(out, DynamicImage::ImageRgb32F(_)));
        let px = out.as_rgb32f().unwrap().get_pixel(5, 5);
        assert!((px[0] - 4.0).abs() < 1e-4 && (px[1] + 0.5).abs() < 1e-4, "{px:?}");
    }

    #[test]
    fn straightening_turns_the_picture_the_right_way() {
        // A dot right of centre: turning clockwise moves it down.
        let mut buf = ImageBuffer::from_pixel(201, 201, Luma([0u8]));
        for y in 98..103 {
            for x in 158..163 {
                buf.put_pixel(x, y, Luma([255]));
            }
        }
        let img = DynamicImage::ImageLuma8(buf);
        let f = FrameSettings { angle: 30.0, aspect: Some([1, 1]), ..Default::default() };
        let (p, out) = frame(&f, &img, &[]);
        let (cx, cy) = (p.rect[0] + p.rect[2] / 2.0, p.rect[1] + p.rect[3] / 2.0);
        // Expected on the canvas: centre + 60 px rotated 30° clockwise.
        let r = 30f64.to_radians();
        let (ex, ey) = (100.5 + 60.0 * r.cos(), 100.5 + 60.0 * r.sin());
        let (ox, oy) = ((ex - p.rect[0]) as u32, (ey - p.rect[1]) as u32);
        assert!(out.get_pixel(ox, oy)[0] > 200, "{cx} {cy} {:?}", out.get_pixel(ox, oy));
    }

    #[test]
    fn the_faces_anchor_follows_the_people() {
        // A face on the right of a landscape photo: a square crop slides right, up to the edge.
        let f = FrameSettings { aspect: Some([1, 1]), anchor: Anchor::Faces, ..Default::default() };
        let p = resolve(&f, 400, 300, &[face(330.0, 100.0, 40.0)]);
        assert_eq!(p.rect, [100.0, 0.0, 300.0, 300.0]);
        assert_eq!(p.cut_faces, 0);
        let p = resolve(&f, 400, 300, &[face(200.0, 100.0, 40.0)]);
        assert_eq!(p.rect, [70.0, 0.0, 300.0, 300.0]);
        // Centred, the face at the right edge is cut.
        let centre = FrameSettings { anchor: Anchor::Center, ..f.clone() };
        assert_eq!(resolve(&centre, 400, 300, &[face(330.0, 100.0, 40.0)]).cut_faces, 1);
        // Faces are followed through a turn: the face at the right moves to the bottom.
        let turned = FrameSettings { quarter: 1, aspect: Some([1, 1]), ..f };
        let p = resolve(&turned, 400, 300, &[face(330.0, 100.0, 40.0)]);
        assert_eq!(p.turned, (300, 400));
        assert_eq!(p.rect, [0.0, 100.0, 300.0, 300.0]);
    }

    #[test]
    fn a_placed_crop_is_kept_inside_the_photo() {
        let f = FrameSettings { crop: Some(CropRect { x: 0.25, y: 0.25, w: 0.5, h: 0.5 }), ..Default::default() };
        assert_eq!(resolve(&f, 400, 300, &[]).rect, [100.0, 75.0, 200.0, 150.0]);
        // Past the edge: slid back in.
        let f = FrameSettings { crop: Some(CropRect { x: 0.8, y: 0.0, w: 0.5, h: 0.5 }), ..Default::default() };
        assert_eq!(resolve(&f, 400, 300, &[]).rect, [200.0, 0.0, 200.0, 150.0]);
        // Straightened: a full-size crop shrinks to fit, keeping its shape.
        let f = FrameSettings {
            angle: 10.0,
            crop: Some(CropRect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 }),
            ..Default::default()
        };
        let p = resolve(&f, 400, 300, &[]);
        assert!(Canvas::new(400, 300, 10.0).holds(p.rect));
        assert!((p.rect[2] / p.rect[3] - 4.0 / 3.0).abs() < 1e-9);
    }

    fn filled(fill: Fill, aspect: [u32; 2]) -> FrameSettings {
        FrameSettings { aspect: Some(aspect), fill: Some(fill), ..Default::default() }
    }

    #[test]
    fn a_fill_keeps_the_whole_photo_and_pads_to_the_shape() {
        let img = numbered(400, 300);
        // 1:1 on a 4:3 photo: 400 × 400, the photo in the middle, untouched.
        let f = filled(Fill::Color { color: [10, 20, 30] }, [1, 1]);
        assert!(f.fills() && !f.wants_faces());
        let (p, out) = frame(&f, &img, &[]);
        assert_eq!(p.rect, [0.0, 0.0, 400.0, 300.0]);
        assert_eq!((p.out, p.pad), ((400, 400), (0, 50)));
        assert_eq!(p.inner(), (400, 300));
        assert_eq!((out.width(), out.height()), (400, 400));
        assert_eq!(out.crop_imm(0, 50, 400, 300), img);
        assert_eq!(out.get_pixel(0, 0), Rgba([10, 20, 30, 255]));
        assert_eq!(out.get_pixel(399, 399), Rgba([10, 20, 30, 255]));
        // Odd padding: the extra pixel goes after.
        let p = resolve(&filled(Fill::Mirror, [16, 9]), 101, 101, &[]);
        assert_eq!((p.out, p.pad), ((180, 101), (39, 0)));
        // Already the shape: nothing added.
        let p = resolve(&filled(Fill::Blur, [4, 3]), 400, 300, &[]);
        assert_eq!((p.out, p.pad), ((400, 300), (0, 0)));
        assert_eq!(frame(&filled(Fill::Blur, [4, 3]), &img, &[]).1, img);
        // A crop placed by hand wins over the fill; a bad shape fills nothing.
        let placed = FrameSettings { crop: Some(CropRect { x: 0.0, y: 0.0, w: 0.5, h: 0.5 }), ..f };
        assert!(!placed.fills());
        assert!(!filled(Fill::Mirror, [0, 3]).fills());
        // Turned first, then filled: a quarter turn makes it 300 × 400, padded to 400 × 400.
        let turned = FrameSettings { quarter: 1, ..f };
        let p = resolve(&turned, 400, 300, &[]);
        assert_eq!((p.out, p.pad), ((400, 400), (50, 0)));
    }

    #[test]
    fn mirror_reflects_the_edges() {
        let img = numbered(4, 2);
        let (p, out) = frame(&filled(Fill::Mirror, [4, 4]), &img, &[]);
        assert_eq!((p.out, p.pad), ((4, 4), (0, 1)));
        // The row above the photo is its first row; the row below is its last.
        for x in 0..4 {
            assert_eq!(out.get_pixel(x, 0), img.get_pixel(x, 0));
            assert_eq!(out.get_pixel(x, 3), img.get_pixel(x, 1));
        }
        // Much more padding than photo still works (and stays exact for 16-bit).
        let wide = frame(&filled(Fill::Mirror, [5, 1]), &numbered(3, 3), &[]).1;
        assert_eq!((wide.width(), wide.height()), (15, 3));
        let small = numbered(3, 3);
        // The photo sits at x 6–8: 5 mirrors 6 (its first column), 3 mirrors 8, 2 starts over.
        assert_eq!(wide.get_pixel(5, 0), small.get_pixel(0, 0));
        assert_eq!(wide.get_pixel(3, 0), small.get_pixel(2, 0));
        assert_eq!(wide.get_pixel(2, 0), small.get_pixel(2, 0));
        assert_eq!(wide.get_pixel(0, 0), small.get_pixel(0, 0));
        assert_eq!(wide.crop_imm(6, 0, 3, 3), small);
    }

    #[test]
    fn blur_is_soft_darker_and_keeps_depth_and_alpha() {
        for img in [
            DynamicImage::ImageRgb8(ImageBuffer::from_fn(60, 40, |x, _| Rgb([if x < 30 { 250 } else { 10 }, 120, 60]))),
            DynamicImage::ImageLuma16(ImageBuffer::from_fn(60, 40, |x, _| Luma([if x < 30 { 60000 } else { 2000 }]))),
            DynamicImage::ImageLumaA8(ImageBuffer::from_fn(60, 40, |x, _| LumaA([x as u8 * 4, 200]))),
            DynamicImage::ImageRgba32F(ImageBuffer::from_fn(60, 40, |x, _| Rgba([x as f32 / 60.0, 0.5, 0.2, 1.0]))),
        ] {
            let (p, out) = frame(&filled(Fill::Blur, [1, 1]), &img, &[]);
            assert_eq!(p.out, (60, 60));
            assert_eq!(std::mem::discriminant(&out), std::mem::discriminant(&img));
            assert_eq!(out.crop_imm(0, 10, 60, 40), img);
            // Soft: neighbouring fill pixels differ only a little.
            let row = out.to_rgba32f();
            for x in 1..60 {
                let (a, b) = (row.get_pixel(x - 1, 2).0, row.get_pixel(x, 2).0);
                assert!((a[0] - b[0]).abs() < 0.12, "{img:?} step at {x}");
                assert_eq!(b[3], 1.0);
            }
            // Darker than the photo's brightest.
            let peak = img.to_rgba32f().pixels().map(|p| p.0[0]).fold(0.0, f32::max);
            assert!(row.pixels().take(60 * 10).all(|p| p.0[0] <= peak * 0.86 + 1e-3));
        }
    }

    #[test]
    fn a_colour_fill_around_a_grey_photo_stays_coloured() {
        let img = DynamicImage::ImageLuma8(ImageBuffer::from_fn(4, 2, |x, y| Luma([(x * 10 + y) as u8])));
        let out = frame(&filled(Fill::Color { color: [255, 0, 0] }, [1, 1]), &img, &[]).1;
        assert!(matches!(out, DynamicImage::ImageRgb8(_)));
        assert_eq!(out.get_pixel(0, 0), Rgba([255, 0, 0, 255]));
        assert_eq!(out.get_pixel(3, 2), Rgba([31, 31, 31, 255])); // the photo's (3, 1)
        // A grey fill keeps it grey.
        let grey = frame(&filled(Fill::Color { color: [9, 9, 9] }, [1, 1]), &img, &[]).1;
        assert!(matches!(grey, DynamicImage::ImageLuma8(_)));
    }

    #[test]
    fn with_no_faces_the_crop_follows_the_subject() {
        let f = FrameSettings { aspect: Some([1, 1]), anchor: Anchor::Faces, ..Default::default() };
        // Something at the far right of a landscape photo: the square slides right.
        let p = resolve_focus(&f, 400, 300, &[], Some((380.0, 150.0)));
        assert_eq!(p.rect, [100.0, 0.0, 300.0, 300.0]);
        // Nothing stands out: centred.
        assert_eq!(resolve_focus(&f, 400, 300, &[], None).rect, [50.0, 0.0, 300.0, 300.0]);
        // Faces win over the focus.
        let p = resolve_focus(&f, 400, 300, &[face(20.0, 100.0, 40.0)], Some((380.0, 150.0)));
        assert_eq!(p.rect, [0.0, 0.0, 300.0, 300.0]);
        // Centre anchor ignores it.
        let c = FrameSettings { anchor: Anchor::Center, ..f };
        assert_eq!(resolve_focus(&c, 400, 300, &[], Some((380.0, 150.0))).rect, [50.0, 0.0, 300.0, 300.0]);
        // Through a turn: the right of the photo is the bottom.
        let t = FrameSettings { quarter: 1, ..f };
        assert_eq!(resolve_focus(&t, 400, 300, &[], Some((380.0, 150.0))).rect, [0.0, 100.0, 300.0, 300.0]);
    }

    #[test]
    fn bad_numbers_are_harmless() {
        let f = FrameSettings { angle: f32::NAN, aspect: Some([0, 5]), ..Default::default() };
        let p = resolve(&f, 10, 10, &[]);
        assert!(p.is_identity());
        let f = FrameSettings { angle: 400.0, ..Default::default() };
        assert_eq!(resolve(&f, 10, 10, &[]).angle, MAX_ANGLE);
        let f = FrameSettings { crop: Some(CropRect { x: 0.5, y: 0.5, w: 0.0, h: 0.0 }), ..Default::default() };
        assert!(resolve(&f, 10, 10, &[]).is_identity());
    }
}
