//! Full-resolution image views for the canvas, served as tiles.
//!
//! A view is decoded once, converted with lcms2 from the image's own profile into the canvas's
//! color space (sRGB, or Display P3 where the webview supports it), and kept as a pyramid of
//! levels, each half the size of the one below, averaged in linear light. The webview asks for
//! 256 px tiles of whichever level matches the zoom, so a 100 MP image costs no more to pan than
//! a small one, and 100%+ zoom shows the actual pixels.
//!
//! The "result" view shows what a conversion with the given settings produces: the prepared
//! pixels for lossless targets (alpha flattened, depth reduced, nothing else changes), or the
//! encoded file decoded again for lossy ones, with its size and PSNR.
//!
//! A "look" view previews a seasonal look live: it shares the original's pyramid and grades
//! each tile as it's requested, so switching looks or dragging the strength costs only the tiles
//! on screen.

use std::{
    path::Path,
    sync::{Arc, Mutex, OnceLock},
    time::SystemTime,
};

use image::{DynamicImage, RgbaImage};
use lcms2::{DisallowCache, Flags, GlobalContext, Intent, PixelFormat, Profile, Transform};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::{
    codecs::{self, Decoded},
    color::{self, Cicp},
    error::{Error, Result},
    faces::Subject,
    looks::LookSettings,
    retouch::{self, RetouchSettings},
    pipeline::{self, ConvertSettings},
    registry::{self, FormatId},
};

pub const TILE: u32 = 256;
/// Views kept in memory at once (bytes). The two being compared are never evicted.
const BUDGET: usize = 1536 << 20;
/// Look views kept at once (see `insert_shared`).
const MAX_LOOK_VIEWS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DisplaySpace {
    Srgb,
    DisplayP3,
}

pub struct View {
    width: u32,
    height: u32,
    /// Level 0 is full size; each next level is half the previous. Shared by the views made
    /// from this one (looks, retouching).
    levels: Arc<Vec<RgbaImage>>,
    /// Pixels laid over `levels`, per level: a retouch preview changes only around faces.
    patches: Vec<Vec<Patch>>,
}

struct Patch {
    x: u32,
    y: u32,
    img: RgbaImage,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewInfo {
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub levels: u32,
    pub tile: u32,
    /// PQ/HLG content shown without tone mapping: highlights clip.
    pub hdr: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResultStats {
    /// The pixels went through the encoder and back (lossy targets).
    pub encoded: bool,
    pub bytes: Option<u64>,
    pub identical: bool,
    pub psnr: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResultView {
    pub view: ViewInfo,
    pub stats: ResultStats,
}

/// How a look view grades its tiles.
#[derive(Clone, Copy)]
struct TileGrade {
    look: LookSettings,
    display_p3: bool,
    color: bool,
}

struct Entry {
    id: u64,
    key: String,
    view: Arc<View>,
    info: ViewInfo,
    stats: Option<ResultStats>,
    bytes: usize,
    used: u64,
    grade: Option<TileGrade>,
    /// The view whose pyramid a look view shares; using it keeps that view too.
    base: Option<u64>,
}

#[derive(Default)]
pub struct Views {
    inner: Mutex<Inner>,
    /// Files being decoded: a second request for one (a prefetch, then the click) waits for the
    /// first instead of decoding again.
    opening: Mutex<std::collections::HashSet<String>>,
    opened: std::sync::Condvar,
    /// The newest retouch preview asked for: older ones still running give up.
    retouch_ticket: std::sync::atomic::AtomicU64,
}

#[derive(Default)]
struct Inner {
    next_id: u64,
    clock: u64,
    entries: Vec<Entry>,
}

impl Views {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn cached(&self, key: &str) -> Option<(ViewInfo, Option<ResultStats>)> {
        let mut inner = self.lock();
        inner.clock += 1;
        let clock = inner.clock;
        let entry = inner.entries.iter_mut().find(|e| e.key == key)?;
        entry.used = clock;
        Some((entry.info.clone(), entry.stats.clone()))
    }

    fn insert(&self, key: String, view: View, hdr: bool, stats: Option<ResultStats>) -> ViewInfo {
        let bytes = view.levels.iter().map(|l| l.as_raw().len()).sum();
        self.insert_shared(key, Arc::new(view), hdr, stats, None, None, bytes)
    }

    #[allow(clippy::too_many_arguments)]
    fn insert_shared(
        &self,
        key: String,
        view: Arc<View>,
        hdr: bool,
        stats: Option<ResultStats>,
        grade: Option<TileGrade>,
        base: Option<u64>,
        bytes: usize,
    ) -> ViewInfo {
        let mut inner = self.lock();
        inner.next_id += 1;
        inner.clock += 1;
        let info = ViewInfo {
            id: inner.next_id,
            width: view.width,
            height: view.height,
            levels: view.levels.len() as u32,
            tile: TILE,
            hdr,
        };
        let used = inner.clock;
        inner.entries.retain(|e| e.key != key);
        inner.entries.push(Entry { id: info.id, key, view, info: info.clone(), stats, bytes, used, grade, base });
        // Look views cost no memory of their own, but dragging a slider makes one per step:
        // keep only the most recent few.
        while inner.entries.iter().filter(|e| e.base.is_some()).count() > MAX_LOOK_VIEWS {
            let oldest = inner.entries.iter().enumerate().filter(|(_, e)| e.base.is_some()).min_by_key(|(_, e)| e.used).map(|(i, _)| i).unwrap();
            inner.entries.remove(oldest);
        }
        // Evict least recently used, but keep the two most recent (a compare pair).
        while inner.entries.iter().map(|e| e.bytes).sum::<usize>() > BUDGET && inner.entries.len() > 2 {
            let oldest = inner.entries.iter().enumerate().min_by_key(|(_, e)| e.used).map(|(i, _)| i).unwrap();
            inner.entries.remove(oldest);
            // Look views go with the view they share.
            let ids: Vec<u64> = inner.entries.iter().map(|e| e.id).collect();
            inner.entries.retain(|e| e.base.is_none_or(|b| ids.contains(&b)));
        }
        info
    }

    /// Raw RGBA tile, prefixed by its width and height (u32 little-endian each).
    pub fn tile(&self, id: u64, level: u32, tx: u32, ty: u32) -> Result<Vec<u8>> {
        let (view, grade) = {
            let mut inner = self.lock();
            inner.clock += 1;
            let clock = inner.clock;
            let entry = inner.entries.iter_mut().find(|e| e.id == id).ok_or(Error::ViewExpired)?;
            entry.used = clock;
            let (view, grade, base) = (entry.view.clone(), entry.grade, entry.base);
            if let Some(base) = inner.entries.iter_mut().find(|e| Some(e.id) == base) {
                base.used = clock;
            }
            (view, grade)
        };
        let img = view.levels.get(level as usize).ok_or(Error::ViewExpired)?;
        let (x0, y0) = (tx * TILE, ty * TILE);
        if x0 >= img.width() || y0 >= img.height() {
            return Ok(vec![0; 8]);
        }
        let (w, h) = (TILE.min(img.width() - x0), TILE.min(img.height() - y0));
        let mut out = Vec::with_capacity(8 + (w * h * 4) as usize);
        out.extend_from_slice(&w.to_le_bytes());
        out.extend_from_slice(&h.to_le_bytes());
        let stride = img.width() as usize * 4;
        let raw = img.as_raw();
        for y in y0..y0 + h {
            let start = y as usize * stride + x0 as usize * 4;
            out.extend_from_slice(&raw[start..start + w as usize * 4]);
        }
        for p in view.patches.get(level as usize).into_iter().flatten() {
            let (px1, py1) = (p.x + p.img.width(), p.y + p.img.height());
            let (ix0, iy0, ix1, iy1) = (x0.max(p.x), y0.max(p.y), (x0 + w).min(px1), (y0 + h).min(py1));
            if ix0 >= ix1 || iy0 >= iy1 {
                continue;
            }
            let pstride = p.img.width() as usize * 4;
            let len = (ix1 - ix0) as usize * 4;
            for y in iy0..iy1 {
                let src = (y - p.y) as usize * pstride + (ix0 - p.x) as usize * 4;
                let dst = 8 + (y - y0) as usize * w as usize * 4 + (ix0 - x0) as usize * 4;
                out[dst..dst + len].copy_from_slice(&p.img.as_raw()[src..src + len]);
            }
        }
        if let Some(g) = grade {
            crate::looks::grade_tile(&mut out[8..], w, &g.look, g.display_p3, g.color);
        }
        Ok(out)
    }

    /// A view of the file at `path` as it is.
    pub fn open(&self, path: &Path, space: DisplaySpace) -> Result<ViewInfo> {
        let key = format!("file|{}|{:?}|{space:?}", path.display(), modified(path));
        {
            let mut opening = self.opening.lock().unwrap_or_else(|e| e.into_inner());
            while opening.contains(&key) {
                opening = self.opened.wait(opening).unwrap_or_else(|e| e.into_inner());
            }
            if let Some((info, _)) = self.cached(&key) {
                return Ok(info);
            }
            opening.insert(key.clone());
        }
        // Done opening, however it ends (a decoder panic included).
        struct Opening<'a>(&'a Views, &'a str);
        impl Drop for Opening<'_> {
            fn drop(&mut self) {
                self.0.opening.lock().unwrap_or_else(|e| e.into_inner()).remove(self.1);
                self.0.opened.notify_all();
            }
        }
        let _opening = Opening(self, &key);
        let opened = codecs::open_shared(path)?;
        let decoded = &opened.decoded;
        let hdr = is_hdr(decoded);
        let view = build(&decoded.image, decoded.meta.icc.as_deref(), decoded.info.cicp, space);
        Ok(self.insert(key.clone(), view, hdr, None))
    }

    /// A live preview of `look` on an open view (`base`): its tiles are graded as they're
    /// requested. `color` is false for gray sources, which only get the tonal part. HDR views
    /// aren't graded, matching the conversion.
    pub fn open_look(&self, base: u64, look: LookSettings, color: bool, space: DisplaySpace) -> Result<ViewInfo> {
        let key = format!("look|{base}|{look:?}|{color}|{space:?}");
        if let Some((info, _)) = self.cached(&key) {
            return Ok(info);
        }
        let (view, hdr) = {
            let inner = self.lock();
            let entry = inner.entries.iter().find(|e| e.id == base && e.grade.is_none()).ok_or(Error::ViewExpired)?;
            (entry.view.clone(), entry.info.hdr)
        };
        let grade = (!hdr && look.strength > 0).then_some(TileGrade { look, display_p3: space == DisplaySpace::DisplayP3, color });
        Ok(self.insert_shared(key, view, hdr, None, grade, Some(base), 0))
    }

    /// A preview of skin retouching on an open view (`base`): its pixels, with the skin of
    /// `subjects` retouched. Quick (`full` false): retouched at the finest level where faces
    /// are at most ~360 px wide, and every coarser level from that; finer levels show the
    /// original until a full preview replaces this one. HDR views are returned as they are.
    ///
    /// `ticket` orders previews: one whose ticket is older than the newest asked for is
    /// cancelled (`Error::Cancelled`), before it starts or between faces.
    #[allow(clippy::too_many_arguments)]
    pub fn open_retouch(
        &self,
        base: u64,
        s: &RetouchSettings,
        subjects: &[Subject],
        color: bool,
        full: bool,
        space: DisplaySpace,
        ticket: Option<u64>,
    ) -> Result<ViewInfo> {
        use std::sync::atomic::Ordering;
        let stale = || ticket.is_some_and(|t| self.retouch_ticket.load(Ordering::Relaxed) > t);
        if let Some(t) = ticket {
            self.retouch_ticket.fetch_max(t, Ordering::Relaxed);
        }
        if stale() {
            return Err(Error::Cancelled);
        }
        let key = format!("retouch|{base}|{s:?}|{}|{color}|{full}|{space:?}", serde_json::to_string(subjects).unwrap_or_default());
        if let Some((info, _)) = self.cached(&key) {
            return Ok(info);
        }
        let (view, info) = {
            let inner = self.lock();
            let entry = inner.entries.iter().find(|e| e.id == base && e.base.is_none()).ok_or(Error::ViewExpired)?;
            (entry.view.clone(), entry.info.clone())
        };
        if info.hdr || s.is_neutral() || subjects.is_empty() {
            return Ok(info);
        }
        let last = view.levels.len() - 1;
        let widest = subjects.iter().map(|f| f.width).fold(0.0f32, f32::max);
        let first = if full { 0 } else { (0..=last).find(|&k| widest / (1u32 << k) as f32 <= 360.0).unwrap_or(last) };
        let k = 1u32 << first;
        let scaled: Vec<Subject> = subjects
            .iter()
            .map(|f| {
                let d = k as f32;
                Subject {
                    x: f.x / d,
                    y: f.y / d,
                    width: f.width / d,
                    height: f.height / d,
                    landmarks: f.landmarks.map(|l| l.map(|[x, y]| [x / d, y / d])),
                    score: f.score,
                }
            })
            .collect();
        // Align patches so they halve cleanly into the coarser levels.
        let align = 1u32 << (last - first).min(6);
        let display_p3 = space == DisplaySpace::DisplayP3;
        let mut level: Vec<Patch> = retouch::display_patches_unless(&view.levels[first], display_p3, color, s, &scaled, align, &stale)
            .ok_or(Error::Cancelled)?
            .into_iter()
            .map(|(x, y, img)| Patch { x, y, img })
            .collect();
        let mut patches: Vec<Vec<Patch>> = (0..first).map(|_| Vec::new()).collect();
        for _ in first..=last {
            let next = level.iter().map(|p| Patch { x: p.x / 2, y: p.y / 2, img: half(&p.img) }).collect();
            patches.push(std::mem::replace(&mut level, next));
        }
        let bytes = patches.iter().flatten().map(|p| p.img.as_raw().len()).sum();
        let view = View { width: view.width, height: view.height, levels: view.levels.clone(), patches };
        Ok(self.insert_shared(key, Arc::new(view), false, None, None, Some(base), bytes))
    }

    /// A view of what converting `path` with `settings` would produce, retouching `subjects`
    /// (`None`: every face found).
    pub fn open_result(&self, path: &Path, settings: &ConvertSettings, subjects: Option<&[Subject]>, space: DisplaySpace) -> Result<ResultView> {
        let key = format!(
            "result|{}|{:?}|{}|{}|{space:?}",
            path.display(),
            modified(path),
            serde_json::to_string(settings).unwrap_or_default(),
            serde_json::to_string(&subjects).unwrap_or_default()
        );
        if let Some((view, Some(stats))) = self.cached(&key) {
            return Ok(ResultView { view, stats });
        }
        let opened = codecs::open_shared(path)?;
        let decoded = upscaled(path, &opened.decoded, settings, subjects)?;
        let (view, stats) = result(&decoded, settings, space)?;
        let view = self.insert(key, view, is_hdr(&decoded), Some(stats.clone()));
        Ok(ResultView { view, stats })
    }
}

/// The source as the conversion will see it: with the look applied and upscaled when the
/// settings say so. The last result is kept, so changing only the format or quality doesn't
/// grade or upscale again.
fn upscaled(path: &Path, decoded: &Decoded, s: &ConvertSettings, subjects: Option<&[Subject]>) -> Result<Decoded> {
    type Last = Option<(String, Arc<Decoded>)>;
    static LAST: Mutex<Last> = Mutex::new(None);
    let look = s.look.filter(|l| l.strength > 0);
    let retouch = s.retouch.filter(|r| !r.is_neutral());
    let frame = s.frame.filter(|f| !f.is_identity());
    if retouch.is_none() && look.is_none() && s.upscale.is_none() && s.max_edge.is_none() && frame.is_none() {
        return Ok(decoded.clone());
    }
    let keeps_animation = registry::spec(s.format).animation;
    let key = format!(
        "{}|{:?}|{retouch:?}|{}|{:?}|{:?}|{:?}|{:?}|{keeps_animation}",
        path.display(),
        modified(path),
        serde_json::to_string(&subjects).unwrap_or_default(),
        frame,
        look,
        s.upscale,
        s.max_edge
    );
    if let Some((k, d)) = LAST.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        if *k == key {
            return Ok(Decoded::clone(d));
        }
    }
    let decoded = match subjects {
        // Faces the user picked; otherwise the ones detection finds (cached per file).
        Some(_) => pipeline::retouched(decoded.clone(), s, subjects, &|| Ok(()))?,
        None if retouch.is_some() => pipeline::retouched(decoded.clone(), s, Some(&crate::faces::detect_file(path)?), &|| Ok(()))?,
        None => decoded.clone(),
    };
    let decoded = pipeline::framed(decoded, s, &|| crate::faces::detect_file(path))?;
    let decoded = match look {
        Some(look) => crate::looks::apply(decoded, &look)?,
        None => decoded,
    };
    let up = crate::upscale::apply_all(decoded, s.upscale.as_ref(), s.max_edge, keeps_animation, &|_| Ok(()))?;
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some((key, Arc::new(up.clone())));
    Ok(up)
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(codecs::split_page(path).0).and_then(|m| m.modified()).ok()
}

fn is_hdr(decoded: &Decoded) -> bool {
    decoded.info.cicp.is_some_and(|c| c.hdr_transfer().is_some())
}

fn result(decoded: &Decoded, s: &ConvertSettings, space: DisplaySpace) -> Result<(View, ResultStats)> {
    let target = registry::spec(s.format);
    if !registry::availability(s.format).write {
        return Err(Error::WriteUnsupported(s.format));
    }
    let lossless = target.lossless && (s.lossless || !target.lossy);
    // Palette and icon formats change pixels even though nothing is "lossy": encode those.
    let exact = lossless && !target.palette && !matches!(s.format, FormatId::Ico | FormatId::Icns);
    if exact {
        // Lossless encoders reproduce the prepared pixels exactly (the round-trip tests prove
        // it), so there is no need to spend seconds encoding just to look at them.
        let prepared = pipeline::prepare_pixels(decoded, s)?;
        let meta = pipeline::prepare_metadata(decoded, &prepared, s)?;
        let bits = pipeline::output_bit_depth(&decoded.info, s.format).min(16);
        let (identical, psnr) = pipeline::compare(&decoded.image, &prepared, bits);
        let (icc, cicp) = pipeline::prepared_color(decoded, &meta, s);
        let view = build(&prepared, icc.as_deref(), cicp, space);
        return Ok((view, ResultStats { encoded: false, bytes: None, identical, psnr }));
    }
    let encoded = pipeline::encode(decoded, s)?;
    let out = pipeline::decode_output(&encoded.bytes, s.format)?;
    let bits = pipeline::output_bit_depth(&decoded.info, s.format).min(16);
    let expected = pipeline::expected_output(&encoded.prepared, s.format);
    let (identical, psnr) = pipeline::compare(&expected, &out.image, bits);
    let view = build(&out.image, out.meta.icc.as_deref(), out.info.cicp, space);
    Ok((view, ResultStats { encoded: true, bytes: Some(encoded.bytes.len() as u64), identical, psnr }))
}

fn build(img: &DynamicImage, icc: Option<&[u8]>, cicp: Option<Cicp>, space: DisplaySpace) -> View {
    let base = to_display(img, icc, cicp, space);
    let (width, height) = base.dimensions();
    let mut levels = vec![base];
    while levels.last().is_some_and(|l| l.width() > TILE || l.height() > TILE) {
        let next = half(levels.last().unwrap());
        levels.push(next);
    }
    View { width, height, levels: Arc::new(levels), patches: Vec::new() }
}

fn display_p3_icc() -> &'static [u8] {
    static P3: OnceLock<Vec<u8>> = OnceLock::new();
    P3.get_or_init(|| {
        color::icc_from_cicp(Cicp { primaries: 12, transfer: 13, matrix: 0, full_range: true })
            .ok()
            .flatten()
            .expect("Display P3 profile")
    })
}

/// Convert to 8-bit RGBA in the display space. A profile lcms2 can't read falls back to sRGB
/// rather than failing the view; conversion itself already reported it.
pub fn to_display(img: &DynamicImage, icc: Option<&[u8]>, cicp: Option<Cicp>, space: DisplaySpace) -> RgbaImage {
    let source_icc = match icc {
        Some(icc) if color::icc_color_space(icc) == Some(*b"GRAY") => color::gray_icc_to_rgb(icc).ok(),
        Some(icc) => Some(icc.to_vec()),
        None => cicp.and_then(|c| color::icc_from_cicp(c).ok().flatten()),
    };
    if source_icc.is_none() && space == DisplaySpace::Srgb {
        return img.to_rgba8();
    }
    let src = source_icc.and_then(|b| Profile::new_icc(&b).ok()).unwrap_or_else(Profile::new_srgb);
    let dst = match space {
        DisplaySpace::Srgb => Profile::new_srgb(),
        DisplaySpace::DisplayP3 => Profile::new_icc(display_p3_icc()).expect("Display P3 profile"),
    };
    // NO_CACHE makes the transform Sync, so rows convert in parallel.
    let Ok(transform) = Transform::<[u16; 4], [u8; 4], GlobalContext, DisallowCache>::new_flags_context(
        GlobalContext::new(),
        &src,
        PixelFormat::RGBA_16,
        &dst,
        PixelFormat::RGBA_8,
        Intent::Perceptual,
        Flags::NO_CACHE | Flags::COPY_ALPHA,
    ) else {
        return img.to_rgba8();
    };
    let input = img.to_rgba16();
    let mut out = RgbaImage::new(img.width(), img.height());
    let row = img.width() as usize;
    let (src_px, _) = input.as_raw().as_chunks::<4>();
    let (dst_px, _) = out.as_mut().as_chunks_mut::<4>();
    dst_px
        .par_chunks_mut(row * 16)
        .zip(src_px.par_chunks(row * 16))
        .for_each(|(dst, src)| transform.transform_pixels(src, dst));
    out
}

/// sRGB and Display P3 share the sRGB transfer curve, so one pair of tables serves both.
fn to_linear() -> &'static [f32; 256] {
    static LUT: OnceLock<[f32; 256]> = OnceLock::new();
    LUT.get_or_init(|| {
        std::array::from_fn(|i| {
            let v = i as f32 / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        })
    })
}

fn from_linear() -> &'static [u8; 4096] {
    static LUT: OnceLock<[u8; 4096]> = OnceLock::new();
    LUT.get_or_init(|| {
        std::array::from_fn(|i| {
            let v = i as f32 / 4095.0;
            let s = if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
            (s * 255.0).round().clamp(0.0, 255.0) as u8
        })
    })
}

/// Halve both dimensions, averaging 2×2 blocks in linear light, weighted by alpha so transparent
/// pixels don't darken edges.
fn half(src: &RgbaImage) -> RgbaImage {
    let (w, h) = src.dimensions();
    let (nw, nh) = (w.div_ceil(2), h.div_ceil(2));
    let (lin, enc) = (to_linear(), from_linear());
    let mut out = RgbaImage::new(nw, nh);
    out.as_mut().par_chunks_mut(nw as usize * 4).enumerate().for_each(|(y, row)| {
        let y = y as u32;
        let ys = [(2 * y).min(h - 1), (2 * y + 1).min(h - 1)];
        for x in 0..nw {
            let xs = [(2 * x).min(w - 1), (2 * x + 1).min(w - 1)];
            let mut acc = [0f32; 3];
            let mut alpha = 0f32;
            for &sy in &ys {
                for &sx in &xs {
                    let p = src.get_pixel(sx, sy).0;
                    let a = p[3] as f32;
                    alpha += a;
                    for c in 0..3 {
                        acc[c] += lin[p[c] as usize] * a;
                    }
                }
            }
            let o = &mut row[x as usize * 4..x as usize * 4 + 4];
            if alpha > 0.0 {
                for c in 0..3 {
                    o[c] = enc[((acc[c] / alpha) * 4095.0).round().clamp(0.0, 4095.0) as usize];
                }
            }
            o[3] = (alpha / 4.0).round() as u8;
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pyramid_halves_down_to_one_tile_and_averages_in_linear_light() {
        // Alternating black and white columns: averaging gamma-encoded values would give 128;
        // linear-light averaging gives the sRGB encoding of 0.5, which is 188.
        let img = RgbaImage::from_fn(600, 300, |x, _| {
            let v = if x % 2 == 0 { 0 } else { 255 };
            image::Rgba([v, v, v, 255])
        });
        let view = build(&DynamicImage::ImageRgba8(img), None, None, DisplaySpace::Srgb);
        let dims: Vec<_> = view.levels.iter().map(|l| l.dimensions()).collect();
        assert_eq!(dims, vec![(600, 300), (300, 150), (150, 75)]);
        let p = view.levels[1].get_pixel(10, 10).0;
        assert!((187..=189).contains(&p[0]) && p[3] == 255, "{p:?}");
    }

    #[test]
    fn transparent_pixels_do_not_darken_the_average() {
        let img =
            RgbaImage::from_fn(
                2,
                2,
                |x, _| {
                    if x == 0 { image::Rgba([255, 0, 0, 255]) } else { image::Rgba([0, 0, 0, 0]) }
                },
            );
        let p = half(&img).get_pixel(0, 0).0;
        assert_eq!(p, [255, 0, 0, 128]);
    }

    #[test]
    fn wide_gamut_red_maps_outside_srgb_but_inside_p3() {
        // Pure Display P3 red: clipped to sRGB red in an sRGB canvas, kept as P3 red in a P3 one.
        let img = DynamicImage::ImageRgba8(RgbaImage::from_pixel(1, 1, image::Rgba([255, 0, 0, 255])));
        let p3 = color::test_p3_icc();
        let in_p3 = to_display(&img, Some(&p3), None, DisplaySpace::DisplayP3).get_pixel(0, 0).0;
        assert!(in_p3[0] >= 254 && in_p3[1] <= 1 && in_p3[2] <= 1, "{in_p3:?}");
        let in_srgb = to_display(&img, Some(&p3), None, DisplaySpace::Srgb).get_pixel(0, 0).0;
        assert_eq!(in_srgb[0], 255);
        // sRGB red shown in a P3 canvas is a less saturated P3 red.
        let srgb_red = to_display(&img, None, None, DisplaySpace::DisplayP3).get_pixel(0, 0).0;
        assert!(srgb_red[0] < 250 && srgb_red[1] > 20, "{srgb_red:?}");
    }

    #[test]
    fn tiles_cover_the_level_and_report_their_size() {
        let views = Views::default();
        let img = RgbaImage::from_fn(300, 260, |x, y| image::Rgba([x as u8, y as u8, 0, 255]));
        let view = build(&DynamicImage::ImageRgba8(img), None, None, DisplaySpace::Srgb);
        let info = views.insert("k".into(), view, false, None);
        let tile = views.tile(info.id, 0, 1, 1).unwrap();
        let (w, h) =
            (u32::from_le_bytes(tile[0..4].try_into().unwrap()), u32::from_le_bytes(tile[4..8].try_into().unwrap()));
        assert_eq!((w, h), (300 - 256, 260 - 256));
        assert_eq!(&tile[8..12], &[0, 0, 0, 255]); // pixel (256, 256): x and y wrap to 0 as u8
        assert!(matches!(views.tile(999, 0, 0, 0), Err(Error::ViewExpired)));
    }

    #[test]
    fn opening_a_file_twice_at_once_decodes_it_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p.png");
        RgbaImage::from_fn(900, 700, |x, y| image::Rgba([x as u8, y as u8, 7, 255])).save(&path).unwrap();
        let views = Views::default();
        // A prefetch and the click that selects the photo, at the same time.
        let ids: Vec<u64> = std::thread::scope(|s| {
            let a = s.spawn(|| views.open(&path, DisplaySpace::Srgb).unwrap().id);
            let b = s.spawn(|| views.open(&path, DisplaySpace::Srgb).unwrap().id);
            vec![a.join().unwrap(), b.join().unwrap()]
        });
        assert_eq!(ids[0], ids[1]);
        assert_eq!(views.lock().entries.len(), 1);
        // A file that can't be opened doesn't block the next attempt.
        let missing = dir.path().join("missing.png");
        assert!(views.open(&missing, DisplaySpace::Srgb).is_err());
        assert!(views.open(&missing, DisplaySpace::Srgb).is_err());
    }

    #[test]
    fn lossy_result_reports_size_and_psnr_lossless_result_is_exact() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p.png");
        let img =
            RgbaImage::from_fn(200, 150, |x, y| image::Rgba([(x * 255 / 200) as u8, (y * 255 / 150) as u8, 90, 255]));
        DynamicImage::ImageRgba8(img).to_rgb8().save(&path).unwrap();
        let views = Views::default();
        let mut s = ConvertSettings {
            format: FormatId::Jpeg,
            lossless: false,
            quality: 90,
            keep_metadata: true,
            strip_gps: true,
            background: [255, 255, 255],
            verify: false,
            retouch: None,
            look: None,
            upscale: None,
            max_edge: None,
            frame: None,
            variants: Vec::new(),
        };
        let lossy = views.open_result(&path, &s, None, DisplaySpace::Srgb).unwrap();
        assert!(lossy.stats.encoded && lossy.stats.bytes.unwrap() > 0 && lossy.stats.psnr.unwrap() > 35.0);
        s.format = FormatId::Png;
        s.lossless = true;
        let exact = views.open_result(&path, &s, None, DisplaySpace::Srgb).unwrap();
        assert!(!exact.stats.encoded && exact.stats.identical);
        assert_eq!((exact.view.width, exact.view.height), (200, 150));
        // Cached: same id the second time.
        assert_eq!(views.open_result(&path, &s, None, DisplaySpace::Srgb).unwrap().view.id, exact.view.id);
    }

    #[test]
    fn look_views_grade_tiles_and_leave_the_original_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p.png");
        image::RgbImage::from_fn(300, 200, |x, y| image::Rgb([(x % 256) as u8, (y % 256) as u8, 128])).save(&path).unwrap();
        let views = Views::default();
        let base = views.open(&path, DisplaySpace::Srgb).unwrap();
        let before = views.tile(base.id, 0, 0, 0).unwrap();
        let look = LookSettings { id: crate::looks::LookId::Momiji, strength: 100, recipe: None };
        let graded = views.open_look(base.id, look, true, DisplaySpace::Srgb).unwrap();
        assert_ne!(graded.id, base.id);
        assert_eq!((graded.width, graded.height, graded.levels), (base.width, base.height, base.levels));
        let tile = views.tile(graded.id, 0, 0, 0).unwrap();
        assert_eq!(tile.len(), before.len());
        assert_ne!(tile, before, "look applied");
        assert_eq!(views.tile(base.id, 0, 0, 0).unwrap(), before, "original untouched");
        // The same look again is the same view; strength 0 shows the original pixels.
        assert_eq!(views.open_look(base.id, look, true, DisplaySpace::Srgb).unwrap().id, graded.id);
        let off = views.open_look(base.id, LookSettings { strength: 0, ..look }, true, DisplaySpace::Srgb).unwrap();
        assert_eq!(views.tile(off.id, 0, 0, 0).unwrap(), before);
        // An edited recipe is a different view with different pixels, as the editor sends it.
        let mut recipe: crate::looks::Recipe = serde_json::from_str(&serde_json::to_string(&crate::looks::recipes()[12]).unwrap()).unwrap();
        recipe.temperature = 97;
        let json = serde_json::json!({ "id": "momiji", "strength": 100, "recipe": recipe });
        let edited: LookSettings = serde_json::from_value(json).unwrap();
        let warm = views.open_look(base.id, edited, true, DisplaySpace::Srgb).unwrap();
        assert_ne!(warm.id, graded.id);
        assert_ne!(views.tile(warm.id, 0, 0, 0).unwrap(), tile, "recipe edit applied");
        // Dragging a slider makes many views; only the latest few are kept, and they still work.
        for t in 0..20 {
            recipe.temperature = t;
            let look = LookSettings { recipe: Some(recipe), ..edited };
            let v = views.open_look(base.id, look, true, DisplaySpace::Srgb).unwrap();
            views.tile(v.id, 0, 0, 0).unwrap();
        }
        assert!(views.lock().entries.iter().filter(|e| e.base.is_some()).count() <= MAX_LOOK_VIEWS);
        assert!(views.tile(base.id, 0, 0, 0).is_ok(), "the base view stays");
    }

    #[test]
    fn retouch_views_patch_faces_and_stack_looks() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("face.png");
        let (img, face) = crate::retouch::tests::face();
        img.save(&path).unwrap();
        let views = Views::default();
        let base = views.open(&path, DisplaySpace::Srgb).unwrap();
        let s = RetouchSettings { smooth: 100, texture: 50, even: 50, brighten: 30, glow: 40, warmth: 0 };
        let full = views.open_retouch(base.id, &s, &[face], true, true, DisplaySpace::Srgb, None).unwrap();
        let quick = views.open_retouch(base.id, &s, &[face], true, false, DisplaySpace::Srgb, None).unwrap();
        assert_ne!(full.id, base.id);
        assert_eq!((full.width, full.height, full.levels), (base.width, base.height, base.levels));
        let px = |id: u64, x: u32, y: u32| {
            let t = views.tile(id, 0, x / TILE, y / TILE).unwrap();
            let w = u32::from_le_bytes(t[0..4].try_into().unwrap());
            let i = 8 + (((y % TILE) * w + x % TILE) * 4) as usize;
            [t[i], t[i + 1], t[i + 2]]
        };
        assert_ne!(px(full.id, 220, 260), px(base.id, 220, 260), "the cheek is retouched");
        assert_eq!(px(full.id, 5, 5), px(base.id, 5, 5), "the background is not");
        // Matches retouching the display image directly.
        let mut direct = img.to_rgba8();
        crate::retouch::apply_display(&mut direct, false, true, &s, &[face]);
        let d = direct.get_pixel(220, 260).0;
        assert_eq!(px(full.id, 220, 260), [d[0], d[1], d[2]]);
        // Coarse levels of the quick view are retouched too.
        let top = base.levels - 1;
        assert_ne!(views.tile(quick.id, top, 0, 0).unwrap(), views.tile(base.id, top, 0, 0).unwrap());
        // A look stacks on a retouch view.
        let look = LookSettings { id: crate::looks::LookId::Momiji, strength: 100, recipe: None };
        let graded = views.open_look(full.id, look, true, DisplaySpace::Srgb).unwrap();
        assert_ne!(views.tile(graded.id, 0, 0, 0).unwrap(), views.tile(full.id, 0, 0, 0).unwrap());
        // Nothing to do gives the base view back.
        let none = RetouchSettings { smooth: 0, texture: 50, even: 0, brighten: 0, glow: 0, warmth: 0 };
        assert_eq!(views.open_retouch(base.id, &none, &[face], true, true, DisplaySpace::Srgb, None).unwrap().id, base.id);
        // Once a newer preview is asked for, an older one still to come is cancelled.
        let s2 = RetouchSettings { smooth: 60, ..s };
        assert!(views.open_retouch(base.id, &s2, &[face], true, true, DisplaySpace::Srgb, Some(5)).is_ok());
        let s3 = RetouchSettings { smooth: 70, ..s };
        assert!(matches!(views.open_retouch(base.id, &s3, &[face], true, true, DisplaySpace::Srgb, Some(4)), Err(Error::Cancelled)));
        assert!(views.open_retouch(base.id, &s3, &[face], true, false, DisplaySpace::Srgb, Some(5)).is_ok(), "the same ticket's other pass runs");
    }

    #[test]
    fn shared_decodes_happen_once_per_file_version() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.png");
        image::RgbImage::from_pixel(8, 8, image::Rgb([1, 2, 3])).save(&path).unwrap();
        let a = codecs::open_shared(&path).unwrap();
        let b = codecs::open_shared(&path).unwrap();
        assert!(Arc::ptr_eq(&a, &b), "decoded once");
        std::thread::sleep(std::time::Duration::from_millis(20));
        image::RgbImage::from_pixel(9, 8, image::Rgb([1, 2, 3])).save(&path).unwrap();
        let c = codecs::open_shared(&path).unwrap();
        assert_eq!(c.decoded.info.width, 9, "a changed file is decoded again");
    }
}
