//! Skin retouching for the people the user picks: smoothing that keeps pores, even tone,
//! brightening, warmth and a soft "glass skin" glow.
//!
//! - **Where.** Only skin inside each selected face and its neck. Each face's own skin color is
//!   sampled from its cheeks and nose bridge, so the mask adapts to any skin tone and lighting;
//!   eyes, brows and lips are cut out using the landmarks, and the mask follows edges (a guided
//!   filter) so hair and background stay sharp.
//! - **Smoothing** is a frequency split in OKLab: blemishes and uneven patches (the middle band,
//!   relative to the face's size) are reduced, while the finest band (pores, fine texture) is
//!   mostly kept, so skin doesn't turn to plastic. The base layer is edge-preserving, so the
//!   shape of the face (nose, jaw, cheekbones) stays.
//! - **Glow** brightens the skin's own highlights (cheekbones, nose bridge, forehead) softly and
//!   lowers their chroma a little, the dewy sheen of "glass skin".
//! - Scales follow each face's size, so a preview and the full-resolution result match.

use image::{DynamicImage, RgbaImage};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::{
    codecs::Decoded,
    color,
    error::Result,
    faces::Subject,
    looks::{self, Space},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RetouchSettings {
    /// 0–100: how much blemishes and uneven texture are smoothed.
    pub smooth: u8,
    /// 0–100: how much fine texture (pores) is kept under the smoothing.
    pub texture: u8,
    /// 0–100: evens out blotches and redness.
    pub even: u8,
    /// 0–100: lifts the skin's brightness.
    pub brighten: u8,
    /// 0–100: soft luminous highlights ("glass skin").
    pub glow: u8,
    /// −50…50: cooler or warmer skin.
    pub warmth: i8,
}

impl RetouchSettings {
    pub fn is_neutral(&self) -> bool {
        self.smooth == 0 && self.even == 0 && self.brighten == 0 && self.glow == 0 && self.warmth == 0
    }
}

/// Retouch the subjects in a decoded image. HDR and animated images are returned unchanged.
pub fn apply(mut decoded: Decoded, s: &RetouchSettings, subjects: &[Subject]) -> Result<Decoded> {
    if s.is_neutral() || subjects.is_empty() || !looks::supported(decoded.info.cicp) || !decoded.frames.is_empty() {
        return Ok(decoded);
    }
    let profile = color::source_profile(decoded.meta.icc.as_deref(), decoded.info.cicp)?;
    let img = &mut decoded.image;
    let color = img.color().has_color();
    let float = matches!(img, DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_));
    for region in regions(subjects, img.width(), img.height(), 1) {
        let crop = img.crop_imm(region.x, region.y, region.w, region.h);
        let mut px: Vec<[f32; 4]> = crop.to_rgba32f().pixels().map(|p| p.0).collect();
        let space = Space::of(&crop, profile.as_deref())?;
        looks::in_linear(&mut px, &space, !float, |px| retouch(px, region.w as usize, region.h as usize, &region.faces, s, color))?;
        let out = looks::rebuild(&crop, region.w, region.h, &px);
        paste(img, &out, region.x, region.y);
    }
    Ok(decoded)
}

/// Retouch an 8-bit display image (sRGB or Display P3) in place.
pub fn apply_display(img: &mut RgbaImage, display_p3: bool, color: bool, s: &RetouchSettings, subjects: &[Subject]) {
    for (x, y, patch) in display_patches(img, display_p3, color, s, subjects, 1) {
        image::imageops::replace(img, &patch, i64::from(x), i64::from(y));
    }
}

/// The retouched parts of an 8-bit display image (sRGB or Display P3), as patches to lay over
/// it: the viewer's preview. Patch corners are multiples of `align` where the image allows.
pub fn display_patches(img: &RgbaImage, display_p3: bool, color: bool, s: &RetouchSettings, subjects: &[Subject], align: u32) -> Vec<(u32, u32, RgbaImage)> {
    display_patches_unless(img, display_p3, color, s, subjects, align, &|| false).unwrap_or_default()
}

/// `display_patches`, given up (`None`) as soon as `stale` says a newer preview is wanted;
/// it's asked before each region around the faces.
#[allow(clippy::too_many_arguments)]
pub fn display_patches_unless(
    img: &RgbaImage,
    display_p3: bool,
    color: bool,
    s: &RetouchSettings,
    subjects: &[Subject],
    align: u32,
    stale: &dyn Fn() -> bool,
) -> Option<Vec<(u32, u32, RgbaImage)>> {
    let mut patches = Vec::new();
    if s.is_neutral() || subjects.is_empty() {
        return Some(patches);
    }
    let lin = looks::srgb_lut();
    for region in regions(subjects, img.width(), img.height(), align) {
        if stale() {
            return None;
        }
        let (w, h) = (region.w as usize, region.h as usize);
        let mut px: Vec<[f32; 4]> = Vec::with_capacity(w * h);
        for y in region.y..region.y + region.h {
            for x in region.x..region.x + region.w {
                let p = img.get_pixel(x, y).0;
                let mut rgb = [lin[p[0] as usize], lin[p[1] as usize], lin[p[2] as usize]];
                if display_p3 {
                    rgb = looks::mul(&looks::P3_TO_709, rgb);
                }
                px.push([rgb[0], rgb[1], rgb[2], f32::from(p[3]) / 255.0]);
            }
        }
        retouch(&mut px, w, h, &region.faces, s, color);
        let mut patch = image::imageops::crop_imm(img, region.x, region.y, region.w, region.h).to_image();
        patch.as_mut().par_chunks_mut(4 * w).enumerate().for_each(|(row, out)| {
            for (col, q) in out.chunks_exact_mut(4).enumerate() {
                let p = px[row * w + col];
                let (x, y) = (region.x + col as u32, region.y + row as u32);
                let rgb = [p[0], p[1], p[2]].map(|v| if v.is_finite() { v } else { 0.0 });
                let gray = looks::luminance(rgb).clamp(0.0, 1.0);
                let rgb = looks::fit_toward(if display_p3 { looks::mul(&looks::BT709_TO_P3, rgb) } else { rgb }, gray).map(color::srgb_encode);
                for c in 0..3 {
                    q[c] = looks::q8(rgb[c], x, y, c as u32);
                }
            }
        });
        patches.push((region.x, region.y, patch));
    }
    Some(patches)
}

// ---- Regions: the part of the image around each face, merged where they overlap.

struct Region {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    /// The faces in region coordinates.
    faces: Vec<Subject>,
}

fn regions(subjects: &[Subject], width: u32, height: u32, align: u32) -> Vec<Region> {
    let align = align.max(1);
    let bounds = |f: &Subject| {
        let (cx, cy) = (f.x + f.width / 2.0, f.y + f.height / 2.0);
        let x0 = (cx - 1.4 * f.width).floor().max(0.0) as u32 / align * align;
        let y0 = (cy - 1.2 * f.height).floor().max(0.0) as u32 / align * align;
        let x1 = ((cx + 1.4 * f.width).max(0.0).ceil() as u32).div_ceil(align).saturating_mul(align).min(width);
        let y1 = ((cy + 2.1 * f.height).max(0.0).ceil() as u32).div_ceil(align).saturating_mul(align).min(height);
        [x0, y0, x1, y1]
    };
    let mut groups: Vec<([u32; 4], Vec<Subject>)> = Vec::new();
    for f in subjects.iter().filter(|f| f.width >= 6.0 && f.height >= 6.0 && f.x < width as f32 && f.y < height as f32) {
        let mut b = bounds(f);
        let mut members = vec![*f];
        // Absorb every group this one overlaps, repeatedly, so chains merge too.
        loop {
            let hit = groups.iter().position(|(g, _)| g[0] < b[2] && b[0] < g[2] && g[1] < b[3] && b[1] < g[3]);
            let Some(i) = hit else { break };
            let (g, m) = groups.swap_remove(i);
            b = [b[0].min(g[0]), b[1].min(g[1]), b[2].max(g[2]), b[3].max(g[3])];
            members.extend(m);
        }
        groups.push((b, members));
    }
    groups
        .into_iter()
        .filter(|(b, _)| b[2] > b[0] + 4 && b[3] > b[1] + 4)
        .map(|(b, members)| {
            let (ox, oy) = (b[0] as f32, b[1] as f32);
            let faces = members
                .into_iter()
                .map(|f| Subject {
                    x: f.x - ox,
                    y: f.y - oy,
                    landmarks: Some(f.points().map(|[x, y]| [x - ox, y - oy])),
                    ..f
                })
                .collect();
            Region { x: b[0], y: b[1], w: b[2] - b[0], h: b[3] - b[1], faces }
        })
        .collect()
}

fn paste(dst: &mut DynamicImage, src: &DynamicImage, x: u32, y: u32) {
    use image::imageops::replace;
    let (x, y) = (i64::from(x), i64::from(y));
    match (dst, src) {
        (DynamicImage::ImageLuma8(d), DynamicImage::ImageLuma8(s)) => replace(d, s, x, y),
        (DynamicImage::ImageLumaA8(d), DynamicImage::ImageLumaA8(s)) => replace(d, s, x, y),
        (DynamicImage::ImageRgb8(d), DynamicImage::ImageRgb8(s)) => replace(d, s, x, y),
        (DynamicImage::ImageRgba8(d), DynamicImage::ImageRgba8(s)) => replace(d, s, x, y),
        (DynamicImage::ImageLuma16(d), DynamicImage::ImageLuma16(s)) => replace(d, s, x, y),
        (DynamicImage::ImageLumaA16(d), DynamicImage::ImageLumaA16(s)) => replace(d, s, x, y),
        (DynamicImage::ImageRgb16(d), DynamicImage::ImageRgb16(s)) => replace(d, s, x, y),
        (DynamicImage::ImageRgba16(d), DynamicImage::ImageRgba16(s)) => replace(d, s, x, y),
        (DynamicImage::ImageRgb32F(d), DynamicImage::ImageRgb32F(s)) => replace(d, s, x, y),
        (DynamicImage::ImageRgba32F(d), DynamicImage::ImageRgba32F(s)) => replace(d, s, x, y),
        (d, s) => {
            // `rebuild` keeps the layout, so this doesn't happen; convert rather than lose it.
            let s = match d {
                DynamicImage::ImageRgb8(_) => DynamicImage::ImageRgb8(s.to_rgb8()),
                _ => DynamicImage::ImageRgba32F(s.to_rgba32f()),
            };
            if std::mem::discriminant(d) == std::mem::discriminant(&s) {
                paste(d, &s, x as u32, y as u32);
            }
        }
    }
}

// ---- Planes and filters.

/// Box mean of radius `r` (edges repeat), horizontally then vertically.
fn box_mean(src: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    if r == 0 {
        return src.to_vec();
    }
    let norm = 1.0 / (2 * r + 1) as f32;
    let mut tmp = vec![0.0; w * h];
    tmp.par_chunks_mut(w).zip(src.par_chunks(w)).for_each(|(out, row)| {
        let at = |i: isize| row[i.clamp(0, w as isize - 1) as usize];
        let mut sum: f32 = (-(r as isize)..=r as isize).map(at).sum();
        for (x, o) in out.iter_mut().enumerate() {
            *o = sum * norm;
            sum += at(x as isize + r as isize + 1) - at(x as isize - r as isize);
        }
    });
    let mut out = vec![0.0; w * h];
    const CHUNK: usize = 64;
    let columns: Vec<(usize, Vec<f32>)> = (0..w.div_ceil(CHUNK))
        .into_par_iter()
        .map(|c| {
            let (x0, x1) = (c * CHUNK, ((c + 1) * CHUNK).min(w));
            let cw = x1 - x0;
            let at = |y: isize, x: usize| tmp[y.clamp(0, h as isize - 1) as usize * w + x];
            let mut sum = vec![0.0f32; cw];
            for (i, s) in sum.iter_mut().enumerate() {
                *s = (-(r as isize)..=r as isize).map(|y| at(y, x0 + i)).sum();
            }
            let mut block = vec![0.0; cw * h];
            for y in 0..h {
                for i in 0..cw {
                    block[y * cw + i] = sum[i] * norm;
                    sum[i] += at(y as isize + r as isize + 1, x0 + i) - at(y as isize - r as isize, x0 + i);
                }
            }
            (x0, block)
        })
        .collect();
    for (x0, block) in columns {
        let cw = block.len() / h.max(1);
        for y in 0..h {
            out[y * w + x0..y * w + x0 + cw].copy_from_slice(&block[y * cw..(y + 1) * cw]);
        }
    }
    out
}

/// Gaussian blur, approximated by three box blurs.
fn gauss(src: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    if sigma < 0.5 {
        return src.to_vec();
    }
    let r = ((((4.0 * sigma * sigma + 1.0).sqrt() - 1.0) / 2.0).round() as usize).max(1);
    let a = box_mean(src, w, h, r);
    let b = box_mean(&a, w, h, r);
    box_mean(&b, w, h, r)
}

/// Guided filter (He et al.): smooths `src` while following the edges of `guide`.
fn guided(guide: &[f32], src: &[f32], w: usize, h: usize, r: usize, eps: f32) -> Vec<f32> {
    let mean_i = box_mean(guide, w, h, r);
    let mean_p = box_mean(src, w, h, r);
    let ii: Vec<f32> = guide.par_iter().map(|v| v * v).collect();
    let ip: Vec<f32> = guide.par_iter().zip(src).map(|(a, b)| a * b).collect();
    let corr_ii = box_mean(&ii, w, h, r);
    let corr_ip = box_mean(&ip, w, h, r);
    let n = w * h;
    let (mut a, mut b) = (vec![0.0; n], vec![0.0; n]);
    a.par_iter_mut().zip(b.par_iter_mut()).enumerate().for_each(|(i, (a, b))| {
        let var = corr_ii[i] - mean_i[i] * mean_i[i];
        let cov = corr_ip[i] - mean_i[i] * mean_p[i];
        *a = cov / (var + eps);
        *b = mean_p[i] - *a * mean_i[i];
    });
    let (ma, mb) = (box_mean(&a, w, h, r), box_mean(&b, w, h, r));
    (0..n).into_par_iter().map(|i| ma[i] * guide[i] + mb[i]).collect()
}

fn median(v: &mut [f32]) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let mid = v.len() / 2;
    *v.select_nth_unstable_by(mid, f32::total_cmp).1
}

// ---- The mask.

/// Squared normalized distance from (x, y) to an ellipse centered at `c` with radii (rx, ry),
/// in a frame rotated by (cos, sin): 1 on the ellipse's edge.
fn ellipse(x: f32, y: f32, c: [f32; 2], rx: f32, ry: f32, (cos, sin): (f32, f32)) -> f32 {
    let (dx, dy) = (x - c[0], y - c[1]);
    let (u, v) = (dx * cos + dy * sin, -dx * sin + dy * cos);
    (u / rx).powi(2) + (v / ry).powi(2)
}

struct Skin {
    l: f32,
    a: f32,
    b: f32,
    sigma_l: f32,
    sigma_c: f32,
}

/// How much each pixel of the region is this face's skin, 0–1, before refinement.
fn face_mask(lab: &[[f32; 3]], w: usize, h: usize, f: &Subject, color: bool) -> (Vec<f32>, Skin) {
    let [e0, e1, nose, m0, m1] = f.points();
    let mid_eyes = [(e0[0] + e1[0]) / 2.0, (e0[1] + e1[1]) / 2.0];
    let mid_mouth = [(m0[0] + m1[0]) / 2.0, (m0[1] + m1[1]) / 2.0];
    let eye_d = (e1[0] - e0[0]).hypot(e1[1] - e0[1]).max(0.25 * f.width);
    let mouth_w = (m1[0] - m0[0]).hypot(m1[1] - m0[1]).max(0.35 * eye_d);
    // The face's frame: the eye axis, and "up" across it.
    let angle = (e1[1] - e0[1]).atan2(e1[0] - e0[0]);
    let rot = (angle.cos(), angle.sin());
    let up = [rot.1, -rot.0];
    let lerp = |a: [f32; 2], b: [f32; 2], t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
    let shift = |p: [f32; 2], d: [f32; 2], k: f32| [p[0] + d[0] * k, p[1] + d[1] * k];

    // Sample the skin: both cheeks and the nose bridge.
    let away = [(e0[0] - e1[0]) / eye_d, (e0[1] - e1[1]) / eye_d];
    let cheeks = [
        shift(lerp(e0, m0, 0.5), away, 0.12 * eye_d),
        shift(lerp(e1, m1, 0.5), away, -0.12 * eye_d),
        lerp(mid_eyes, nose, 0.45),
    ];
    let rs = 0.13 * eye_d;
    let step = ((rs / 6.0) as usize).max(1);
    let (mut ls, mut as_, mut bs) = (Vec::new(), Vec::new(), Vec::new());
    for c in cheeks {
        let (x0, x1) = ((c[0] - rs).max(0.0) as usize, ((c[0] + rs).max(0.0) as usize).min(w.saturating_sub(1)));
        let (y0, y1) = ((c[1] - rs).max(0.0) as usize, ((c[1] + rs).max(0.0) as usize).min(h.saturating_sub(1)));
        for y in (y0..=y1).step_by(step) {
            for x in (x0..=x1).step_by(step) {
                if (x as f32 - c[0]).hypot(y as f32 - c[1]) <= rs {
                    let p = lab[y * w + x];
                    ls.push(p[0]);
                    as_.push(p[1]);
                    bs.push(p[2]);
                }
            }
        }
    }
    let (l0, a0, b0) = (median(&mut ls.clone()), median(&mut as_.clone()), median(&mut bs.clone()));
    let mad = |v: &[f32], m: f32| median(&mut v.iter().map(|x| (x - m).abs()).collect::<Vec<_>>());
    let skin = Skin {
        l: l0,
        a: a0,
        b: b0,
        sigma_l: (3.0 * mad(&ls, l0)).clamp(0.1, 0.25),
        sigma_c: (2.5 * mad(&as_, a0).hypot(mad(&bs, b0))).clamp(0.015, 0.05),
    };

    let center = shift(lerp(mid_eyes, mid_mouth, 0.5), up, 0.08 * f.height);
    let neck = shift(lerp(mid_eyes, mid_mouth, 0.5), up, -f.height);
    let brows = [shift(e0, up, 0.3 * eye_d), shift(e1, up, 0.3 * eye_d)];
    let mut mask = vec![0.0; w * h];
    mask.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let yf = y as f32 + 0.5;
        for (x, m) in row.iter_mut().enumerate() {
            let xf = x as f32 + 0.5;
            let face = 1.0 - looks::smoothstep(0.7, 1.1, ellipse(xf, yf, center, 0.58 * f.width, 0.74 * f.height, rot));
            let throat = 1.0 - looks::smoothstep(0.55, 1.1, ellipse(xf, yf, neck, 0.36 * f.width, 0.6 * f.height, rot));
            let spatial = face.max(throat * 0.9);
            if spatial <= 0.0 {
                continue;
            }
            let keep = |c: [f32; 2], rx: f32, ry: f32| looks::smoothstep(0.55, 1.3, ellipse(xf, yf, c, rx, ry, rot));
            let features = keep(e0, 0.3 * eye_d, 0.16 * eye_d)
                * keep(e1, 0.3 * eye_d, 0.16 * eye_d)
                * keep(brows[0], 0.36 * eye_d, 0.11 * eye_d)
                * keep(brows[1], 0.36 * eye_d, 0.11 * eye_d)
                * keep(mid_mouth, 0.62 * mouth_w, 0.34 * mouth_w);
            let p = lab[y * w + x];
            let dl = (p[0] - skin.l) / skin.sigma_l;
            let dc = if color { (p[1] - skin.a).hypot(p[2] - skin.b) / skin.sigma_c } else { 0.0 };
            let likely = (-0.5 * (dl * dl + dc * dc)).exp();
            *m = spatial * features * likely;
        }
    });
    (mask, skin)
}

// ---- The retouch.

/// Retouch linear BT.709 pixels of a region around `faces` (in region coordinates).
fn retouch(px: &mut [[f32; 4]], w: usize, h: usize, faces: &[Subject], s: &RetouchSettings, color: bool) {
    if faces.is_empty() || w < 4 || h < 4 {
        return;
    }
    let lab: Vec<[f32; 3]> = px.par_iter().map(|p| looks::to_oklab([p[0].max(0.0), p[1].max(0.0), p[2].max(0.0)])).collect();
    let plane = |c: usize| -> Vec<f32> { lab.par_iter().map(|p| p[c]).collect() };
    let (l, a, b) = (plane(0), plane(1), plane(2));

    // The mask: every face's skin, refined to follow edges.
    let fw = faces.iter().map(|f| f.width).fold(f32::MAX, f32::min).max(8.0);
    let mut mask = vec![0.0f32; w * h];
    let mut skin_l = 0.0;
    for f in faces {
        let (m, skin) = face_mask(&lab, w, h, f, color);
        skin_l += skin.l / faces.len() as f32;
        mask.par_iter_mut().zip(m).for_each(|(o, v)| *o = o.max(v));
    }
    let mask = guided(&l, &mask, w, h, ((fw / 40.0) as usize).max(2), 0.004);
    let mask: Vec<f32> = gauss(&mask, w, h, (fw / 150.0).max(0.8)).into_iter().map(|v| v.clamp(0.0, 1.0)).collect();

    let smooth = f32::from(s.smooth.min(100)) / 100.0 * 0.92;
    let texture = f32::from(s.texture.min(100)) / 100.0;
    let even = f32::from(s.even.min(100)) / 100.0;
    let brighten = f32::from(s.brighten.min(100)) / 100.0;
    let glow = f32::from(s.glow.min(100)) / 100.0;
    let warmth = f32::from(s.warmth.clamp(-50, 50)) / 50.0;

    // Frequency split: fine (pores) | middle (blemishes, unevenness) | base (shape, shading).
    let sigma_fine = (fw / 300.0).clamp(0.6, 3.5);
    let radius = ((fw / 18.0) as usize).max(2);
    let fine = [gauss(&l, w, h, sigma_fine), gauss(&a, w, h, sigma_fine), gauss(&b, w, h, sigma_fine)];
    let base = [
        guided(&fine[0], &fine[0], w, h, radius, 0.0012),
        guided(&fine[0], &fine[1], w, h, radius, 0.0012),
        guided(&fine[0], &fine[2], w, h, radius, 0.0012),
    ];
    let even_l = if even > 0.0 { gauss(&base[0], w, h, fw / 10.0) } else { Vec::new() };
    let even_a = if even > 0.0 { gauss(&base[1], w, h, fw / 5.0) } else { Vec::new() };
    let even_b = if even > 0.0 { gauss(&base[2], w, h, fw / 5.0) } else { Vec::new() };
    let (sheen, bloom) = if glow > 0.0 {
        let lit: Vec<f32> = base[0].par_iter().zip(&mask).map(|(&v, &m)| looks::smoothstep(skin_l - 0.02, skin_l + 0.12, v) * m).collect();
        let over: Vec<f32> = base[0].par_iter().zip(&mask).map(|(&v, &m)| (v - skin_l).max(0.0) * m).collect();
        (gauss(&lit, w, h, fw / 25.0), gauss(&over, w, h, fw / 10.0))
    } else {
        (Vec::new(), Vec::new())
    };

    let keep_fine = 1.0 - smooth * (1.0 - texture);
    px.par_iter_mut().enumerate().for_each(|(i, p)| {
        let m = mask[i];
        if m <= 0.002 {
            return;
        }
        let orig = [l[i], a[i], b[i]];
        let mut out = [0.0f32; 3];
        for c in 0..3 {
            let src = [&l, &a, &b][c][i];
            out[c] = base[c][i] + (fine[c][i] - base[c][i]) * (1.0 - smooth) + (src - fine[c][i]) * keep_fine;
        }
        if even > 0.0 {
            out[0] += even * 0.25 * (even_l[i] - base[0][i]);
            out[1] += even * 0.8 * (even_a[i] - base[1][i]);
            out[2] += even * 0.8 * (even_b[i] - base[2][i]);
        }
        if brighten > 0.0 {
            out[0] += brighten * 0.3 * out[0].clamp(0.0, 1.0) * (1.0 - out[0]).max(0.0);
            out[1] *= 1.0 - 0.1 * brighten;
            out[2] *= 1.0 - 0.1 * brighten;
        }
        if warmth != 0.0 && color {
            out[1] += warmth * 0.004;
            out[2] += warmth * 0.012;
        }
        if glow > 0.0 {
            out[0] += glow * (0.06 * sheen[i] + 0.5 * bloom[i]);
            let dewy = 1.0 - 0.25 * glow * sheen[i];
            out[1] *= dewy;
            out[2] *= dewy;
        }
        out[0] = out[0].clamp(0.0, 1.2);
        if !color {
            out[1] = orig[1];
            out[2] = orig[2];
        }
        let mixed: [f32; 3] = std::array::from_fn(|c| orig[c] + (out[c] - orig[c]) * m);
        let rgb = looks::from_oklab(mixed);
        if rgb.iter().all(|v| v.is_finite()) {
            p[..3].copy_from_slice(&rgb);
        }
    });
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    /// A cartoon face: a skin-colored oval with blotchy noise, dark eyes, red lips, on blue.
    pub(crate) fn face() -> (DynamicImage, Subject) {
        let hash = |x: u32, y: u32| {
            let mut v = x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263);
            v = (v ^ (v >> 13)).wrapping_mul(1_274_126_177);
            (v >> 24) as f32 / 255.0 - 0.5
        };
        let subject = Subject {
            x: 150.0,
            y: 120.0,
            width: 200.0,
            height: 260.0,
            landmarks: Some([[210.0, 220.0], [290.0, 220.0], [250.0, 275.0], [218.0, 318.0], [282.0, 318.0]]),
            score: 1.0,
        };
        let img = RgbImage::from_fn(500, 560, |x, y| {
            let (fx, fy) = ((x as f32 - 250.0) / 100.0, (y as f32 - 250.0) / 135.0);
            let in_face = fx * fx + fy * fy < 1.0 || (fx.abs() < 0.5 && y > 300 && y < 520);
            let eye = [[210.0, 220.0], [290.0, 220.0]].iter().any(|e: &[f32; 2]| (x as f32 - e[0]).hypot(y as f32 - e[1]) < 9.0);
            let lips = ((x as f32 - 250.0) / 32.0).powi(2) + ((y as f32 - 318.0) / 9.0).powi(2) < 1.0;
            if eye {
                Rgb([30, 25, 20])
            } else if lips {
                Rgb([170, 70, 80])
            } else if in_face {
                // Blotches (middle scale) and grain (fine scale).
                let blotch = hash(x / 6, y / 6) * 22.0;
                let grain = hash(x, y) * 6.0;
                let v = |c: f32| (c + blotch + grain).round().clamp(0.0, 255.0) as u8;
                Rgb([v(205.0), v(160.0), v(135.0)])
            } else {
                Rgb([60, 90, 150])
            }
        });
        (DynamicImage::ImageRgb8(img), subject)
    }

    fn roughness(img: &RgbImage, x0: u32, y0: u32, size: u32) -> f32 {
        let mut sum = 0.0;
        for y in y0..y0 + size {
            for x in x0..x0 + size {
                let d = |a: [u8; 3], b: [u8; 3]| (0..3).map(|c| (f32::from(a[c]) - f32::from(b[c])).abs()).sum::<f32>();
                sum += d(img.get_pixel(x, y).0, img.get_pixel(x + 1, y).0) + d(img.get_pixel(x, y).0, img.get_pixel(x, y + 1).0);
            }
        }
        sum / (size * size) as f32
    }

    fn decoded(img: DynamicImage) -> Decoded {
        Decoded::still(crate::registry::FormatId::Png, img, crate::metadata::Metadata::default(), "test")
    }

    const FULL: RetouchSettings = RetouchSettings { smooth: 100, texture: 50, even: 60, brighten: 30, glow: 50, warmth: 0 };

    #[test]
    fn smooths_skin_and_leaves_the_rest() {
        let (img, subject) = face();
        let out = apply(decoded(img.clone()), &FULL, &[subject]).unwrap().image;
        let (before, after) = (img.to_rgb8(), out.to_rgb8());
        // A cheek gets much smoother.
        let (rb, ra) = (roughness(&before, 195, 250, 24), roughness(&after, 195, 250, 24));
        assert!(ra < rb * 0.6, "cheek roughness {rb} → {ra}");
        // Far background is untouched; background next to the face barely moves.
        assert_eq!(before.get_pixel(5, 5), after.get_pixel(5, 5));
        let near = |x, y| (0..3).map(|c| (i32::from(before.get_pixel(x, y)[c]) - i32::from(after.get_pixel(x, y)[c])).abs()).max().unwrap();
        assert!(near(130, 250) <= 2, "background beside the face changed by {}", near(130, 250));
        // Eyes and lips stay as they were.
        assert!(near(210, 220) <= 3 && near(290, 220) <= 3, "eyes changed");
        assert!(near(250, 318) <= 6, "lips changed by {}", near(250, 318));
        // Brightening and glow lift the skin.
        let luma = |i: &RgbImage, x, y| i.get_pixel(x, y).0.iter().map(|&v| f32::from(v)).sum::<f32>();
        let avg = |i: &RgbImage| (0..20).map(|k| luma(i, 230 + k, 200)).sum::<f32>();
        assert!(avg(&after) > avg(&before), "skin not brighter");
    }

    #[test]
    fn neutral_settings_and_no_subjects_change_nothing() {
        let (img, subject) = face();
        let neutral = RetouchSettings { smooth: 0, texture: 50, even: 0, brighten: 0, glow: 0, warmth: 0 };
        assert_eq!(apply(decoded(img.clone()), &neutral, &[subject]).unwrap().image, img);
        assert_eq!(apply(decoded(img.clone()), &FULL, &[]).unwrap().image, img);
    }

    #[test]
    fn keeps_layout_and_depth() {
        let (img, subject) = face();
        let img16 = DynamicImage::ImageRgba16(img.to_rgba16());
        let out = apply(decoded(img16), &FULL, &[subject]).unwrap().image;
        assert!(matches!(out, DynamicImage::ImageRgba16(_)));
        assert!(out.as_rgba16().unwrap().pixels().all(|p| p[3] == 65535));
    }

    #[test]
    fn the_preview_matches_the_conversion() {
        let (img, subject) = face();
        let converted = apply(decoded(img.clone()), &FULL, &[subject]).unwrap().image.to_rgba8();
        let mut shown = img.to_rgba8();
        apply_display(&mut shown, false, true, &FULL, &[subject]);
        let diff = converted.pixels().zip(shown.pixels()).map(|(a, b)| (0..3).map(|c| (i32::from(a[c]) - i32::from(b[c])).abs()).max().unwrap()).max().unwrap();
        assert!(diff <= 2, "preview differs by {diff}");
    }

    /// For tuning by eye: PICTOTOY_FACE=photo PICTOTOY_RETOUCH_OUT=out.png writes the largest
    /// face as it is, then retouched naturally, then as glass skin.
    #[test]
    #[ignore]
    fn retouch_sheet() {
        let src = std::env::var("PICTOTOY_FACE").expect("set PICTOTOY_FACE");
        let out = std::env::var("PICTOTOY_RETOUCH_OUT").expect("set PICTOTOY_RETOUCH_OUT");
        let (_, decoded) = crate::codecs::open(std::path::Path::new(&src)).unwrap();
        let faces = crate::faces::detect(&decoded.image).unwrap();
        let f = faces[0];
        let (x, y, w, h) = if std::env::var("PICTOTOY_RETOUCH_ZOOM").is_ok() {
            // 1:1 around the left cheek.
            let [e0, _, _, m0, _] = f.points();
            let c = [(e0[0] + m0[0]) / 2.0, (e0[1] + m0[1]) / 2.0];
            ((c[0] - 250.0).max(0.0) as u32, (c[1] - 300.0).max(0.0) as u32, 500, 600)
        } else {
            ((f.x - 0.5 * f.width).max(0.0) as u32, (f.y - 0.3 * f.height).max(0.0) as u32, (2.0 * f.width) as u32, (1.8 * f.height) as u32)
        };
        let w = w.min(decoded.image.width() - x);
        let h = h.min(decoded.image.height() - y);
        let natural = RetouchSettings { smooth: 45, texture: 70, even: 35, brighten: 10, glow: 15, warmth: 0 };
        let glass = RetouchSettings { smooth: 70, texture: 60, even: 55, brighten: 25, glow: 60, warmth: 0 };
        let mut tiles = vec![decoded.image.crop_imm(x, y, w, h)];
        for s in [natural, glass] {
            let started = std::time::Instant::now();
            let d = apply(Decoded { image: decoded.image.clone(), meta: decoded.meta.clone(), info: decoded.info.clone(), frames: Vec::new() }, &s, &faces).unwrap();
            println!("retouched {} faces in {:?}", faces.len(), started.elapsed());
            tiles.push(d.image.crop_imm(x, y, w, h));
        }
        let scale = (700.0 / h as f32).min(1.0);
        let (tw, th) = ((w as f32 * scale) as u32, (h as f32 * scale) as u32);
        let mut sheet = image::RgbImage::new(tw * 3 + 20, th);
        for (i, t) in tiles.iter().enumerate() {
            let t = t.resize_exact(tw, th, image::imageops::FilterType::Lanczos3).to_rgb8();
            image::imageops::replace(&mut sheet, &t, i64::from(i as u32 * (tw + 10)), 0);
        }
        sheet.save(out).unwrap();
    }

    #[test]
    fn faces_that_overlap_are_retouched_once() {
        let f = |x: f32| Subject { x, y: 100.0, width: 100.0, height: 120.0, landmarks: None, score: 1.0 };
        let r = regions(&[f(100.0), f(180.0), f(900.0)], 1200, 600, 16);
        assert!(r.iter().all(|g| g.x % 16 == 0 && g.y % 16 == 0));
        assert_eq!(r.len(), 2);
        assert_eq!(r.iter().map(|g| g.faces.len()).sum::<usize>(), 3);
    }
}
