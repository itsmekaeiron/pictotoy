//! The look preview on the GPU: a look baked into a 3D table (`looks::bake_lut`), sampled the
//! way the viewer's shader samples it, and the check that the GPU shows what the conversion
//! saves (CIEDE2000 against `looks::grade_tile`'s own math).

use crate::looks::{LookSettings, TilePixel, P3_TO_709};

/// Nodes per axis of the table the viewer uses.
pub const LUT_SIZE: usize = 65;

/// Nodes per axis of the table shown while a slider moves (a quarter of the data, baked in a
/// quarter of the time); it passes the same ΔE2000 limit, and the full table follows.
pub const DRAFT_LUT_SIZE: usize = 41;

/// The table at a display color in [0, 1]: tetrahedral interpolation, exactly as the shader
/// does it (`src/viewer/gpuLook.ts`).
pub fn sample(lut: &[f32], n: usize, rgb: [f32; 3]) -> [f32; 3] {
    let scale = (n - 1) as f32;
    let mut i = [0usize; 3];
    let mut f = [0.0f32; 3];
    for c in 0..3 {
        let x = (rgb[c].clamp(0.0, 1.0)) * scale;
        let i0 = (x.floor() as usize).min(n - 2);
        i[c] = i0;
        f[c] = x - i0 as f32;
    }
    let at = |dr: usize, dg: usize, db: usize| -> [f32; 3] {
        let k = (((i[2] + db) * n + (i[1] + dg)) * n + (i[0] + dr)) * 3;
        [lut[k], lut[k + 1], lut[k + 2]]
    };
    let [fr, fg, fb] = f;
    // Four corners and their weights, by which tetrahedron of the cube the color is in.
    let (w, c): ([f32; 4], [[usize; 3]; 4]) = if fr >= fg {
        if fg >= fb {
            ([1.0 - fr, fr - fg, fg - fb, fb], [[0, 0, 0], [1, 0, 0], [1, 1, 0], [1, 1, 1]])
        } else if fr >= fb {
            ([1.0 - fr, fr - fb, fb - fg, fg], [[0, 0, 0], [1, 0, 0], [1, 0, 1], [1, 1, 1]])
        } else {
            ([1.0 - fb, fb - fr, fr - fg, fg], [[0, 0, 0], [0, 0, 1], [1, 0, 1], [1, 1, 1]])
        }
    } else if fb >= fg {
        ([1.0 - fb, fb - fg, fg - fr, fr], [[0, 0, 0], [0, 0, 1], [0, 1, 1], [1, 1, 1]])
    } else if fb >= fr {
        ([1.0 - fg, fg - fb, fb - fr, fr], [[0, 0, 0], [0, 1, 0], [0, 1, 1], [1, 1, 1]])
    } else {
        ([1.0 - fg, fg - fr, fr - fb, fb], [[0, 0, 0], [0, 1, 0], [1, 1, 0], [1, 1, 1]])
    };
    let mut out = [0.0f32; 3];
    for k in 0..4 {
        let v = at(c[k][0], c[k][1], c[k][2]);
        for ch in 0..3 {
            out[ch] += w[k] * v[ch];
        }
    }
    out
}

/// What the GPU shows for an 8-bit display pixel: the table, then strength, fit and encoding
/// as `TilePixel::finish`. Display values in [0, 1].
pub fn shade(tile: &TilePixel, lut: &[f32], n: usize, p: [u8; 3]) -> [f32; 3] {
    let rgb = p.map(|v| f32::from(v) / 255.0);
    let src = tile.source(rgb);
    tile.finish(src, sample(lut, n, rgb).map(crate::looks::srgb_decode))
}

/// Colors to check the GPU with: every corner and edge region of the cube, then a spread of
/// colors that fall between the table's nodes. RGBA, `PROBE_SIDE`² pixels.
pub const PROBE_SIDE: usize = 64;

pub fn probe() -> Vec<u8> {
    let mut out = Vec::with_capacity(PROBE_SIDE * PROBE_SIDE * 4);
    let mut state = 0x9e37_79b9u32;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    };
    for i in 0..PROBE_SIDE * PROBE_SIDE {
        let rgb = if i < 512 {
            // An 8×8×8 grid that includes black, white and the primaries.
            let s = |k: usize| (k * 255 / 7) as u8;
            [s(i % 8), s(i / 8 % 8), s(i / 64)]
        } else {
            let v = next();
            [v as u8, (v >> 8) as u8, (v >> 16) as u8]
        };
        out.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
    }
    out
}

/// CIELAB (D65) of an 8-bit display color.
fn lab(p: [u8; 3], display_p3: bool) -> [f64; 3] {
    let lin = p.map(|v| f64::from(crate::looks::srgb_decode(f32::from(v) / 255.0)));
    let lin = if display_p3 {
        let m = P3_TO_709;
        std::array::from_fn(|i| f64::from(m[i][0]) * lin[0] + f64::from(m[i][1]) * lin[1] + f64::from(m[i][2]) * lin[2])
    } else {
        lin
    };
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

/// CIEDE2000 color difference.
pub fn delta_e2000(a: [f64; 3], b: [f64; 3]) -> f64 {
    use std::f64::consts::PI;
    let [l1, a1, b1] = a;
    let [l2, a2, b2] = b;
    let c_bar = ((a1 * a1 + b1 * b1).sqrt() + (a2 * a2 + b2 * b2).sqrt()) / 2.0;
    let c7 = c_bar.powi(7);
    let g = 0.5 * (1.0 - (c7 / (c7 + 25f64.powi(7))).sqrt());
    let (a1p, a2p) = ((1.0 + g) * a1, (1.0 + g) * a2);
    let (c1p, c2p) = ((a1p * a1p + b1 * b1).sqrt(), (a2p * a2p + b2 * b2).sqrt());
    let hue = |b: f64, a: f64| if b == 0.0 && a == 0.0 { 0.0 } else { b.atan2(a).rem_euclid(2.0 * PI) };
    let (h1p, h2p) = (hue(b1, a1p), hue(b2, a2p));
    let dl = l2 - l1;
    let dc = c2p - c1p;
    let dh = if c1p * c2p == 0.0 {
        0.0
    } else {
        let d = h2p - h1p;
        if d > PI {
            d - 2.0 * PI
        } else if d < -PI {
            d + 2.0 * PI
        } else {
            d
        }
    };
    let dhh = 2.0 * (c1p * c2p).sqrt() * (dh / 2.0).sin();
    let l_bar = (l1 + l2) / 2.0;
    let c_bar_p = (c1p + c2p) / 2.0;
    let h_bar = if c1p * c2p == 0.0 {
        h1p + h2p
    } else if (h1p - h2p).abs() <= PI {
        (h1p + h2p) / 2.0
    } else if h1p + h2p < 2.0 * PI {
        (h1p + h2p + 2.0 * PI) / 2.0
    } else {
        (h1p + h2p - 2.0 * PI) / 2.0
    };
    let t = 1.0 - 0.17 * (h_bar - PI / 6.0).cos() + 0.24 * (2.0 * h_bar).cos() + 0.32 * (3.0 * h_bar + PI / 30.0).cos()
        - 0.20 * (4.0 * h_bar - 63.0 * PI / 180.0).cos();
    let d_theta = 30.0 * (-(((h_bar.to_degrees() - 275.0) / 25.0).powi(2))).exp();
    let c7p = c_bar_p.powi(7);
    let rc = 2.0 * (c7p / (c7p + 25f64.powi(7))).sqrt();
    let sl = 1.0 + 0.015 * (l_bar - 50.0).powi(2) / (20.0 + (l_bar - 50.0).powi(2)).sqrt();
    let sc = 1.0 + 0.045 * c_bar_p;
    let sh = 1.0 + 0.015 * c_bar_p * t;
    let rt = -(2.0 * d_theta.to_radians()).sin() * rc;
    ((dl / sl).powi(2) + (dc / sc).powi(2) + (dhh / sh).powi(2) + rt * (dc / sc) * (dhh / sh)).sqrt()
}

/// How far a GPU rendering of `input` is from the CPU's: ΔE2000 per pixel, as (p99, max).
/// `gpu` and `input` are RGBA, the same size.
#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct Agreement {
    pub p99: f64,
    pub max: f64,
}

pub fn agreement(look: &LookSettings, display_p3: bool, color: bool, input: &[u8], gpu: &[u8]) -> Agreement {
    let tile = TilePixel::new(look, display_p3, color);
    let to8 = |v: f32| (v * 255.0).round().clamp(0.0, 255.0) as u8;
    let mut d: Vec<f64> = input
        .chunks_exact(4)
        .zip(gpu.chunks_exact(4))
        .map(|(i, g)| {
            let cpu = if tile.strength == 0.0 { [i[0], i[1], i[2]] } else { tile.shade([i[0], i[1], i[2]]).map(to8) };
            delta_e2000(lab(cpu, display_p3), lab([g[0], g[1], g[2]], display_p3))
        })
        .collect();
    d.sort_by(f64::total_cmp);
    if d.is_empty() {
        return Agreement { p99: 0.0, max: 0.0 };
    }
    let p99 = d[((d.len() - 1) as f64 * 0.99).round() as usize];
    Agreement { p99, max: d[d.len() - 1] }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::looks::{bake_lut, LookId, ALL};

    #[test]
    fn ciede2000_matches_published_pairs() {
        // Sharma, Wu & Dalal (2005), test data pairs 1, 7, 17 and 25.
        let cases = [
            ([50.0, 2.6772, -79.7751], [50.0, 0.0, -82.7485], 2.0425),
            ([50.0, 0.0, 0.0], [50.0, -1.0, 2.0], 2.3669),
            ([50.0, 2.5, 0.0], [73.0, 25.0, -18.0], 27.1492),
            ([60.2574, -34.0099, 36.2677], [60.4626, -34.1751, 39.4387], 1.2644),
        ];
        for (a, b, want) in cases {
            let got = delta_e2000(a, b);
            assert!((got - want).abs() < 1e-4, "{a:?} {b:?}: {got} ≠ {want}");
        }
    }

    #[test]
    fn the_baked_table_holds_the_grade_at_its_nodes() {
        let look = LookSettings { id: LookId::Momiji, strength: 100, recipe: None };
        let n = 5;
        let lut = bake_lut(&look, false, true, n);
        let tile = TilePixel::new(&look, false, true);
        // Node (r, g, b) = (1, 3, 2) of 5: display (0.25, 0.75, 0.5).
        let k = ((2 * n + 3) * n + 1) * 3;
        let want = tile.graded(tile.source([0.25, 0.75, 0.5])).map(crate::color::srgb_encode);
        for c in 0..3 {
            assert!((lut[k + c] - want[c]).abs() < 1e-6);
        }
        // And interpolation lands on a node exactly there.
        let got = sample(&lut, n, [0.25, 0.75, 0.5]);
        for c in 0..3 {
            assert!((got[c] - want[c]).abs() < 1e-6);
        }
    }

    /// The GPU preview of every look, at full strength and half, on sRGB and Display P3
    /// screens, color and gray: CIEDE2000 p99 against the CPU must stay within 1.0.
    #[test]
    fn the_gpu_preview_matches_the_cpu_within_delta_e_1() {
        let worst = worst_p99(LUT_SIZE, 1.0);
        eprintln!("{LUT_SIZE}³: worst ΔE2000 p99 {:.3}: {}", worst.0, worst.1);
    }

    /// The table shown while a slider moves must pass the same limit.
    #[test]
    fn the_draft_preview_matches_the_cpu_within_delta_e_1() {
        let worst = worst_p99(DRAFT_LUT_SIZE, 1.0);
        eprintln!("{DRAFT_LUT_SIZE}³: worst ΔE2000 p99 {:.3}: {}", worst.0, worst.1);
    }

    /// How long a table takes to bake (`--ignored`; 65³ took ~9 ms on the development PC).
    #[test]
    #[ignore]
    fn bake_time() {
        for size in [DRAFT_LUT_SIZE, LUT_SIZE] {
            let look = LookSettings { id: LookId::Sakura, strength: 100, recipe: None };
            let _ = bake_lut(&look, false, true, size);
            let t = std::time::Instant::now();
            for _ in 0..10 {
                std::hint::black_box(bake_lut(&look, false, true, size));
            }
            eprintln!("{size}³ bake: {:.1} ms", t.elapsed().as_secs_f64() * 100.0);
        }
    }

    fn worst_p99(size: usize, limit: f64) -> (f64, String) {
        let input = probe();
        // Plus a dense grid between the probe's colors.
        let mut all = input.clone();
        for r in (0..256).step_by(11) {
            for g in (0..256).step_by(13) {
                for b in (0..256).step_by(7) {
                    all.extend_from_slice(&[r as u8, g as u8, b as u8, 255]);
                }
            }
        }
        let mut worst = (0.0f64, String::new());
        for id in ALL.iter().copied().chain([LookId::Custom]) {
            for display_p3 in [false, true] {
                for color in [true, false] {
                    let lut = bake_lut(&LookSettings { id, strength: 100, recipe: None }, display_p3, color, size);
                    for strength in [100u8, 50] {
                        let look = LookSettings { id, strength, recipe: None };
                        let tile = TilePixel::new(&look, display_p3, color);
                        let gpu: Vec<u8> = all
                            .chunks_exact(4)
                            .flat_map(|p| {
                                let o = shade(&tile, &lut, size, [p[0], p[1], p[2]]);
                                let q = o.map(|v| (v * 255.0).round().clamp(0.0, 255.0) as u8);
                                [q[0], q[1], q[2], 255]
                            })
                            .collect();
                        let a = agreement(&look, display_p3, color, &all, &gpu);
                        assert!(
                            a.p99 <= limit,
                            "{id:?} {strength}% p3={display_p3} color={color}: ΔE2000 p99 {:.3} (max {:.3})",
                            a.p99,
                            a.max
                        );
                        if a.p99 > worst.0 {
                            worst =
                                (a.p99, format!("{id:?} {strength}% p3={display_p3} color={color} max {:.3}", a.max));
                        }
                    }
                }
            }
        }
        worst
    }

    #[test]
    fn agreement_catches_a_wrong_rendering() {
        let look = LookSettings { id: LookId::Sumie, strength: 100, recipe: None };
        let input = probe();
        // Showing the original instead of the look is far off.
        let a = agreement(&look, false, true, &input, &input);
        assert!(a.p99 > 1.0, "{a:?}");
    }
}
