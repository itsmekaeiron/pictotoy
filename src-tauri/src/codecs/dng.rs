//! Linear DNG with JPEG XL tiles (DNG 1.7, compression 52546), as written by iPhone ProRAW since
//! the iPhone 16 Pro. LibRaw reads these only when it's built with Adobe's DNG SDK, so we develop
//! them here. The pixels are already demosaiced (`LinearRaw`), so developing means:
//!
//! 1. decode each tile (jxl-oxide) and map its codes through the LinearizationTable;
//! 2. camera RGB → CIE XYZ (D50) from the interpolated ColorMatrix, AnalogBalance and
//!    AsShotNeutral, as in the DNG spec's "Mapping Camera Color Space to CIE XYZ Space";
//! 3. BaselineExposure, then the ProfileGainTableMap (local tone mapping), in linear ProPhoto;
//! 4. the ProfileToneCurve, applied hue-preserving as Adobe's reference renderer does;
//! 5. out to 16-bit Rec.2020 with the sRGB curve, like the LibRaw path.

use std::io::Cursor;

use image::{DynamicImage, ImageBuffer};
use rayon::prelude::*;

use super::Decoded;
use crate::{
    error::{Error, Result},
    metadata::exif_writer::{self, Value},
    registry::FormatId,
};

const F: FormatId = FormatId::Raw;
const COMPRESSION_JXL: u32 = 52546;
const PHOTOMETRIC_LINEAR_RAW: u32 = 34892;

// ---------------------------------------------------------------------------------------------
// A small read-only TIFF reader: enough for DNG tags of every numeric type.

#[derive(Clone, Copy)]
struct Tiff<'a> {
    data: &'a [u8],
    be: bool,
}

#[derive(Clone, Copy)]
struct Entry {
    tag: u16,
    ty: u16,
    count: u32,
    /// Where the value bytes are (inline or out of line).
    at: usize,
}

fn type_size(ty: u16) -> usize {
    match ty {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 | 11 | 13 => 4,
        5 | 10 | 12 => 8,
        _ => 0,
    }
}

impl<'a> Tiff<'a> {
    fn new(data: &'a [u8]) -> Option<Self> {
        match data.get(..4)? {
            b"II*\0" => Some(Self { data, be: false }),
            b"MM\0*" => Some(Self { data, be: true }),
            _ => None,
        }
    }

    fn bytes<const N: usize>(&self, at: usize) -> Option<[u8; N]> {
        let mut b: [u8; N] = self.data.get(at..at.checked_add(N)?)?.try_into().ok()?;
        if self.be != cfg!(target_endian = "big") {
            b.reverse();
        }
        Some(b)
    }

    fn u16(&self, at: usize) -> Option<u16> {
        self.bytes(at).map(u16::from_ne_bytes)
    }

    fn u32(&self, at: usize) -> Option<u32> {
        self.bytes(at).map(u32::from_ne_bytes)
    }

    fn entries(&self, ifd: usize) -> Vec<Entry> {
        let Some(count) = self.u16(ifd) else { return Vec::new() };
        (0..count as usize)
            .filter_map(|i| {
                let e = ifd + 2 + i * 12;
                let (tag, ty, count) = (self.u16(e)?, self.u16(e + 2)?, self.u32(e + 4)?);
                let size = type_size(ty).checked_mul(count as usize)?;
                let at = if size <= 4 { e + 8 } else { self.u32(e + 8)? as usize };
                self.data.get(at..at.checked_add(size)?)?;
                Some(Entry { tag, ty, count, at })
            })
            .collect()
    }

    fn find(&self, ifd: usize, tag: u16) -> Option<Entry> {
        self.entries(ifd).into_iter().find(|e| e.tag == tag)
    }

    /// Every value of a numeric tag, as f64.
    fn reals(&self, ifd: usize, tag: u16) -> Option<Vec<f64>> {
        let e = self.find(ifd, tag)?;
        (0..e.count as usize).map(|i| self.real(e, i)).collect()
    }

    fn real(&self, e: Entry, i: usize) -> Option<f64> {
        let at = e.at + i * type_size(e.ty);
        Some(match e.ty {
            1 | 7 => f64::from(*self.data.get(at)?),
            6 => f64::from(*self.data.get(at)? as i8),
            3 => f64::from(self.u16(at)?),
            8 => f64::from(self.u16(at)? as i16),
            4 | 13 => f64::from(self.u32(at)?),
            9 => f64::from(self.u32(at)? as i32),
            5 => f64::from(self.u32(at)?) / f64::from(self.u32(at + 4)?.max(1)),
            10 => f64::from(self.u32(at)? as i32) / f64::from((self.u32(at + 4)? as i32).max(1)),
            11 => f64::from(f32::from_bits(self.u32(at)?)),
            12 => f64::from_bits(u64::from_ne_bytes(self.bytes(at)?)),
            _ => return None,
        })
    }

    fn uint(&self, ifd: usize, tag: u16) -> Option<u32> {
        self.reals(ifd, tag)?.first().map(|&v| v as u32)
    }

    fn text(&self, ifd: usize, tag: u16) -> Option<String> {
        let e = self.find(ifd, tag).filter(|e| e.ty == 2)?;
        let raw = &self.data[e.at..e.at + e.count as usize];
        let s = String::from_utf8_lossy(raw.split(|&b| b == 0).next()?).trim().to_string();
        (!s.is_empty()).then_some(s)
    }

    fn raw(&self, e: Entry) -> &'a [u8] {
        &self.data[e.at..e.at + type_size(e.ty) * e.count as usize]
    }
}

/// The full-resolution image IFD: NewSubfileType 0, in IFD0 or one of its SubIFDs.
fn main_ifd(t: &Tiff) -> Option<usize> {
    let ifd0 = t.u32(4)? as usize;
    let mut candidates = vec![ifd0];
    if let Some(subs) = t.reals(ifd0, 330) {
        candidates.extend(subs.iter().map(|&o| o as usize));
    }
    candidates.into_iter().find(|&ifd| t.uint(ifd, 254).unwrap_or(0) == 0 && t.find(ifd, 256).is_some())
}

/// A linear DNG whose tiles are JPEG XL: the case LibRaw can't read without the DNG SDK.
pub fn is_jxl_linear_dng(bytes: &[u8]) -> bool {
    let Some(t) = Tiff::new(bytes) else { return false };
    let Some(ifd0) = t.u32(4) else { return false };
    if t.find(ifd0 as usize, 50706).is_none() {
        return false;
    }
    main_ifd(&t).is_some_and(|ifd| {
        t.uint(ifd, 259) == Some(COMPRESSION_JXL) && t.uint(ifd, 262) == Some(PHOTOMETRIC_LINEAR_RAW)
    })
}

// ---------------------------------------------------------------------------------------------
// 3×3 matrices.

type M3 = [[f64; 3]; 3];
type V3 = [f64; 3];

fn mul(a: &M3, b: &M3) -> M3 {
    let mut r = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            r[i][j] = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    r
}

fn apply(m: &M3, v: V3) -> V3 {
    [0, 1, 2].map(|i| m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2])
}

fn invert(m: &M3) -> Option<M3> {
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    if det.abs() < 1e-12 {
        return None;
    }
    let c = |r0: usize, r1: usize, c0: usize, c1: usize| m[r0][c0] * m[r1][c1] - m[r0][c1] * m[r1][c0];
    Some([
        [c(1, 2, 1, 2) / det, -c(0, 2, 1, 2) / det, c(0, 1, 1, 2) / det],
        [-c(1, 2, 0, 2) / det, c(0, 2, 0, 2) / det, -c(0, 1, 0, 2) / det],
        [c(1, 2, 0, 1) / det, -c(0, 2, 0, 1) / det, c(0, 1, 0, 1) / det],
    ])
}

fn diag(v: V3) -> M3 {
    [[v[0], 0.0, 0.0], [0.0, v[1], 0.0], [0.0, 0.0, v[2]]]
}

fn m3(v: &[f64]) -> Option<M3> {
    (v.len() >= 9).then(|| [[v[0], v[1], v[2]], [v[3], v[4], v[5]], [v[6], v[7], v[8]]])
}

const D50: V3 = [0.9642, 1.0, 0.8249];

/// XYZ (D50) → linear ProPhoto RGB (ROMM), the space Adobe's renderer works in.
const XYZ_TO_PROPHOTO: M3 =
    [[1.3459433, -0.2556075, -0.0511118], [-0.5445989, 1.5081673, 0.0205351], [0.0, 0.0, 1.2118128]];

/// XYZ (D65) → linear Rec.2020.
const XYZ_D65_TO_REC2020: M3 =
    [[1.7166512, -0.3556708, -0.2533663], [-0.6666844, 1.6164812, 0.0157685], [0.0176399, -0.0427706, 0.9421031]];

fn bradford(from: V3, to: V3) -> M3 {
    const B: M3 = [[0.8951, 0.2664, -0.1614], [-0.7502, 1.7135, 0.0367], [0.0389, -0.0685, 1.0296]];
    let inv = invert(&B).expect("Bradford is invertible");
    let (s, d) = (apply(&B, from), apply(&B, to));
    mul(&inv, &mul(&diag([d[0] / s[0], d[1] / s[1], d[2] / s[2]]), &B))
}

fn xy_to_xyz(xy: [f64; 2]) -> V3 {
    [xy[0] / xy[1], 1.0, (1.0 - xy[0] - xy[1]) / xy[1]]
}

fn xyz_to_xy(v: V3) -> [f64; 2] {
    let s = v[0] + v[1] + v[2];
    if s <= 0.0 { [0.3457, 0.3585] } else { [v[0] / s, v[1] / s] }
}

/// Correlated color temperature (McCamy). Only used to weight the two calibrations.
fn cct(xy: [f64; 2]) -> f64 {
    let n = (xy[0] - 0.3320) / (0.1858 - xy[1]);
    (449.0 * n.powi(3) + 3525.0 * n.powi(2) + 6823.3 * n + 5520.33).clamp(1500.0, 50000.0)
}

/// EXIF LightSource codes used as DNG calibration illuminants → temperature.
fn illuminant_temp(code: u32) -> Option<f64> {
    Some(match code {
        17 => 2856.0, // Standard light A
        18 => 4874.0, // B
        19 => 6774.0, // C
        20 => 5503.0, // D55
        21 => 6504.0, // D65
        22 => 7504.0, // D75
        23 => 5003.0, // D50
        24 => 3200.0, // ISO studio tungsten
        1 => 5500.0,  // Daylight
        2 => 4200.0,  // Fluorescent
        3 => 2850.0,  // Tungsten
        4 => 5500.0,  // Flash
        9 => 5500.0,  // Fine weather
        10 => 6500.0, // Cloudy
        11 => 7500.0, // Shade
        12 => 6430.0, // Daylight fluorescent
        13 => 5000.0, // Day white fluorescent
        14 => 4150.0, // Cool white fluorescent
        15 => 3450.0, // White fluorescent
        _ => return None,
    })
}

/// Camera RGB → XYZ (D50), scaled so the camera's white maps to Y = 1.
fn camera_to_xyz_d50(t: &Tiff, ifd0: usize) -> Result<M3> {
    let bad = |what: &str| Error::decode(F, format!("the DNG's {what} is missing or invalid"));
    let cm1 = t.reals(ifd0, 50721).and_then(|v| m3(&v)).ok_or_else(|| bad("ColorMatrix1"))?;
    let cm2 = t.reals(ifd0, 50722).and_then(|v| m3(&v));
    let cc1 = t.reals(ifd0, 50723).and_then(|v| m3(&v));
    let cc2 = t.reals(ifd0, 50724).and_then(|v| m3(&v));
    let ab = t.reals(ifd0, 50727).filter(|v| v.len() >= 3).map_or([1.0; 3], |v| [v[0], v[1], v[2]]);
    let t1 = t.uint(ifd0, 50778).and_then(illuminant_temp).unwrap_or(2856.0);
    let t2 = t.uint(ifd0, 50779).and_then(illuminant_temp).unwrap_or(6504.0);

    let xyz_to_camera = |temp: f64| -> M3 {
        // Interpolate linearly in inverse temperature, clamped to the two calibrations.
        let w = match cm2 {
            Some(_) if (t1 - t2).abs() > 1.0 => ((1.0 / temp - 1.0 / t2) / (1.0 / t1 - 1.0 / t2)).clamp(0.0, 1.0),
            _ => 1.0,
        };
        let lerp = |a: &M3, b: Option<&M3>| {
            let b = b.unwrap_or(a);
            let mut r = [[0.0; 3]; 3];
            for i in 0..3 {
                for j in 0..3 {
                    r[i][j] = w * a[i][j] + (1.0 - w) * b[i][j];
                }
            }
            r
        };
        let identity = diag([1.0; 3]);
        let cm = lerp(&cm1, cm2.as_ref());
        let cc = lerp(cc1.as_ref().unwrap_or(&identity), cc2.as_ref().or(cc1.as_ref()).or(Some(&identity)));
        mul(&diag(ab), &mul(&cc, &cm))
    };

    // The as-shot white, as a camera neutral or as xy.
    let neutral = t.reals(ifd0, 50728).filter(|v| v.len() >= 3).map(|v| [v[0], v[1], v[2]]);
    let mut white = match t.reals(ifd0, 50729).filter(|v| v.len() >= 2) {
        Some(xy) if neutral.is_none() => [xy[0], xy[1]],
        _ => [0.3457, 0.3585],
    };
    let neutral = neutral.unwrap_or_else(|| apply(&xyz_to_camera(cct(white)), xy_to_xyz(white)));
    // Find the white whose camera response is the neutral: it depends on the matrix, which
    // depends on the white's temperature. This converges in a few rounds.
    if t.reals(ifd0, 50728).is_some() {
        for _ in 0..30 {
            let m = invert(&xyz_to_camera(cct(white))).ok_or_else(|| bad("ColorMatrix"))?;
            let next = xyz_to_xy(apply(&m, neutral));
            let done = (next[0] - white[0]).abs() < 1e-7 && (next[1] - white[1]).abs() < 1e-7;
            white = next;
            if done {
                break;
            }
        }
    }
    let camera_to_xyz = invert(&xyz_to_camera(cct(white))).ok_or_else(|| bad("ColorMatrix"))?;
    let m = mul(&bradford(xy_to_xyz(white), D50), &camera_to_xyz);
    // A camera value equal to the neutral (normalized to a maximum of 1) is white: Y = 1.
    let max = neutral.iter().cloned().fold(f64::MIN, f64::max).max(1e-9);
    let y = apply(&m, neutral.map(|v| v / max))[1];
    if !(y.is_finite() && y > 0.0) {
        return Err(bad("color calibration"));
    }
    Ok(m.map(|row| row.map(|v| v / y)))
}

// ---------------------------------------------------------------------------------------------
// ProfileGainTableMap (DNG 1.7): a 3-D table of gains over (row, column, weighted pixel value).

struct GainTableMap {
    points_v: usize,
    points_h: usize,
    spacing_v: f64,
    spacing_h: f64,
    origin_v: f64,
    origin_h: f64,
    points_n: usize,
    weights: [f32; 5],
    table: Vec<f32>,
}

impl GainTableMap {
    fn parse(t: &Tiff, e: Entry) -> Option<Self> {
        let raw = t.raw(e);
        let tt = Tiff { data: raw, be: t.be };
        let mut at = 0;
        let mut u32 = || {
            let v = tt.u32(at);
            at += 4;
            v
        };
        let points_v = u32()? as usize;
        let points_h = u32()? as usize;
        let f64_at = |at: usize| tt.bytes::<8>(at).map(|b| f64::from_bits(u64::from_ne_bytes(b)));
        let (spacing_v, spacing_h, origin_v, origin_h) = (f64_at(8)?, f64_at(16)?, f64_at(24)?, f64_at(32)?);
        let points_n = tt.u32(40)? as usize;
        let f32_at = |at: usize| tt.u32(at).map(f32::from_bits);
        let weights = [f32_at(44)?, f32_at(48)?, f32_at(52)?, f32_at(56)?, f32_at(60)?];
        let len = points_v.checked_mul(points_h)?.checked_mul(points_n)?;
        if points_v == 0 || points_h == 0 || points_n < 2 || len > 64 << 20 || raw.len() < 64 + len * 4 {
            return None;
        }
        let table = (0..len).map(|i| f32_at(64 + i * 4)).collect::<Option<Vec<_>>>()?;
        Some(Self { points_v, points_h, spacing_v, spacing_h, origin_v, origin_h, points_n, weights, table })
    }

    /// Gain for a pixel at normalized position (v, h) in [0, 1] with linear RGB `rgb`.
    fn gain(&self, v: f64, h: f64, rgb: [f32; 3]) -> f32 {
        let [r, g, b] = rgb;
        let w = self.weights;
        let t = (w[0] * r.min(g).min(b) + w[1] * r.max(g).max(b) + w[2] * r + w[3] * g + w[4] * b).clamp(0.0, 1.0);
        let grid = |p: f64, origin: f64, spacing: f64, n: usize| -> (usize, usize, f32) {
            let x = ((p - origin) / spacing).clamp(0.0, (n - 1) as f64);
            let i = (x.floor() as usize).min(n - 1);
            (i, (i + 1).min(n - 1), (x - i as f64) as f32)
        };
        let (v0, v1, fv) = grid(v, self.origin_v, self.spacing_v, self.points_v);
        let (h0, h1, fh) = grid(h, self.origin_h, self.spacing_h, self.points_h);
        let z = t * (self.points_n - 1) as f32;
        let z0 = (z.floor() as usize).min(self.points_n - 1);
        let z1 = (z0 + 1).min(self.points_n - 1);
        let fz = z - z0 as f32;
        let at = |i: usize, j: usize| {
            let base = (i * self.points_h + j) * self.points_n;
            self.table[base + z0] * (1.0 - fz) + self.table[base + z1] * fz
        };
        let top = at(v0, h0) * (1.0 - fh) + at(v0, h1) * fh;
        let bottom = at(v1, h0) * (1.0 - fh) + at(v1, h1) * fh;
        top * (1.0 - fv) + bottom * fv
    }
}

// ---------------------------------------------------------------------------------------------
// ProfileToneCurve.

struct ToneCurve {
    lut: Vec<f32>,
}

impl ToneCurve {
    const SIZE: usize = 4096;

    /// From the tag's (input, output) pairs; piecewise linear, as a LUT over [0, 1].
    fn new(points: &[f64]) -> Option<Self> {
        let pts: Vec<(f64, f64)> = points.chunks_exact(2).map(|p| (p[0], p[1])).collect();
        if pts.len() < 2 || pts.windows(2).any(|w| w[1].0 < w[0].0) {
            return None;
        }
        let lut = (0..Self::SIZE)
            .map(|i| {
                let x = i as f64 / (Self::SIZE - 1) as f64;
                let k = pts.partition_point(|p| p.0 <= x).clamp(1, pts.len() - 1);
                let ((x0, y0), (x1, y1)) = (pts[k - 1], pts[k]);
                let f = if x1 > x0 { ((x - x0) / (x1 - x0)).clamp(0.0, 1.0) } else { 0.0 };
                (y0 + (y1 - y0) * f) as f32
            })
            .collect();
        Some(Self { lut })
    }

    fn eval(&self, x: f32) -> f32 {
        let p = x.clamp(0.0, 1.0) * (Self::SIZE - 1) as f32;
        let i = (p as usize).min(Self::SIZE - 2);
        let f = p - i as f32;
        self.lut[i] * (1.0 - f) + self.lut[i + 1] * f
    }

    /// Adobe's hue-preserving RGB tone: curve the largest and smallest channel, and place the
    /// middle one at the same relative position between them.
    fn apply_rgb(&self, rgb: [f32; 3]) -> [f32; 3] {
        let [r, g, b] = rgb.map(|v| v.clamp(0.0, 1.0));
        let tone = |hi: f32, mid: f32, lo: f32| {
            let (h, l) = (self.eval(hi), self.eval(lo));
            let m = if hi > lo { l + (h - l) * (mid - lo) / (hi - lo) } else { h };
            (h, m, l)
        };
        if r >= g {
            if g >= b {
                let (h, m, l) = tone(r, g, b);
                [h, m, l]
            } else if b >= r {
                let (h, m, l) = tone(b, r, g);
                [m, l, h]
            } else {
                let (h, m, l) = tone(r, b, g);
                [h, l, m]
            }
        } else if r >= b {
            let (h, m, l) = tone(g, r, b);
            [m, h, l]
        } else if b >= g {
            let (h, m, l) = tone(b, g, r);
            [l, m, h]
        } else {
            let (h, m, l) = tone(g, b, r);
            [l, h, m]
        }
    }
}

fn srgb_encode(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

// ---------------------------------------------------------------------------------------------

/// One decoded tile: its grid position, size, the integer range its samples were scaled from,
/// and RGB samples in [0, 1].
struct Tile {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
    code_max: f64,
    samples: Vec<f32>,
}

pub fn decode(bytes: &[u8]) -> Result<Decoded> {
    let bad = |what: &str| Error::decode(F, format!("this DNG has an unsupported {what}"));
    let t = Tiff::new(bytes).ok_or_else(|| bad("container"))?;
    let ifd0 = t.u32(4).ok_or_else(|| bad("container"))? as usize;
    let ifd = main_ifd(&t).ok_or_else(|| bad("layout"))?;
    let width = t.uint(ifd, 256).ok_or_else(|| bad("size"))?;
    let height = t.uint(ifd, 257).ok_or_else(|| bad("size"))?;
    super::check_size(F, width, height)?;
    if t.uint(ifd, 277) != Some(3) {
        return Err(bad("channel count"));
    }
    let tile_w = t.uint(ifd, 322).ok_or_else(|| bad("tiling"))?;
    let tile_h = t.uint(ifd, 323).ok_or_else(|| bad("tiling"))?;
    let offsets = t.reals(ifd, 324).ok_or_else(|| bad("tiling"))?;
    let counts = t.reals(ifd, 325).ok_or_else(|| bad("tiling"))?;
    let across = width.div_ceil(tile_w.max(1)) as usize;
    let down = height.div_ceil(tile_h.max(1)) as usize;
    if tile_w == 0 || tile_h == 0 || offsets.len() < across * down || counts.len() < offsets.len() {
        return Err(bad("tiling"));
    }

    // Linearization: codes → linear, normalized by black and white levels.
    let lin = t.reals(ifd, 50712).filter(|l| l.len() >= 2);
    let black = t.reals(ifd, 50714).and_then(|v| v.first().copied()).unwrap_or(0.0);
    let white = t.reals(ifd, 50717).and_then(|v| v.first().copied()).unwrap_or(65535.0);
    let range = (white - black).max(1.0);
    let linearize = |code: f64| -> f32 {
        let v = match &lin {
            Some(l) => {
                let x = code.clamp(0.0, (l.len() - 1) as f64);
                let i = (x as usize).min(l.len() - 2);
                l[i] + (l[i + 1] - l[i]) * (x - i as f64)
            }
            None => code,
        };
        ((v - black) / range) as f32
    };

    // Decode tiles in parallel into one camera-RGB buffer.
    let (w, h) = (width as usize, height as usize);
    let mut camera = vec![0f32; w * h * 3];
    let tiles: Vec<(usize, usize)> = (0..down).flat_map(|ty| (0..across).map(move |tx| (tx, ty))).collect();
    // Each tile renders to [0, 1] over its own integer range; the codes are that times its max.
    let decoded: Vec<Result<Tile>> = tiles
        .par_iter()
        .map(|&(tx, ty)| {
            let i = ty * across + tx;
            let (off, len) = (offsets[i] as usize, counts[i] as usize);
            let data = bytes.get(off..off.checked_add(len).ok_or_else(|| bad("tile"))?).ok_or_else(|| bad("tile"))?;
            let mut image = jxl_oxide::JxlImage::builder().read(Cursor::new(data)).map_err(|e| Error::decode(F, e))?;
            // Lossy tiles are XYB. jxl-oxide's own path back to an enumerated space clips colors
            // outside sRGB, and these codes are wide-gamut camera values: let Little CMS do it.
            if image.image_header().metadata.xyb_encoded {
                image.set_cms(jxl_oxide::Lcms2);
                if let Some(cicp) = super::jxl::enum_cicp(&image.image_header().metadata.colour_encoding) {
                    if let Some(icc) = crate::color::icc_from_cicp(cicp)? {
                        image.request_icc(&icc).map_err(|e| Error::decode(F, e))?;
                    }
                }
            }
            let code_max = match image.image_header().metadata.bit_depth {
                jxl_oxide::image::BitDepth::IntegerSample { bits_per_sample } => {
                    f64::from((1u32 << bits_per_sample.clamp(1, 24)) - 1)
                }
                jxl_oxide::image::BitDepth::FloatSample { .. } => 1.0,
            };
            let render = image.render_frame(0).map_err(|e| Error::decode(F, e))?;
            let mut stream = render.stream();
            if stream.channels() != 3 {
                return Err(bad("tile layout"));
            }
            let (sw, sh) = (stream.width() as usize, stream.height() as usize);
            let mut buf = vec![0f32; sw * sh * 3];
            stream.write_to_buffer(&mut buf);
            Ok(Tile { x: tx, y: ty, width: sw, height: sh, code_max, samples: buf })
        })
        .collect();
    for tile in decoded {
        let Tile { x: tx, y: ty, width: sw, height: sh, code_max, samples: buf } = tile?;
        let (x0, y0) = (tx * tile_w as usize, ty * tile_h as usize);
        for y in 0..sh.min(h.saturating_sub(y0)) {
            let cols = sw.min(w.saturating_sub(x0));
            let src = &buf[y * sw * 3..(y * sw + cols) * 3];
            let dst = &mut camera[((y0 + y) * w + x0) * 3..((y0 + y) * w + x0 + cols) * 3];
            for (d, s) in dst.iter_mut().zip(src) {
                *d = linearize(f64::from(*s) * code_max);
            }
        }
    }

    // Color and tone.
    let to_xyz = camera_to_xyz_d50(&t, ifd0)?;
    let exposure = t.reals(ifd0, 50730).and_then(|v| v.first().copied()).unwrap_or(0.0)
        + t.reals(ifd0, 51109).and_then(|v| v.first().copied()).unwrap_or(0.0);
    let to_prophoto = mul(&XYZ_TO_PROPHOTO, &to_xyz).map(|r| r.map(|v| v * exposure.exp2()));
    let prophoto_to_rec2020 = mul(
        &XYZ_D65_TO_REC2020,
        &mul(&bradford(D50, xy_to_xyz([0.3127, 0.3290])), &invert(&XYZ_TO_PROPHOTO).expect("invertible")),
    );
    let gain_map = t.find(ifd, 52525).or_else(|| t.find(ifd0, 52525)).and_then(|e| GainTableMap::parse(&t, e));
    let tone = t.reals(ifd0, 50940).and_then(|p| ToneCurve::new(&p));
    let f = |m: &M3| m.map(|r| r.map(|v| v as f32));
    let (to_prophoto, to_rec2020) = (f(&to_prophoto), f(&prophoto_to_rec2020));
    let mat = |m: &[[f32; 3]; 3], p: [f32; 3]| [0, 1, 2].map(|i| m[i][0] * p[0] + m[i][1] * p[1] + m[i][2] * p[2]);

    let mut out = vec![0u16; w * h * 3];
    out.par_chunks_mut(w * 3).zip(camera.par_chunks(w * 3)).enumerate().for_each(|(y, (dst, src))| {
        let v = (y as f64 + 0.5) / h as f64;
        for (x, (d, s)) in dst.chunks_exact_mut(3).zip(src.chunks_exact(3)).enumerate() {
            let mut p = mat(&to_prophoto, [s[0], s[1], s[2]]);
            if let Some(map) = &gain_map {
                let g = map.gain(v, (x as f64 + 0.5) / w as f64, p);
                p = p.map(|c| c * g);
            }
            if let Some(tone) = &tone {
                p = tone.apply_rgb(p);
            }
            let q = mat(&to_rec2020, p.map(|c| c.clamp(0.0, 1.0)));
            for (o, c) in d.iter_mut().zip(q) {
                *o = (srgb_encode(c) * 65535.0).round() as u16;
            }
        }
    });

    let image = DynamicImage::ImageRgb16(
        ImageBuffer::from_raw(width, height, out).ok_or_else(|| Error::decode(F, "malformed image"))?,
    );
    let meta = crate::metadata::Metadata {
        icc: crate::color::icc_from_cicp(super::raw::OUTPUT_CICP)?,
        exif: Some(exif_from(&t, ifd0)),
        xmp: None,
    };
    let mut decoded = Decoded::still(F, image, meta, "Pictotoy DNG (JPEG XL tiles)");
    decoded.info.bit_depth = 16;
    // Applied (and reset in EXIF) when decoding finishes, as for every format.
    decoded.info.orientation = t.uint(ifd0, 274).filter(|o| (1..=8).contains(o)).unwrap_or(1) as u16;
    Ok(decoded)
}

/// Rebuild EXIF from the DNG: camera facts from IFD0, plus the Exif and GPS IFDs carried over
/// field by field (except the MakerNote, whose internal offsets wouldn't survive the move).
fn exif_from(t: &Tiff, ifd0: usize) -> Vec<u8> {
    let mut fields0 = vec![(0x0112, Value::Short(1))];
    for tag in [0x010F, 0x0110, 0x0132, 0x013B, 0x8298] {
        if let Some(s) = t.text(ifd0, tag) {
            fields0.push((tag, Value::Ascii(s)));
        }
    }
    let software = t.text(ifd0, 0x0131).map_or("Pictotoy".to_string(), |s| format!("{s} (Pictotoy)"));
    fields0.push((0x0131, Value::Ascii(software)));
    let copy = |tag: u16| -> Vec<(u16, Value)> {
        let Some(sub) = t.uint(ifd0, tag) else { return Vec::new() };
        t.entries(sub as usize)
            .into_iter()
            .filter(|e| e.tag != 0x927C && e.tag != 0xA005 && type_size(e.ty) > 0)
            .map(|e| (e.tag, Value::Raw { ty: e.ty, count: e.count, bytes: to_le(t, e) }))
            .collect()
    };
    exif_writer::build(fields0, copy(0x8769), copy(0x8825))
}

/// An entry's value bytes in little-endian order.
fn to_le(t: &Tiff, e: Entry) -> Vec<u8> {
    let mut raw = t.raw(e).to_vec();
    if t.be {
        let unit = match e.ty {
            3 | 8 => 2,
            4 | 9 | 11 | 13 | 5 | 10 => 4, // rationals are two 4-byte halves
            12 => 8,
            _ => 1,
        };
        if unit > 1 {
            raw.chunks_exact_mut(unit).for_each(<[u8]>::reverse);
        }
    }
    raw
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tone_curve_keeps_hue_order_and_neutrals() {
        // An S-curve: shadows down, midtones up.
        let curve = ToneCurve::new(&[0.0, 0.0, 0.25, 0.2, 0.5, 0.6, 1.0, 1.0]).unwrap();
        assert!((curve.eval(0.5) - 0.6).abs() < 1e-3);
        let gray = curve.apply_rgb([0.5, 0.5, 0.5]);
        assert!(gray.iter().all(|&c| (c - 0.6).abs() < 1e-3), "{gray:?}");
        // Every channel order keeps its order, and the max/min channels follow the curve.
        for rgb in
            [[0.8, 0.4, 0.1], [0.1, 0.8, 0.4], [0.4, 0.1, 0.8], [0.8, 0.1, 0.4], [0.4, 0.8, 0.1], [0.1, 0.4, 0.8]]
        {
            let out = curve.apply_rgb(rgb);
            for i in 0..3 {
                for j in 0..3 {
                    if rgb[i] > rgb[j] {
                        assert!(out[i] > out[j], "{rgb:?} → {out:?}");
                    }
                }
            }
            assert!((out.iter().cloned().fold(0.0, f32::max) - curve.eval(0.8)).abs() < 1e-4);
        }
    }

    #[test]
    fn gain_table_map_interpolates_in_space_and_value() {
        // 2×2 grid over the image, 2 points along the weighted value: gain 1 at t = 0, and at
        // t = 1 a gain of 2 on the left column and 4 on the right.
        let map = GainTableMap {
            points_v: 2,
            points_h: 2,
            spacing_v: 1.0,
            spacing_h: 1.0,
            origin_v: 0.0,
            origin_h: 0.0,
            points_n: 2,
            weights: [0.0, 1.0, 0.0, 0.0, 0.0], // t = max(R, G, B)
            table: vec![1.0, 2.0, 1.0, 4.0, 1.0, 2.0, 1.0, 4.0],
        };
        assert!((map.gain(0.0, 0.0, [0.0; 3]) - 1.0).abs() < 1e-6);
        assert!((map.gain(0.0, 0.0, [1.0, 0.2, 0.2]) - 2.0).abs() < 1e-6);
        assert!((map.gain(0.5, 1.0, [1.0, 0.0, 0.0]) - 4.0).abs() < 1e-6);
        assert!((map.gain(0.5, 0.5, [0.5, 0.0, 0.0]) - 2.0).abs() < 1e-6); // (1+3)/2 at t = 0.5
        // Outside the grid it holds the edge value; the weighted value clamps to [0, 1].
        assert!((map.gain(-1.0, 2.0, [9.0, 0.0, 0.0]) - 4.0).abs() < 1e-6);
    }

    #[test]
    fn color_math_round_trips() {
        let m = [[2.0, 1.0, 0.0], [0.5, 3.0, 1.0], [0.0, 1.0, 4.0]];
        let id = mul(&m, &invert(&m).unwrap());
        for (i, row) in id.iter().enumerate() {
            for (j, v) in row.iter().enumerate() {
                assert!((v - if i == j { 1.0 } else { 0.0 }).abs() < 1e-12);
            }
        }
        // Bradford maps the source white onto the destination white.
        let d65 = xy_to_xyz([0.3127, 0.3290]);
        let out = apply(&bradford(d65, D50), d65);
        assert!(out.iter().zip(D50).all(|(a, b)| (a - b).abs() < 1e-4), "{out:?}");
        assert!((cct([0.3127, 0.3290]) - 6504.0).abs() < 60.0);
        assert!((cct([0.4476, 0.4074]) - 2856.0).abs() < 30.0);
    }
}
