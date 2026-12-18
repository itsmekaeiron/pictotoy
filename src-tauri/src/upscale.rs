//! Upscaling: Real-ESRGAN (ncnn-vulkan sidecar, BSD-3-Clause) on a Vulkan GPU, or Lanczos3 in
//! linear light anywhere.
//!
//! Both run tile by tile. The image is cut into `TILE` px tiles, each extended by `OVERLAP` px
//! of context on every side that has a neighbour. Each tile's result is cross-faded into its
//! neighbours over the overlap with weights that sum to exactly one, so there are no seams, and
//! the output is assembled band by band, so memory is bounded by one band plus the result.
//!
//! The sidecar reads 8-bit RGB, so each AI tile is corrected afterwards: the model's output,
//! reduced back to the source size, is compared with the source tile. The difference holds the
//! source's tonal precision (16-bit sources) plus whatever the model removed (noise, grain).
//! The small part is always added back; the rest is added back by `1 − denoise`, which makes
//! "denoise" a real strength control instead of an on/off switch.
//! Factors 2 and 3 run the 4× model, then reduce with Lanczos3 in linear light.

use std::{
    io::Read,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

use image::{DynamicImage, ImageBuffer, Rgba, Rgba32FImage};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::{
    codecs::{self, Decoded},
    error::{Error, Result},
};

/// Source pixels per tile side (before upscaling), and context added on each shared side.
const TILE: u32 = 256;
const OVERLAP: u32 = 16;

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum Model {
    /// realesrgan-x4plus: photographs.
    Photo,
    /// realesrgan-x4plus-anime: drawings, illustrations, anime.
    Illustration,
    /// No AI: Lanczos3 in linear light.
    Lanczos,
}

impl Model {
    pub fn is_ai(self) -> bool {
        self != Model::Lanczos
    }

    fn file(self) -> &'static str {
        match self {
            Model::Photo => "realesrgan-x4plus",
            Model::Illustration => "realesrgan-x4plus-anime",
            Model::Lanczos => "",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Model::Photo => "Real-ESRGAN (photo)",
            Model::Illustration => "Real-ESRGAN (illustration)",
            Model::Lanczos => "Lanczos3",
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct UpscaleSettings {
    /// 2, 3 or 4.
    pub factor: u8,
    pub model: Model,
    /// 0–100: how much of what the model removed (noise, grain) stays removed. AI only.
    pub denoise: u8,
}

impl UpscaleSettings {
    pub fn factor(&self) -> u32 {
        u32::from(self.factor.clamp(2, 4))
    }
}

// ---------------------------------------------------------------------------------------------
// The sidecar and the GPU.

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpscalerStatus {
    /// The sidecar and its models were found.
    pub installed: bool,
    /// AI upscaling can run: installed and a Vulkan GPU answered.
    pub available: bool,
    pub gpus: Vec<String>,
    /// Why AI upscaling is unavailable, for the UI.
    pub reason: Option<String>,
}

fn exe_name() -> &'static str {
    if cfg!(windows) { "realesrgan-ncnn-vulkan.exe" } else { "realesrgan-ncnn-vulkan" }
}

/// The folder holding the sidecar and `models/`: `PICTOTOY_UPSCALER`, else `upscaler/` next to
/// the executable (or in the macOS bundle's Resources). Parents are searched too, for test
/// binaries, which cargo runs from deep inside `target/`.
fn sidecar_dir() -> Option<PathBuf> {
    let has = |d: &Path| {
        d.join(exe_name()).is_file()
            && [Model::Photo, Model::Illustration]
                .iter()
                .all(|m| d.join("models").join(format!("{}.param", m.file())).is_file())
    };
    if let Some(dir) = std::env::var_os("PICTOTOY_UPSCALER").map(PathBuf::from) {
        return has(&dir).then_some(dir);
    }
    let exe = std::env::current_exe().ok()?;
    let here = exe.parent()?;
    std::iter::once(here.join("../Resources/upscaler"))
        .chain(here.ancestors().take(6).map(|d| d.join("upscaler")))
        .find(|d| has(d))
}

fn command(dir: &Path) -> Command {
    let mut cmd = Command::new(dir.join(exe_name()));
    cmd.current_dir(dir).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Collect a child's stderr on a thread, so its progress lines never fill the pipe and stall it.
fn drain_stderr(child: &mut Child) -> std::thread::JoinHandle<String> {
    let mut pipe = child.stderr.take();
    std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(pipe) = pipe.as_mut() {
            let mut buf = [0u8; 4096];
            while let Ok(n) = pipe.read(&mut buf) {
                if n == 0 {
                    break;
                }
                // Keep the head (device lines) and a tail (the error, if any).
                if text.len() < 64 << 10 {
                    text.push_str(&String::from_utf8_lossy(&buf[..n]));
                }
            }
        }
        text
    })
}

/// GPU names from the sidecar's start-up lines: `[0 NVIDIA GeForce RTX 4070]  queueC=…`.
fn gpu_names(log: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for line in log.lines() {
        let Some(rest) = line.strip_prefix('[') else { continue };
        let Some((head, tail)) = rest.split_once(']') else { continue };
        let Some((index, name)) = head.split_once(' ') else { continue };
        if index.parse::<u32>().is_ok() && tail.contains("queueC") && !names.iter().any(|n| n == name) {
            names.push(name.trim().to_string());
        }
    }
    names
}

/// A scratch folder that removes itself.
struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Result<Self> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("pictotoy-{prefix}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| Error::Upscale(format!("temporary folder: {e}")))?;
        Ok(Self(dir))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn probe() -> UpscalerStatus {
    let unavailable = |installed, reason: &str| UpscalerStatus {
        installed,
        available: false,
        gpus: Vec::new(),
        reason: Some(reason.to_string()),
    };
    let Some(dir) = sidecar_dir() else {
        return unavailable(false, "The AI upscaler isn't installed with this copy of Pictotoy.");
    };
    let run = || -> std::result::Result<(bool, String), String> {
        let tmp = TempDir::new("probe").map_err(|e| e.to_string())?;
        let (input, output) = (tmp.0.join("in.png"), tmp.0.join("out.png"));
        image::RgbImage::from_fn(16, 16, |x, y| image::Rgb([(x * 16) as u8, (y * 16) as u8, 128]))
            .save(&input)
            .map_err(|e| e.to_string())?;
        let mut child = command(&dir)
            .args(["-n", Model::Photo.file(), "-s", "4", "-f", "png", "-i"])
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .spawn()
            .map_err(|e| e.to_string())?;
        let log = drain_stderr(&mut child);
        let deadline = Instant::now() + Duration::from_secs(60);
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("the GPU didn't answer within a minute".into());
                }
            }
        };
        let log = log.join().unwrap_or_default();
        Ok((status.success() && output.is_file(), log))
    };
    match run() {
        Ok((true, log)) => UpscalerStatus { installed: true, available: true, gpus: gpu_names(&log), reason: None },
        Ok((false, log)) => {
            let reason = if gpu_names(&log).is_empty() {
                "No GPU with Vulkan support was found, so AI upscaling is off. Lanczos3 upscaling still works.".into()
            } else {
                format!("The GPU couldn't run the upscaler: {}", log.lines().last().unwrap_or("unknown error").trim())
            };
            unavailable(true, &reason)
        }
        Err(e) => unavailable(true, &format!("The AI upscaler couldn't start: {e}")),
    }
}

/// Whether AI upscaling can run here. The first call probes the GPU (a second or two); call it
/// early, off the UI thread.
pub fn status() -> &'static UpscalerStatus {
    static STATUS: OnceLock<UpscalerStatus> = OnceLock::new();
    STATUS.get_or_init(probe)
}

// ---------------------------------------------------------------------------------------------
// Pixels.

pub(crate) fn to_linear(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

pub(crate) fn from_linear(v: f32) -> f32 {
    let v = v.max(0.0);
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// Separable Lanczos3 that doesn't clamp: image's resize clamps f32 samples to [0, 1], which
/// would cut HDR values and the signed residuals used to correct AI tiles.
fn lanczos3(src: &Rgba32FImage, width: u32, height: u32) -> Rgba32FImage {
    fn weights(from: u32, to: u32) -> Vec<(usize, Vec<f32>)> {
        let scale = from as f64 / to as f64;
        let stretch = scale.max(1.0); // widen the kernel when shrinking, to filter
        let support = 3.0 * stretch;
        (0..to)
            .map(|i| {
                let center = (f64::from(i) + 0.5) * scale - 0.5;
                let lo = ((center - support).floor() as i64).max(0) as usize;
                let hi = ((center + support).ceil() as i64).min(i64::from(from) - 1) as usize;
                let sinc = |x: f64| {
                    if x.abs() < 1e-9 { 1.0 } else { (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x) }
                };
                let mut w: Vec<f64> = (lo..=hi)
                    .map(|j| {
                        let x = (j as f64 - center) / stretch;
                        if x.abs() < 3.0 { sinc(x) * sinc(x / 3.0) } else { 0.0 }
                    })
                    .collect();
                let sum: f64 = w.iter().sum();
                if sum.abs() > 1e-12 {
                    w.iter_mut().for_each(|v| *v /= sum);
                }
                (lo, w.into_iter().map(|v| v as f32).collect())
            })
            .collect()
    }
    let (sw, sh) = src.dimensions();
    let (xw, yw) = (weights(sw, width), weights(sh, height));
    // Horizontal, then vertical; rows in parallel.
    let mut mid = vec![0f32; width as usize * sh as usize * 4];
    let raw = src.as_raw();
    mid.par_chunks_mut(width as usize * 4).enumerate().for_each(|(y, row)| {
        let line = &raw[y * sw as usize * 4..(y + 1) * sw as usize * 4];
        for (x, (lo, w)) in xw.iter().enumerate() {
            let mut acc = [0f32; 4];
            for (k, wk) in w.iter().enumerate() {
                let p = &line[(lo + k) * 4..(lo + k) * 4 + 4];
                for c in 0..4 {
                    acc[c] += p[c] * wk;
                }
            }
            row[x * 4..x * 4 + 4].copy_from_slice(&acc);
        }
    });
    let mut out = vec![0f32; width as usize * height as usize * 4];
    let stride = width as usize * 4;
    out.par_chunks_mut(stride).enumerate().for_each(|(y, row)| {
        let (lo, w) = &yw[y];
        for (k, wk) in w.iter().enumerate() {
            let src_row = &mid[(lo + k) * stride..(lo + k + 1) * stride];
            for (o, s) in row.iter_mut().zip(src_row) {
                *o += s * wk;
            }
        }
    });
    Rgba32FImage::from_raw(width, height, out).expect("sized to fit")
}

/// Lanczos3 resize. With `gamma`, RGB is resized in linear light (premultiplied by alpha);
/// otherwise as is (float sources are already linear; residuals are signed differences).
fn resize(img: &Rgba32FImage, width: u32, height: u32, gamma: bool) -> Rgba32FImage {
    if img.dimensions() == (width, height) {
        return img.clone();
    }
    if !gamma {
        return lanczos3(img, width, height);
    }
    let mut lin = img.clone();
    for p in lin.pixels_mut() {
        let a = p[3].clamp(0.0, 1.0);
        for c in 0..3 {
            p[c] = to_linear(p[c].clamp(0.0, 1.0)) * a;
        }
    }
    let mut out = lanczos3(&lin, width, height);
    for p in out.pixels_mut() {
        let a = p[3].clamp(0.0, 1.0);
        for c in 0..3 {
            p[c] = if a > 0.0 { from_linear(p[c] / a) } else { 0.0 };
        }
        p[3] = a;
    }
    out
}

/// Where a tile sits: its core (the part it owns) and its extent (core plus overlap).
#[derive(Clone, Copy)]
struct Tile {
    core: [u32; 4], // x0, y0, x1, y1
    ext: [u32; 4],
}

fn tiles(width: u32, height: u32) -> Vec<Vec<Tile>> {
    let span = |n: u32| (0..n.div_ceil(TILE)).map(move |i| (i * TILE, ((i + 1) * TILE).min(n)));
    span(height)
        .map(|(y0, y1)| {
            span(width)
                .map(|(x0, x1)| Tile {
                    core: [x0, y0, x1, y1],
                    ext: [
                        x0.saturating_sub(OVERLAP),
                        y0.saturating_sub(OVERLAP),
                        (x1 + OVERLAP).min(width),
                        (y1 + OVERLAP).min(height),
                    ],
                })
                .collect()
        })
        .collect()
}

/// Cross-fade weight along one axis at source position `u` for a core `[c0, c1)` in `[0, n)`:
/// a ramp over `2 × OVERLAP` centred on each shared edge, so neighbours sum to one.
fn ramp(u: f32, c0: u32, c1: u32, n: u32) -> f32 {
    let o = OVERLAP as f32;
    let left = if c0 > 0 { ((u - (c0 as f32 - o)) / (2.0 * o)).clamp(0.0, 1.0) } else { 1.0 };
    let right = if c1 < n { (((c1 as f32 + o) - u) / (2.0 * o)).clamp(0.0, 1.0) } else { 1.0 };
    left.min(right)
}

fn crop(src: &Rgba32FImage, r: [u32; 4]) -> Rgba32FImage {
    image::imageops::crop_imm(src, r[0], r[1], r[2] - r[0], r[3] - r[1]).to_image()
}

/// The pixel container the result goes back into: the source's own precision.
enum Depth {
    U8,
    U16,
    F32,
}

/// Upscale `img` by `s.factor()`. `progress` gets 0…1 and may return an error to stop.
pub fn upscale(
    img: &DynamicImage,
    s: &UpscaleSettings,
    progress: &(dyn Fn(f32) -> Result<()> + Sync),
) -> Result<DynamicImage> {
    let f = s.factor();
    let (w, h) = (img.width(), img.height());
    let (ow, oh) = (w * f, h * f);
    codecs::check_size(crate::registry::FormatId::Png, ow, oh)?;
    let float = matches!(img, DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_));
    if float && s.model.is_ai() {
        return Err(Error::Upscale("AI upscaling needs standard-range pixels; use Lanczos3 for float images".into()));
    }
    let depth = if float {
        Depth::F32
    } else if matches!(img.color().bytes_per_pixel() / img.color().channel_count(), 2) {
        Depth::U16
    } else {
        Depth::U8
    };
    let alpha = img.color().has_alpha();
    let gray = !img.color().has_color();
    // image's own conversions clamp floats to [0, 1]; keep HDR values as they are.
    let src = match img {
        DynamicImage::ImageRgb32F(b) => Rgba32FImage::from_fn(w, h, |x, y| {
            let p = b.get_pixel(x, y);
            Rgba([p[0], p[1], p[2], 1.0])
        }),
        DynamicImage::ImageRgba32F(b) => b.clone(),
        _ => img.to_rgba32f(),
    };
    let grid = tiles(w, h);

    // AI: run the sidecar over every tile first; tile results are read back band by band.
    let ai = if s.model.is_ai() { Some(run_model(&src, &grid, s.model, progress)?) } else { None };
    let tile_out = |t: &Tile, index: usize| -> Result<Rgba32FImage> {
        let source = crop(&src, t.ext);
        let (ew, eh) = source.dimensions();
        let Some(dir) = &ai else {
            return Ok(resize(&source, ew * f, eh * f, !float));
        };
        let path = dir.0.join("out").join(format!("t{index:05}.png"));
        let model = image::open(&path).map_err(|e| Error::Upscale(format!("upscaler output: {e}")))?.to_rgb32f();
        if model.dimensions() != (ew * 4, eh * 4) {
            return Err(Error::Upscale("the upscaler returned a tile of the wrong size".into()));
        }
        let mut model = Rgba32FImage::from_fn(ew * 4, eh * 4, |x, y| {
            let p = model.get_pixel(x, y);
            Rgba([p[0], p[1], p[2], 1.0])
        });
        // What the model kept of the source, at the source's size, and what differs.
        let back = resize(&model, ew, eh, true);
        let keep = 1.0 - f32::from(s.denoise.min(100)) / 100.0;
        let q = 1.5 / 255.0; // the 8-bit round trip's own error, always restored
        let residual = Rgba32FImage::from_fn(ew, eh, |x, y| {
            let (a, b) = (source.get_pixel(x, y), back.get_pixel(x, y));
            let mut r = [0.0; 4];
            for c in 0..3 {
                let d = a[c] - b[c];
                let small = d.clamp(-q, q);
                r[c] = small + (d - small) * keep;
            }
            Rgba(r)
        });
        if f != 4 {
            model = resize(&model, ew * f, eh * f, true);
        }
        let residual = resize(&residual, ew * f, eh * f, false);
        let alpha = resize(&source, ew * f, eh * f, false);
        for (x, y, p) in model.enumerate_pixels_mut() {
            let r = residual.get_pixel(x, y);
            for c in 0..3 {
                p[c] = (p[c] + r[c]).clamp(0.0, 1.0);
            }
            p[3] = alpha.get_pixel(x, y)[3].clamp(0.0, 1.0);
        }
        Ok(model)
    };

    // Assemble band by band. `acc` holds output rows [acc_y0, acc_y0 + rows) still receiving
    // contributions; rows no later tile touches are converted into `out`.
    let channels = 4usize;
    let row_len = ow as usize * channels;
    let mut out: Vec<f32> = Vec::new();
    let mut out8: Vec<u8> = Vec::new();
    let mut out16: Vec<u16> = Vec::new();
    let mut acc: Vec<f32> = Vec::new();
    let mut acc_y0 = 0u32;
    let mut index_base = 0usize;
    let base = if ai.is_some() { 0.75 } else { 0.0 };
    for (r, row) in grid.iter().enumerate() {
        progress(base + (1.0 - base) * r as f32 / grid.len() as f32)?;
        let results: Vec<Result<Rgba32FImage>> =
            row.par_iter().enumerate().map(|(i, t)| tile_out(t, index_base + i)).collect();
        index_base += row.len();
        let band_end = row[0].ext[3] * f;
        let have = acc_y0 as usize + acc.len() / row_len;
        if (band_end as usize) > have {
            acc.resize(acc.len() + (band_end as usize - have) * row_len, 0.0);
        }
        for (t, result) in row.iter().zip(results) {
            let tile = result?;
            let [ex0, ey0, ..] = t.ext;
            for (ty, line) in tile.rows().enumerate() {
                let y = ey0 * f + ty as u32;
                let wy = ramp((y as f32 + 0.5) / f as f32, t.core[1], t.core[3], h);
                if wy <= 0.0 {
                    continue;
                }
                let dst = (y - acc_y0) as usize * row_len;
                for (tx, p) in line.enumerate() {
                    let x = ex0 * f + tx as u32;
                    let wgt = wy * ramp((x as f32 + 0.5) / f as f32, t.core[0], t.core[2], w);
                    if wgt <= 0.0 {
                        continue;
                    }
                    let at = dst + x as usize * channels;
                    for c in 0..channels {
                        acc[at + c] += p[c] * wgt;
                    }
                }
            }
        }
        // Rows above the next band's reach are final.
        let done_until = if r + 1 < grid.len() { grid[r + 1][0].ext[1] * f } else { band_end };
        let rows = (done_until - acc_y0) as usize;
        let finished: Vec<f32> = acc.drain(..rows * row_len).collect();
        acc_y0 = done_until;
        match depth {
            Depth::U8 => out8.extend(finished.iter().map(|&v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)),
            Depth::U16 => out16.extend(finished.iter().map(|&v| (v.clamp(0.0, 1.0) * 65535.0).round() as u16)),
            Depth::F32 => out.extend(finished),
        }
    }
    progress(1.0)?;

    let bad = || Error::Upscale("the upscaled image has the wrong size".into());
    let rgba = match depth {
        Depth::U8 => DynamicImage::ImageRgba8(ImageBuffer::from_raw(ow, oh, out8).ok_or_else(bad)?),
        Depth::U16 => DynamicImage::ImageRgba16(ImageBuffer::from_raw(ow, oh, out16).ok_or_else(bad)?),
        Depth::F32 => DynamicImage::ImageRgba32F(ImageBuffer::from_raw(ow, oh, out).ok_or_else(bad)?),
    };
    // Back to the source's layout.
    Ok(match (depth, gray, alpha) {
        (Depth::U8, true, false) => DynamicImage::ImageLuma8(rgba.to_luma8()),
        (Depth::U8, true, true) => DynamicImage::ImageLumaA8(rgba.to_luma_alpha8()),
        (Depth::U8, false, false) => DynamicImage::ImageRgb8(rgba.to_rgb8()),
        (Depth::U16, true, false) => DynamicImage::ImageLuma16(rgba.to_luma16()),
        (Depth::U16, true, true) => DynamicImage::ImageLumaA16(rgba.to_luma_alpha16()),
        (Depth::U16, false, false) => DynamicImage::ImageRgb16(rgba.to_rgb16()),
        (Depth::F32, _, false) => {
            let rgba = rgba.into_rgba32f();
            DynamicImage::ImageRgb32F(image::ImageBuffer::from_fn(ow, oh, |x, y| {
                let p = rgba.get_pixel(x, y);
                image::Rgb([p[0], p[1], p[2]])
            }))
        }
        _ => rgba,
    })
}

/// Write every tile (with its overlap) as 8-bit RGB, run the sidecar once over the folder, and
/// return the folder holding `out/tNNNNN.png`. One GPU job at a time, so tiles never compete
/// for video memory; the sidecar picks its own internal tile size from the memory it finds.
fn run_model(
    src: &Rgba32FImage,
    grid: &[Vec<Tile>],
    model: Model,
    progress: &(dyn Fn(f32) -> Result<()> + Sync),
) -> Result<TempDir> {
    let status = status();
    if !status.available {
        return Err(Error::Upscale(status.reason.clone().unwrap_or_else(|| "AI upscaling is unavailable".into())));
    }
    let dir = sidecar_dir().ok_or_else(|| Error::Upscale("the AI upscaler isn't installed".into()))?;
    let tmp = TempDir::new("upscale")?;
    let (input, output) = (tmp.0.join("in"), tmp.0.join("out"));
    for d in [&input, &output] {
        std::fs::create_dir_all(d).map_err(|e| Error::Upscale(format!("temporary folder: {e}")))?;
    }
    let all: Vec<Tile> = grid.iter().flatten().copied().collect();
    all.par_iter().enumerate().try_for_each(|(i, t)| -> Result<()> {
        let tile = crop(src, t.ext);
        let rgb = image::RgbImage::from_fn(tile.width(), tile.height(), |x, y| {
            let p = tile.get_pixel(x, y);
            image::Rgb([0, 1, 2].map(|c| (p[c].clamp(0.0, 1.0) * 255.0).round() as u8))
        });
        let file = std::fs::File::create(input.join(format!("t{i:05}.png")))
            .map_err(|e| Error::Upscale(format!("upscaler input: {e}")))?;
        let encoder = image::codecs::png::PngEncoder::new_with_quality(
            std::io::BufWriter::new(file),
            image::codecs::png::CompressionType::Fast,
            image::codecs::png::FilterType::NoFilter,
        );
        rgb.write_with_encoder(encoder).map_err(|e| Error::Upscale(format!("upscaler input: {e}")))
    })?;
    progress(0.02)?;

    static GPU: Mutex<()> = Mutex::new(());
    let _gpu = GPU.lock().unwrap_or_else(|e| e.into_inner());
    let mut child = command(&dir)
        .args(["-n", model.file(), "-s", "4", "-f", "png", "-t", "0", "-i"])
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .spawn()
        .map_err(|e| Error::Upscale(format!("the AI upscaler couldn't start: {e}")))?;
    let log = drain_stderr(&mut child);
    let total = all.len().max(1);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(e) => {
                let _ = child.kill();
                return Err(Error::Upscale(format!("the AI upscaler stopped: {e}")));
            }
        }
        let done = std::fs::read_dir(&output).map(|d| d.count()).unwrap_or(0);
        if let Err(e) = progress(0.02 + 0.73 * done as f32 / total as f32) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let log = log.join().unwrap_or_default();
    let missing = (0..all.len()).any(|i| !output.join(format!("t{i:05}.png")).is_file());
    if !status.success() || missing {
        let last = log.lines().rev().find(|l| !l.trim().ends_with('%')).unwrap_or("unknown error").trim();
        return Err(Error::Upscale(format!("the AI upscaler failed: {last}")));
    }
    Ok(tmp)
}

/// Upscale a decoded image in place, if `s` asks for it. Animations that the target keeps as
/// animations aren't upscaled (the planner says so).
pub fn apply(
    mut decoded: Decoded,
    s: Option<&UpscaleSettings>,
    keeps_animation: bool,
    progress: &(dyn Fn(f32) -> Result<()> + Sync),
) -> Result<Decoded> {
    let Some(s) = s else { return Ok(decoded) };
    if keeps_animation && !decoded.frames.is_empty() {
        return Ok(decoded);
    }
    decoded.image = upscale(&decoded.image, s, progress)?;
    decoded.frames.clear();
    decoded.info.width = decoded.image.width();
    decoded.info.height = decoded.image.height();
    decoded.info.frames = 1;
    decoded.info.animated = false;
    Ok(decoded)
}

// ---------------------------------------------------------------------------------------------
// Fitting within a size (downscaling only).

/// The size `w × h` takes when its long edge is held to `max_edge`, keeping the aspect ratio.
/// Never enlarges; never goes below one pixel.
pub fn fit_size(w: u32, h: u32, max_edge: u32) -> (u32, u32) {
    let long = w.max(h);
    if max_edge == 0 || long <= max_edge {
        return (w, h);
    }
    let k = f64::from(max_edge) / f64::from(long);
    let scale = |v: u32| if v == long { max_edge } else { ((f64::from(v) * k).round() as u32).max(1) };
    (scale(w), scale(h))
}

/// Shrink `img` so its long edge is at most `max_edge`, with Lanczos3 in linear light, keeping
/// the source's depth, layout and (for float images) every value.
pub fn fit(img: &DynamicImage, max_edge: u32) -> DynamicImage {
    let (w, h) = (img.width(), img.height());
    let (ow, oh) = fit_size(w, h, max_edge);
    if (ow, oh) == (w, h) {
        return img.clone();
    }
    let float = matches!(img, DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_));
    let src = match img {
        DynamicImage::ImageRgb32F(b) => Rgba32FImage::from_fn(w, h, |x, y| {
            let p = b.get_pixel(x, y);
            Rgba([p[0], p[1], p[2], 1.0])
        }),
        DynamicImage::ImageRgba32F(b) => b.clone(),
        _ => img.to_rgba32f(),
    };
    restore_depth(img, resize(&src, ow, oh, !float))
}

/// `rgba` (straight alpha; gamma-encoded unless `like` is float) in `like`'s depth and layout.
pub(crate) fn restore_depth(like: &DynamicImage, rgba: Rgba32FImage) -> DynamicImage {
    let float = matches!(like, DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_));
    let (ow, oh) = rgba.dimensions();
    let (gray, alpha) = (!like.color().has_color(), like.color().has_alpha());
    let sixteen = like.color().bytes_per_pixel() / like.color().channel_count() == 2;
    let rgba = DynamicImage::ImageRgba32F(rgba);
    match (float, sixteen, gray, alpha) {
        (true, _, _, true) => rgba,
        (true, _, _, false) => {
            let rgba = rgba.into_rgba32f();
            DynamicImage::ImageRgb32F(ImageBuffer::from_fn(ow, oh, |x, y| {
                let p = rgba.get_pixel(x, y);
                image::Rgb([p[0], p[1], p[2]])
            }))
        }
        (false, false, true, false) => DynamicImage::ImageLuma8(rgba.to_luma8()),
        (false, false, true, true) => DynamicImage::ImageLumaA8(rgba.to_luma_alpha8()),
        (false, false, false, false) => DynamicImage::ImageRgb8(rgba.to_rgb8()),
        (false, false, false, true) => DynamicImage::ImageRgba8(rgba.to_rgba8()),
        (false, true, true, false) => DynamicImage::ImageLuma16(rgba.to_luma16()),
        (false, true, true, true) => DynamicImage::ImageLumaA16(rgba.to_luma_alpha16()),
        (false, true, false, false) => DynamicImage::ImageRgb16(rgba.to_rgb16()),
        (false, true, false, true) => DynamicImage::ImageRgba16(rgba.to_rgba16()),
    }
}

/// Upscale (when `upscale` is set), then fit within `max_edge` (when set): the size the
/// conversion saves at. Animations kept as animations keep their size.
pub fn apply_all(
    decoded: Decoded,
    upscale: Option<&UpscaleSettings>,
    max_edge: Option<u32>,
    keeps_animation: bool,
    progress: &(dyn Fn(f32) -> Result<()> + Sync),
) -> Result<Decoded> {
    let mut decoded = apply(decoded, upscale, keeps_animation, progress)?;
    let Some(max) = max_edge else { return Ok(decoded) };
    if keeps_animation && !decoded.frames.is_empty() {
        return Ok(decoded);
    }
    if fit_size(decoded.info.width, decoded.info.height, max) == (decoded.info.width, decoded.info.height) {
        return Ok(decoded);
    }
    decoded.image = fit(&decoded.image, max);
    decoded.frames.clear();
    decoded.info.width = decoded.image.width();
    decoded.info.height = decoded.image.height();
    decoded.info.frames = 1;
    decoded.info.animated = false;
    Ok(decoded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossfade_weights_sum_to_one_everywhere() {
        for n in [5u32, 256, 257, 300, 700] {
            let spans: Vec<(u32, u32)> = (0..n.div_ceil(TILE)).map(|i| (i * TILE, ((i + 1) * TILE).min(n))).collect();
            for x in 0..n {
                let u = x as f32 + 0.5;
                let sum: f32 = spans.iter().map(|&(a, b)| ramp(u, a, b, n)).sum();
                assert!((sum - 1.0).abs() < 1e-5, "n={n} x={x}: {sum}");
            }
        }
    }

    /// Fitting shrinks to the long edge, never enlarges, and keeps depth, layout and HDR values.
    #[test]
    fn fit_shrinks_to_the_long_edge_keeping_depth() {
        assert_eq!(fit_size(4000, 3000, 2048), (2048, 1536));
        assert_eq!(fit_size(3000, 4000, 2048), (1536, 2048));
        assert_eq!(fit_size(800, 600, 2048), (800, 600));
        assert_eq!(fit_size(5000, 1, 100), (100, 1));
        let grad = image::ImageBuffer::from_fn(400, 300, |x, y| image::LumaA([(x * 163) as u16, (y * 200) as u16]));
        let out = fit(&DynamicImage::ImageLumaA16(grad), 200);
        assert_eq!((out.width(), out.height()), (200, 150));
        assert!(out.as_luma_alpha16().is_some(), "16-bit gray + alpha kept");
        let hdr = image::ImageBuffer::from_pixel(64, 32, image::Rgb([4.0f32, 0.5, 0.0]));
        let out = fit(&DynamicImage::ImageRgb32F(hdr), 16);
        let p = out.as_rgb32f().expect("float RGB kept").get_pixel(8, 4);
        assert!((p[0] - 4.0).abs() < 1e-3 && (p[1] - 0.5).abs() < 1e-3, "{p:?}");
        // A sharp black/white edge averages in linear light: 50% coverage → ~0.735 sRGB, not 0.5.
        let edge = image::ImageBuffer::from_fn(64, 2, |x, _| image::Rgb([if x % 2 == 0 { 255u8 } else { 0 }; 3]));
        let out = fit(&DynamicImage::ImageRgb8(edge), 32);
        let row: Vec<u32> = (4..28).map(|x| u32::from(out.as_rgb8().unwrap().get_pixel(x, 0)[0])).collect();
        let v = row.iter().sum::<u32>() / row.len() as u32;
        assert!((170..=200).contains(&v), "linear-light average expected, got {v}");
    }

    #[test]
    fn finds_gpu_names_in_the_sidecar_log() {
        let log = "[0 NVIDIA GeForce RTX 4070]  queueC=2[8]  queueG=0[16]\n[0 NVIDIA GeForce RTX 4070]  fp16-p/s/a=1/1/1\n[1 Intel(R) UHD Graphics]  queueC=1[1]\n0.00%\n";
        assert_eq!(gpu_names(log), ["NVIDIA GeForce RTX 4070", "Intel(R) UHD Graphics"]);
        assert!(gpu_names("vkCreateInstance failed -9\ninvalid gpu device").is_empty());
    }

    /// Lanczos upscaling through the tiled path: right size, no seams (a smooth gradient stays
    /// smooth across tile edges), the source's depth and layout kept, float values above 1 kept.
    #[test]
    fn lanczos_upscales_without_seams_at_every_depth() {
        let s = UpscaleSettings { factor: 3, model: Model::Lanczos, denoise: 0 };
        let none = |_: f32| Ok(());
        let (w, h) = (300u32, 270u32); // two tiles each way, the second narrow
        let grad = image::ImageBuffer::from_fn(w, h, |x, y| {
            image::Rgb([(x * 65535 / w) as u16, (y * 65535 / h) as u16, 30000u16])
        });
        let out = upscale(&DynamicImage::ImageRgb16(grad), &s, &none).unwrap();
        assert_eq!((out.width(), out.height()), (900, 810));
        let out = out.as_rgb16().expect("16-bit RGB kept");
        // Along a row crossing the tile edge at x = 256 (output 768), steps stay even.
        let row: Vec<i32> = (700..840).map(|x| i32::from(out.get_pixel(x, 400)[0])).collect();
        let steps: Vec<i32> = row.windows(2).map(|p| p[1] - p[0]).collect();
        let (lo, hi) = (*steps.iter().min().unwrap(), *steps.iter().max().unwrap());
        assert!(hi - lo <= 12, "uneven steps across the seam: {lo}..{hi}");

        let gray = DynamicImage::ImageLumaA8(image::ImageBuffer::from_pixel(20, 10, image::LumaA([90u8, 200])));
        let out = upscale(&gray, &UpscaleSettings { factor: 2, ..s }, &none).unwrap();
        assert!(matches!(out, DynamicImage::ImageLumaA8(_)));
        assert_eq!(out.as_luma_alpha8().unwrap().get_pixel(15, 7).0, [90, 200]);

        let hdr = DynamicImage::ImageRgb32F(image::ImageBuffer::from_pixel(8, 8, image::Rgb([4.0f32, 0.5, 0.25])));
        let out = upscale(&hdr, &UpscaleSettings { factor: 4, ..s }, &none).unwrap();
        let p = out.as_rgb32f().unwrap().get_pixel(10, 10);
        assert!((p[0] - 4.0).abs() < 1e-3, "{p:?}");
    }

    #[test]
    fn cancelling_stops_the_upscale() {
        let s = UpscaleSettings { factor: 2, model: Model::Lanczos, denoise: 0 };
        let img = DynamicImage::ImageRgb8(image::RgbImage::new(600, 600));
        let stop = |p: f32| if p > 0.3 { Err(Error::Cancelled) } else { Ok(()) };
        assert!(matches!(upscale(&img, &s, &stop), Err(Error::Cancelled)));
    }

    /// The real sidecar, when it's installed and a GPU answers (skipped otherwise).
    #[test]
    fn real_esrgan_upscales_with_detail_and_keeps_16_bit_tonality() {
        if !status().available {
            eprintln!("skipped: {:?}", status().reason);
            return;
        }
        let none = |_: f32| Ok(());
        // A soft 16-bit gradient with a sharp-edged square, 300×260: two tiles each way.
        let src = image::ImageBuffer::from_fn(300, 260, |x, y| {
            let base = (x * 40000 / 300 + y * 20000 / 260) as u16;
            let square = (100..180).contains(&x) && (90..170).contains(&y);
            image::Rgb([if square { 60000 } else { base }, base, 20000u16])
        });
        let img = DynamicImage::ImageRgb16(src.clone());
        for (factor, model) in [(4u8, Model::Photo), (2, Model::Illustration)] {
            let s = UpscaleSettings { factor, model, denoise: 100 };
            let out = upscale(&img, &s, &none).unwrap();
            let f = u32::from(factor);
            assert_eq!((out.width(), out.height()), (300 * f, 260 * f));
            let out = out.as_rgb16().expect("16-bit kept");
            // Downscaled back, it matches the source closely.
            let back = image::imageops::resize(out, 300, 260, image::imageops::FilterType::Triangle);
            let (mut se, mut n) = (0f64, 0f64);
            for (a, b) in back.pixels().zip(src.pixels()) {
                for c in 0..3 {
                    let d = (f64::from(a[c]) - f64::from(b[c])) / 65535.0;
                    se += d * d;
                    n += 1.0;
                }
            }
            let psnr = 10.0 * (1.0 / (se / n)).log10();
            assert!(psnr > 30.0, "{model:?} {factor}×: {psnr:.1} dB");
            // Tonal precision: the smooth gradient uses far more than 256 levels.
            let levels: std::collections::HashSet<u16> = (0..out.width()).map(|x| out.get_pixel(x, 20)[1]).collect();
            assert!(levels.len() > 300, "{model:?}: only {} levels", levels.len());
            // The square's edge stays sharp: a big jump within a few output pixels.
            let edge = 100 * f;
            let (a, b) = (out.get_pixel(edge - 2 * f, 130 * f)[0], out.get_pixel(edge + 2 * f, 130 * f)[0]);
            assert!(b > a + 20000, "{model:?}: soft edge {a} → {b}");
        }
    }
}
