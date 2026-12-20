//! decode → plan → look → upscale → prepare → encode → write → verify.
//!
//! The pixel buffer stays at the source's precision end to end. Values are only touched when
//! the target genuinely can't hold them (alpha in JPEG, 16-bit in an 8-bit format) or when the
//! user asks for a look or upscaling, and the planner announces every such change before the conversion
//! runs.

use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
    sync::Mutex,
    time::Instant,
};

use image::{DynamicImage, GenericImageView};
use serde::{Deserialize, Serialize};

use crate::{
    codecs::{self, Decoded, SourceInfo},
    color,
    error::{Error, Result},
    faces::{self, Subject},
    frame::{self, FrameSettings},
    looks::{self, LookSettings},
    retouch::{self, RetouchSettings},
    metadata::{self, Metadata, MetadataSummary},
    registry::{self, FormatId},
    upscale::{self, UpscaleSettings},
};

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertSettings {
    pub format: FormatId,
    pub lossless: bool,
    /// 1–100, used only when `lossless` is false.
    pub quality: u8,
    /// Keep EXIF and XMP. The ICC profile is always kept.
    pub keep_metadata: bool,
    pub strip_gps: bool,
    /// Background for formats without alpha (JPEG), sRGB 8-bit.
    pub background: [u8; 3],
    pub verify: bool,
    /// Skin retouching for the people in the photo, applied first. `None` leaves skin alone.
    #[serde(default)]
    pub retouch: Option<RetouchSettings>,
    /// A seasonal color look, applied after retouching. `None` keeps the colors.
    #[serde(default)]
    pub look: Option<LookSettings>,
    /// Upscale before saving. `None` keeps the source's size.
    #[serde(default)]
    pub upscale: Option<UpscaleSettings>,
    /// Shrink so the long edge is at most this many pixels (after any upscaling). Never enlarges.
    #[serde(default)]
    pub max_edge: Option<u32>,
    /// Turn, flip, straighten and crop, after retouching and before the look. `None` keeps the
    /// photo as it is.
    #[serde(default)]
    pub frame: Option<FrameSettings>,
    /// More files saved from each photo besides the main one: other formats, sizes or shapes.
    #[serde(default)]
    pub variants: Vec<Variant>,
}

/// One more file saved from the same photo, with the same edits: another format, size or shape.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Variant {
    /// Added to the file name: `{name}-{suffix}`.
    pub suffix: String,
    pub format: FormatId,
    #[serde(default)]
    pub lossless: bool,
    /// 1–100; `None` is the format's default.
    #[serde(default)]
    pub quality: Option<u8>,
    /// The long edge at most; `None` keeps the full size.
    #[serde(default)]
    pub max_edge: Option<u32>,
    /// Another shape: the photo is cropped (or filled, with `fill`) to it, placed as the main
    /// framing places crops. `None` keeps the main framing.
    #[serde(default)]
    pub aspect: Option<[u32; 2]>,
    #[serde(default)]
    pub fill: Option<frame::Fill>,
}

impl Variant {
    /// The settings that save this version of a photo converted with `s`.
    pub fn settings(&self, s: &ConvertSettings) -> ConvertSettings {
        let frame = match self.aspect {
            Some(aspect) => {
                let base = s.frame.unwrap_or_default();
                Some(FrameSettings { aspect: Some(aspect), crop: None, fill: self.fill, ..base })
            }
            None => s.frame,
        };
        ConvertSettings {
            format: self.format,
            lossless: self.lossless,
            quality: self.quality.unwrap_or(registry::spec(self.format).default_quality).clamp(1, 100),
            max_edge: self.max_edge,
            frame,
            variants: Vec::new(),
            ..s.clone()
        }
    }

    /// The file name template: the main one with the suffix.
    fn template(&self, o: &OutputSettings) -> OutputSettings {
        let suffix = self.suffix.trim();
        let suffix = if suffix.is_empty() { registry::spec(self.format).extensions[0] } else { suffix };
        OutputSettings { template: format!("{}-{suffix}", o.template), ..o.clone() }
    }
}

/// One photo's own look and retouch, in place of the batch's.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PhotoEdits {
    #[serde(default)]
    pub retouch: Option<RetouchSettings>,
    #[serde(default)]
    pub look: Option<LookSettings>,
    #[serde(default)]
    pub frame: Option<FrameSettings>,
}

impl PhotoEdits {
    /// `settings` with this photo's look, retouch and frame.
    pub fn apply(&self, settings: &ConvertSettings) -> ConvertSettings {
        ConvertSettings { retouch: self.retouch, look: self.look, frame: self.frame, ..settings.clone() }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Conflict {
    /// Add " (1)", " (2)", … to the name.
    Rename,
    Overwrite,
    Skip,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputSettings {
    /// `None` = next to the source file.
    pub dir: Option<PathBuf>,
    /// `{name}` is the source file name without extension. Also `{w}`, `{h}`, `{format}`.
    pub template: String,
    pub conflict: Conflict,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub enum Severity {
    Info,
    Warn,
    /// The conversion would be wrong, not just lossy; it won't run until the setting changes.
    Block,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Warning {
    pub kind: &'static str,
    pub severity: Severity,
    pub message: String,
    /// A format that would avoid this loss.
    pub suggestion: Option<FormatId>,
}

fn warn(kind: &'static str, severity: Severity, message: impl Into<String>, suggestion: Option<FormatId>) -> Warning {
    Warning { kind, severity, message: message.into(), suggestion }
}

/// What a source contains, for the inspector and the planner.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Inspection {
    pub info: SourceInfo,
    pub metadata: MetadataSummary,
    pub file_size: u64,
    /// EXIF exists in the file but this decoder can't extract it (TIFF EXIF sub-IFD).
    pub exif_unreadable: bool,
}

pub fn inspect_decoded(decoded: &Decoded, bytes: &[u8]) -> Inspection {
    Inspection {
        info: decoded.info.clone(),
        metadata: decoded.meta.summary(),
        file_size: bytes.len() as u64,
        exif_unreadable: decoded.info.format == FormatId::Tiff
            && decoded.meta.exif.is_none()
            && codecs::generic::tiff_has_exif_ifd(bytes),
    }
}

/// Fitting within a long edge: what size the result takes.
fn plan_fit(info: &SourceInfo, u: Option<&UpscaleSettings>, max: u32, target: &registry::FormatSpec) -> Vec<Warning> {
    if info.animated && target.animation {
        return vec![warn(
            "resizeAnimation",
            Severity::Warn,
            "Animations aren't resized: the frames keep their size.",
            None,
        )];
    }
    let f = u.map_or(1, UpscaleSettings::factor);
    let (w, h) = (info.width.saturating_mul(f), info.height.saturating_mul(f));
    let (ow, oh) = upscale::fit_size(w, h, max);
    if (ow, oh) == (w, h) {
        return vec![warn(
            "resizeKept",
            Severity::Info,
            format!("Already within {max} px, so the size is kept ({w} × {h})."),
            None,
        )];
    }
    vec![warn(
        "resized",
        Severity::Info,
        format!("Resized to {ow} × {oh} (long edge {max} px) with Lanczos3 in linear light."),
        None,
    )]
}

/// The frame to apply, if any: animations kept as animations aren't framed.
fn active_frame(s: &ConvertSettings, info: &SourceInfo, keeps_animation: bool) -> Option<FrameSettings> {
    s.frame.filter(|f| !f.is_identity() && !(keeps_animation && info.animated))
}

/// The smallest long edge a crop should keep before it's worth upscaling.
const SMALL_CROP: u32 = 1200;

/// Framing: what it does, and a crop too small for the size asked for.
fn plan_frame(info: &SourceInfo, f: &FrameSettings, p: &frame::Placement, s: &ConvertSettings) -> Vec<Warning> {
    let mut w = Vec::new();
    let (ow, oh) = p.out;
    let mut what = Vec::new();
    let inner = p.inner();
    if inner != p.turned {
        what.push(format!("cropped to {} × {}", inner.0, inner.1));
    }
    if p.out != inner {
        let how = match f.fill {
            Some(frame::Fill::Blur) => "a blur of the photo",
            Some(frame::Fill::Mirror) => "its edges mirrored",
            _ => "a colour",
        };
        what.push(format!("filled out to {ow} × {oh} with {how}"));
    }
    if p.angle != 0.0 {
        what.push(format!("straightened {:.1}°", p.angle.abs()));
    }
    if p.turned != (info.width, info.height) || what.is_empty() {
        what.insert(0, "turned or flipped".to_string());
    }
    let mut message = what.join(", ");
    message[..1].make_ascii_uppercase();
    w.push(warn("framed", Severity::Info, format!("{message}."), None));
    let long = ow.max(oh);
    let want = s.max_edge.unwrap_or(SMALL_CROP);
    if s.upscale.is_none() && p.out != p.turned && !f.fills() && long < want.min(info.width.max(info.height)) {
        w.push(warn(
            "cropSmall",
            Severity::Warn,
            format!("The crop is only {ow} × {oh}, smaller than the {want} px you may need. Upscaling 2× with AI keeps it sharp."),
            None,
        ));
    }
    w
}

/// `decoded` framed by `s.frame`. `faces` finds the people in it, asked only when the crop
/// follows them.
pub fn framed(decoded: Decoded, s: &ConvertSettings, faces: &dyn Fn() -> Result<Vec<Subject>>) -> Result<Decoded> {
    let keeps_animation = registry::spec(s.format).animation;
    let Some(f) = active_frame(s, &decoded.info, keeps_animation) else { return Ok(decoded) };
    let people = if f.wants_faces() { faces()? } else { Vec::new() };
    // No people: the part of the photo that stands out.
    let focus = if f.wants_faces() && people.is_empty() { crate::saliency::focus(&decoded.image) } else { None };
    let p = frame::resolve_focus(&f, decoded.image.width(), decoded.image.height(), &people, focus);
    if p.is_identity() {
        return Ok(decoded);
    }
    let mut decoded = decoded;
    decoded.image = frame::apply(&decoded.image, &f, &p);
    decoded.frames.clear();
    decoded.info.width = decoded.image.width();
    decoded.info.height = decoded.image.height();
    decoded.info.frames = 1;
    decoded.info.animated = false;
    Ok(decoded)
}

/// Upscaling: whether it can run, and what it will do.
fn plan_upscale(info: &SourceInfo, u: &UpscaleSettings, target: &registry::FormatSpec) -> Vec<Warning> {
    let mut w = Vec::new();
    let f = u.factor();
    let (ow, oh) = (u64::from(info.width) * u64::from(f), u64::from(info.height) * u64::from(f));
    if info.animated && target.animation {
        w.push(warn(
            "upscaleAnimation",
            Severity::Warn,
            "Animations aren't upscaled: the frames keep their size.",
            None,
        ));
        return w;
    }
    if u.model.is_ai() {
        let status = upscale::status();
        if !status.available {
            w.push(warn(
                "upscalerUnavailable",
                Severity::Block,
                format!(
                    "{} Choose Lanczos3 to upscale without AI.",
                    status.reason.as_deref().unwrap_or("AI upscaling is unavailable.")
                ),
                None,
            ));
            return w;
        }
        if info.float {
            w.push(warn(
                "upscaleFloat",
                Severity::Block,
                "AI upscaling works on standard-range pixels and would clip this float image. Choose Lanczos3, which keeps every value.",
                None,
            ));
            return w;
        }
    }
    if ow * oh > codecs::MAX_PIXELS {
        w.push(warn(
            "upscaleTooLarge",
            Severity::Block,
            format!("Upscaled {f}×, the image would be {ow} × {oh}, which is more than Pictotoy can process. Choose a smaller factor."),
            None,
        ));
        return w;
    }
    let how = match u.model {
        upscale::Model::Lanczos => "Lanczos3 in linear light (no AI)".to_string(),
        m => {
            let gpu = upscale::status().gpus.first().map(|g| format!(" on {g}")).unwrap_or_default();
            format!("{}{gpu}", m.label())
        }
    };
    w.push(warn("upscaled", Severity::Info, format!("Upscaled {f}× to {ow} × {oh} with {how}."), None));
    if ow * oh > 150_000_000 {
        let bytes = ow
            * oh
            * u64::from(info.channels.max(3))
            * if info.float {
                4
            } else if info.bit_depth > 8 {
                2
            } else {
                1
            };
        w.push(warn(
            "upscaleLarge",
            Severity::Warn,
            format!(
                "The result is {:.0} megapixels and needs about {:.1} GB of memory while saving.",
                (ow * oh) as f64 / 1e6,
                bytes as f64 * 3.0 / 1e9
            ),
            None,
        ));
    }
    w
}

/// Everything the target can't hold, announced before converting.
pub fn plan(src: &Inspection, s: &ConvertSettings) -> Vec<Warning> {
    let target = registry::spec(s.format);
    let mut w = Vec::new();
    // Everything below sees the size the frame leaves.
    let framed;
    let info = match active_frame(s, &src.info, target.animation) {
        Some(f) => {
            let p = frame::resolve(&f, src.info.width, src.info.height, &[]);
            framed = SourceInfo { width: p.out.0, height: p.out.1, ..src.info.clone() };
            w.extend(plan_frame(&src.info, &f, &p, s));
            &framed
        }
        None => {
            if src.info.animated && target.animation && s.frame.is_some_and(|f| !f.is_identity()) {
                w.push(warn(
                    "frameAnimation",
                    Severity::Warn,
                    "Animations aren't cropped, turned or straightened: the frames are kept as they are.",
                    None,
                ));
            }
            &src.info
        }
    };
    let best_alpha = Some(FormatId::Png);
    let linear_float = info.float && info.cicp.is_some_and(|c| c.transfer == 8);

    if !registry::availability(s.format).write {
        w.push(warn(
            "unwritable",
            Severity::Block,
            registry::availability(s.format).note.unwrap_or("This format can't be written."),
            Some(FormatId::Png),
        ));
    }
    if let Some(hdr) = info.cicp.and_then(|c| c.hdr_transfer()) {
        if s.format != FormatId::Avif {
            w.push(warn(
                "hdrToSdr",
                Severity::Block,
                format!(
                    "This is an HDR image ({hdr}). {} can't store HDR, and tone mapping to SDR isn't available yet.",
                    target.name
                ),
                Some(FormatId::Avif),
            ));
        }
    }
    if info.gain_map {
        w.push(warn(
            "gainMapDropped",
            Severity::Warn,
            "The HDR gain map isn't carried over: the result shows the standard-range image only.",
            None,
        ));
    }
    if let Some(dpi) = info.rendered_dpi {
        w.push(warn(
            "rasterized",
            Severity::Info,
            format!("{} is vector artwork; it's rendered to pixels at {dpi} dpi.", registry::spec(info.format).name),
            None,
        ));
    }
    if info.format == FormatId::Raw {
        w.push(warn(
            "rawDeveloped",
            Severity::Info,
            "The raw sensor data is developed with the camera's white balance into 16-bit Rec. 2020.",
            None,
        ));
    }
    if info.alpha && !target.alpha {
        let [r, g, b] = s.background;
        w.push(warn(
            "alphaFlattened",
            Severity::Warn,
            format!(
                "{} has no transparency. Transparent areas will be filled with #{r:02X}{g:02X}{b:02X}.",
                target.name
            ),
            best_alpha,
        ));
    }
    if info.float && !target.float {
        let to = output_bit_depth(info, s.format);
        let message = if linear_float {
            format!(
                "This is a high-dynamic-range float image. It's stored as {to}-bit with the sRGB curve; values brighter than white are clipped (no tone mapping)."
            )
        } else {
            format!("32-bit float samples will be stored as {to}-bit integers; values outside 0–1 are clipped.")
        };
        w.push(warn("floatClamped", Severity::Warn, message, Some(FormatId::Exr)));
    } else if !target.bit_depths.is_empty() {
        let to = output_bit_depth(info, s.format);
        if info.bit_depth > to {
            let suggestion = if s.format == FormatId::Avif {
                Some(FormatId::Png)
            } else if target.bit_depths.contains(&16) {
                None
            } else {
                Some(FormatId::Png)
            };
            w.push(warn(
                "bitDepthReduced",
                Severity::Warn,
                format!("{}-bit color will be reduced to {to}-bit.", info.bit_depth),
                suggestion,
            ));
        }
    }
    if info.animated && !target.animation {
        w.push(warn(
            "animationFlattened",
            Severity::Warn,
            format!("{} can't hold animation: only the first of {} frames is kept.", target.name, info.frames),
            Some(FormatId::Webp),
        ));
    }
    if target.palette && info.format != FormatId::Gif {
        w.push(warn(
            "paletteReduced",
            Severity::Warn,
            format!(
                "GIF holds at most 256 colors{}, so colors are reduced and gradients may band{}.",
                if info.animated { " per frame" } else { "" },
                if info.alpha { "; transparency becomes all-or-nothing" } else { "" }
            ),
            Some(if info.animated { FormatId::Webp } else { FormatId::Png }),
        ));
    }
    if matches!(s.format, FormatId::Ico | FormatId::Icns) {
        let standard = if s.format == FormatId::Ico { codecs::icons::ICO_SIZES } else { codecs::icons::ICNS_SIZES };
        let sizes = codecs::icons::sizes_for(info.width.max(info.height), standard);
        let list = sizes.iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
        let square = if info.width != info.height { " The image is centered on a transparent square." } else { "" };
        w.push(warn("iconSizes", Severity::Info, format!("Saved as an icon at {list} px.{square}"), None));
    }
    if info.cmyk {
        w.push(warn(
            "cmyk",
            Severity::Warn,
            "This is a CMYK image. It's converted to RGB for saving, so printed-ink colors may shift.",
            None,
        ));
    }

    if s.retouch.is_some_and(|r| !r.is_neutral()) {
        w.push(if !looks::supported(info.cicp) {
            warn("retouchHdr", Severity::Warn, "Skin retouching isn't applied to HDR (PQ/HLG) images yet.", None)
        } else if info.animated {
            warn("retouchAnimated", Severity::Warn, "Skin retouching isn't applied to animations.", None)
        } else {
            warn("retouch", Severity::Info, "Skin retouching: faces are smoothed and evened on purpose.", None)
        });
    }
    if let Some(look) = s.look.filter(|l| l.strength > 0) {
        w.push(if looks::supported(info.cicp) {
            warn(
                "look",
                Severity::Info,
                format!(
                    "Look: {}{} at {}%. Colors and tones are changed on purpose.",
                    look.id.name(),
                    if look.recipe.is_some() && look.id != looks::LookId::Custom { " (adjusted)" } else { "" },
                    look.strength.min(100)
                ),
                None,
            )
        } else {
            warn("lookHdr", Severity::Warn, "Looks aren't applied to HDR (PQ/HLG) images yet: the colors are kept as they are.", None)
        });
    }
    if let Some(u) = &s.upscale {
        w.extend(plan_upscale(info, u, target));
    }
    if let Some(max) = s.max_edge {
        w.extend(plan_fit(info, s.upscale.as_ref(), max, target));
    }

    let m = &src.metadata;
    if s.keep_metadata {
        let mut dropped = Vec::new();
        if m.exif && !target.metadata.exif {
            dropped.push("EXIF");
        }
        if m.xmp && !target.metadata.xmp {
            dropped.push("XMP");
        }
        if !dropped.is_empty() {
            w.push(warn(
                "metadataDropped",
                Severity::Warn,
                format!("{} can't hold {} metadata; it will be left out.", target.name, dropped.join(" or ")),
                Some(FormatId::Png),
            ));
        }
        if src.exif_unreadable {
            w.push(warn(
                "metadataUnreadable",
                Severity::Warn,
                "This TIFF's EXIF data can't be read yet, so it won't be copied.",
                None,
            ));
        }
        if m.gps && s.strip_gps {
            w.push(warn("gpsStripped", Severity::Info, "GPS location will be removed.", None));
        }
    } else if m.exif || m.xmp {
        w.push(warn("metadataStripped", Severity::Info, "EXIF and XMP metadata will be removed.", None));
    }
    let wide_source = (m.icc && !m.icc_description.as_deref().is_some_and(color::is_srgb_name))
        || info.cicp.is_some_and(|c| !(matches!(c.primaries, 1 | 2) && matches!(c.transfer, 2 | 13)));
    if !target.metadata.icc && s.format != FormatId::Exr && wide_source {
        w.push(warn(
            "colorConverted",
            Severity::Info,
            format!("{} can't embed a color profile, so colors are converted to sRGB.", target.name),
            Some(FormatId::Png),
        ));
    }
    if s.format == FormatId::Exr && !info.float {
        w.push(warn(
            "linearized",
            Severity::Info,
            "OpenEXR stores linear light: colors are converted to linear BT.709 floats.",
            None,
        ));
    }
    if target.metadata.icc
        && !m.icc
        && info.cicp.is_some_and(|c| c.hdr_transfer().is_none())
        && s.format != FormatId::Avif
        && !linear_float
    {
        w.push(warn(
            "profileSynthesized",
            Severity::Info,
            "The source describes its colors with CICP codes; an equivalent ICC profile will be embedded.",
            None,
        ));
    }
    if !target.lossless {
        w.push(warn(
            "lossy",
            Severity::Info,
            format!(
                "{} is always lossy: re-encoding at quality {} changes pixels{}. PNG keeps every pixel.",
                target.name,
                s.quality,
                if s.quality >= 90 { " slightly" } else { "" }
            ),
            Some(FormatId::Png),
        ));
    } else if !s.lossless && target.lossy {
        w.push(warn("lossy", Severity::Info, format!("Lossy compression at quality {}.", s.quality), None));
    }
    if !s.lossless && s.format == FormatId::Webp && !info.grayscale {
        w.push(warn(
            "chromaSubsampled",
            Severity::Warn,
            "Lossy WebP always stores color at half resolution, so fine colored edges soften. Lossless WebP keeps full detail.",
            Some(FormatId::Webp),
        ));
    }
    w
}

/// Integer bits per channel the output will use (32 for float-only formats).
pub fn output_bit_depth(info: &SourceInfo, format: FormatId) -> u8 {
    let spec = registry::spec(format);
    let depths = spec.bit_depths;
    if depths.is_empty() || (info.float && spec.float) {
        return 32;
    }
    let want = if info.float { 16 } else { info.bit_depth };
    if format == FormatId::Avif {
        return match want {
            0..=8 => 8,
            9..=10 => 10,
            _ => 12,
        };
    }
    depths.iter().copied().filter(|&d| d >= want).min().unwrap_or(*depths.last().unwrap())
}

/// What the prepared pixels mean, for display: their ICC profile or CICP (neither = sRGB).
pub(crate) fn prepared_color(
    decoded: &Decoded,
    meta: &Metadata,
    s: &ConvertSettings,
) -> (Option<Vec<u8>>, Option<color::Cicp>) {
    match s.format {
        FormatId::Exr => (None, Some(codecs::generic::LINEAR_709)),
        _ if !registry::spec(s.format).metadata.icc => (None, None),
        _ => (meta.icc.clone(), if meta.icc.is_some() { None } else { decoded.info.cicp }),
    }
}

fn is_linear_float(decoded: &Decoded) -> bool {
    decoded.info.float && decoded.info.cicp.is_some_and(|c| c.transfer == 8)
}

/// The source in sRGB, RGBA8: for targets that can't carry a profile. Untagged and sRGB-tagged
/// sources pass through unchanged; others go through Little CMS.
fn srgb_rgba8(decoded: &Decoded) -> image::RgbaImage {
    let img = with_srgb_curve(decoded);
    let cicp = if is_linear_float(decoded) { None } else { decoded.info.cicp };
    match color::source_profile(decoded.meta.icc.as_deref(), cicp) {
        Ok(None) | Err(_) => img.to_rgba8(),
        Ok(Some(_)) => {
            crate::viewer::to_display(&img, decoded.meta.icc.as_deref(), cicp, crate::viewer::DisplaySpace::Srgb)
        }
    }
}

/// Linear-light float sources (EXR, Radiance HDR, scRGB JPEG XR) re-encoded with the sRGB curve,
/// so integer targets don't spend their few levels on the dark end. Other images unchanged.
fn with_srgb_curve(decoded: &Decoded) -> std::borrow::Cow<'_, DynamicImage> {
    use std::borrow::Cow;
    if !is_linear_float(decoded) {
        return Cow::Borrowed(&decoded.image);
    }
    let mut img = decoded.image.clone();
    match &mut img {
        DynamicImage::ImageRgb32F(b) => b.iter_mut().for_each(|v| *v = color::srgb_encode(*v)),
        DynamicImage::ImageRgba32F(b) => {
            b.chunks_exact_mut(4).for_each(|p| p[..3].iter_mut().for_each(|v| *v = color::srgb_encode(*v)))
        }
        _ => {}
    }
    Cow::Owned(img)
}

/// Linear BT.709 float, as OpenEXR expects. Out-of-gamut colors stay (as negative values).
fn linear_709(decoded: &Decoded) -> Result<DynamicImage> {
    let alpha = decoded.image.color().has_alpha();
    if is_linear_float(decoded) && decoded.info.cicp.is_some_and(|c| matches!(c.primaries, 1 | 2)) {
        return Ok(if alpha {
            DynamicImage::ImageRgba32F(decoded.image.to_rgba32f())
        } else {
            DynamicImage::ImageRgb32F(decoded.image.to_rgb32f())
        });
    }
    let source = color::source_profile(decoded.meta.icc.as_deref(), decoded.info.cicp)?;
    let from = match source {
        Some(icc) => lcms2::Profile::new_icc(&icc).map_err(|e| Error::Color(e.to_string()))?,
        None => lcms2::Profile::new_srgb(),
    };
    let mut rgba = decoded.image.to_rgba32f();
    let (w, h) = rgba.dimensions();
    let (px, _) = rgba.as_mut().as_chunks_mut::<4>();
    color::transform_rgba_f32(px, &from, &color::linear_709_profile()?)?;
    let img = DynamicImage::ImageRgba32F(rgba);
    let _ = (w, h);
    Ok(if alpha { img } else { DynamicImage::ImageRgb32F(img.to_rgb32f()) })
}

/// Convert pixels to exactly what the encoder takes.
pub(crate) fn prepare_pixels(decoded: &Decoded, s: &ConvertSettings) -> Result<DynamicImage> {
    use DynamicImage::*;
    let img = &*with_srgb_curve(decoded);
    let alpha = img.color().has_alpha();
    let gray = !img.color().has_color();
    let high = output_bit_depth(&decoded.info, s.format) > 8;
    let integer = |img: &DynamicImage| match img {
        ImageRgb32F(_) => ImageRgb16(img.to_rgb16()),
        ImageRgba32F(_) => ImageRgba16(img.to_rgba16()),
        _ => img.clone(),
    };
    Ok(match s.format {
        FormatId::Jpeg => {
            let flat = if alpha { flatten(img, s.background) } else { img.clone() };
            if gray { ImageLuma8(flat.to_luma8()) } else { ImageRgb8(flat.to_rgb8()) }
        }
        FormatId::Png | FormatId::Pdf => integer(img),
        FormatId::Webp => {
            if alpha {
                ImageRgba8(img.to_rgba8())
            } else {
                ImageRgb8(img.to_rgb8())
            }
        }
        FormatId::Tiff => match &decoded.image {
            // TIFF holds float as is (no curve: the profile describes the original values).
            ImageRgb32F(_) | ImageRgba32F(_) => decoded.image.clone(),
            ImageLumaA8(_) => ImageRgba8(img.to_rgba8()),
            ImageLumaA16(_) => ImageRgba16(img.to_rgba16()),
            _ => img.clone(),
        },
        FormatId::Jxl => match &decoded.image {
            ImageRgb32F(_) | ImageRgba32F(_) => decoded.image.clone(),
            _ => img.clone(),
        },
        FormatId::Exr => linear_709(decoded)?,
        FormatId::Gif | FormatId::Bmp | FormatId::Ico | FormatId::Icns | FormatId::Qoi => {
            let rgba = srgb_rgba8(decoded);
            let keep_alpha = alpha || matches!(s.format, FormatId::Gif | FormatId::Ico | FormatId::Icns);
            if keep_alpha { ImageRgba8(rgba) } else { ImageRgb8(DynamicImage::ImageRgba8(rgba).to_rgb8()) }
        }
        FormatId::Avif | FormatId::Heic => match (high, gray, alpha) {
            (false, true, false) => ImageLuma8(img.to_luma8()),
            (false, true, true) => ImageLumaA8(img.to_luma_alpha8()),
            (false, false, false) => ImageRgb8(img.to_rgb8()),
            (false, false, true) => ImageRgba8(img.to_rgba8()),
            (true, true, false) => ImageLuma16(img.to_luma16()),
            (true, true, true) => ImageLumaA16(img.to_luma_alpha16()),
            (true, false, false) => ImageRgb16(img.to_rgb16()),
            (true, false, true) => ImageRgba16(img.to_rgba16()),
        },
        other => return Err(Error::WriteUnsupported(other)),
    })
}

/// Animation frames as the target will store them (sRGB for GIF, which has no profile).
fn prepare_frames(decoded: &Decoded, s: &ConvertSettings, prepared: &DynamicImage) -> Vec<codecs::Frame> {
    let convert = s.format == FormatId::Gif
        && matches!(color::source_profile(decoded.meta.icc.as_deref(), decoded.info.cicp), Ok(Some(_)));
    if decoded.frames.is_empty() || !registry::spec(s.format).animation {
        return codecs::anim::frames_or_still(&[], prepared);
    }
    decoded
        .frames
        .iter()
        .map(|f| codecs::Frame {
            image: if convert {
                crate::viewer::to_display(
                    &DynamicImage::ImageRgba8(f.image.clone()),
                    decoded.meta.icc.as_deref(),
                    decoded.info.cicp,
                    crate::viewer::DisplaySpace::Srgb,
                )
            } else {
                f.image.clone()
            },
            delay_ms: f.delay_ms,
        })
        .collect()
}

/// Composite over a solid background at 16-bit precision.
fn flatten(img: &DynamicImage, bg: [u8; 3]) -> DynamicImage {
    let src = img.to_rgba16();
    let bg = bg.map(|c| c as u32 * 257);
    let out = image::ImageBuffer::from_fn(src.width(), src.height(), |x, y| {
        let p = src.get_pixel(x, y);
        let a = p[3] as u32;
        let mix = |c: u16, b: u32| ((c as u32 * a + b * (65535 - a) + 32767) / 65535) as u16;
        image::Rgb([mix(p[0], bg[0]), mix(p[1], bg[1]), mix(p[2], bg[2])])
    });
    DynamicImage::ImageRgb16(out)
}

/// Metadata as it will be written into the target.
pub(crate) fn prepare_metadata(decoded: &Decoded, prepared: &DynamicImage, s: &ConvertSettings) -> Result<Metadata> {
    let target = registry::spec(s.format);
    let src = &decoded.meta;
    let mut out = Metadata::default();

    // ICC: always kept when the target can hold it.
    let mut icc = src.icc.clone();
    if icc.is_none() && s.format != FormatId::Avif {
        if let Some(mut cicp) = decoded.info.cicp {
            if is_linear_float(decoded) {
                // Integer and JPEG XL targets got the sRGB curve applied; float TIFF/JXL keep linear.
                let float_out = matches!(prepared, DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_));
                if !float_out {
                    cicp.transfer = 13;
                }
            }
            icc = color::icc_from_cicp(cicp)?;
        }
    }
    if let Some(profile) = &icc {
        let gray_profile = color::icc_color_space(profile) == Some(*b"GRAY");
        let rgb_pixels = prepared.color().has_color();
        if gray_profile && rgb_pixels {
            icc = Some(color::gray_icc_to_rgb(profile)?);
        }
    }
    if target.metadata.icc {
        out.icc = icc;
    }

    if s.keep_metadata {
        if target.metadata.exif {
            out.exif = src.exif.clone();
            if let Some(exif) = out.exif.as_mut() {
                if s.strip_gps {
                    metadata::exif::strip_gps(exif);
                }
                // Cropping, resizing and upscaling change the size: say the saved one.
                metadata::exif::set_dimensions(exif, prepared.width(), prepared.height());
            }
        }
        if target.metadata.xmp {
            out.xmp = match (&src.xmp, s.strip_gps) {
                (Some(x), true) => metadata::xmp::strip_gps(x),
                (x, _) => x.clone(),
            };
        }
    }
    if s.format == FormatId::Jpeg {
        // Segments over 64 KB can't be written; the planner already warned.
        let dropped = codecs::jpeg::oversized_metadata(&out);
        if dropped.contains(&"EXIF") {
            out.exif = None;
        }
        if dropped.contains(&"XMP") {
            out.xmp = None;
        }
    }
    Ok(out)
}

/// The encoded file, the pixels it was made from and the metadata written into it.
pub struct Encoded {
    pub bytes: Vec<u8>,
    pub prepared: DynamicImage,
    pub meta: Metadata,
    /// Frames written (1 for a still image).
    pub frames: u32,
}

pub fn encode(decoded: &Decoded, s: &ConvertSettings) -> Result<Encoded> {
    let prepared = prepare_pixels(decoded, s)?;
    let meta = prepare_metadata(decoded, &prepared, s)?;
    let quality = s.quality.clamp(1, 100);
    let animated = !decoded.frames.is_empty() && registry::spec(s.format).animation;
    let mut frames = 1;
    let bytes = match s.format {
        FormatId::Jpeg => codecs::jpeg::encode(&prepared, &meta, quality)?,
        FormatId::Png if animated => {
            let f = prepare_frames(decoded, s, &prepared);
            frames = f.len() as u32;
            codecs::anim::encode_apng(&f, &meta)?
        }
        FormatId::Png => codecs::png::encode(&prepared, &meta)?,
        FormatId::Webp if animated => {
            let f = prepare_frames(decoded, s, &prepared);
            frames = f.len() as u32;
            codecs::anim::encode_webp(&f, &meta, s.lossless, quality)?
        }
        FormatId::Webp => codecs::webp::encode(&prepared, &meta, s.lossless, quality)?,
        FormatId::Gif => {
            let f = prepare_frames(decoded, s, &prepared);
            frames = f.len() as u32;
            codecs::anim::encode_gif(&f)?
        }
        FormatId::Tiff => codecs::tiff::encode(&prepared, &meta)?,
        FormatId::Avif => codecs::heif::encode_avif(
            &prepared,
            &meta,
            decoded.info.cicp,
            &codecs::heif::AvifOptions {
                lossless: s.lossless,
                quality,
                bit_depth: output_bit_depth(&decoded.info, s.format),
            },
        )?,
        FormatId::Jxl => {
            codecs::jxl::encode(&prepared, &meta, &codecs::jxl::JxlOptions { lossless: s.lossless, quality })?
        }
        FormatId::Bmp => codecs::simple::encode_bmp(&prepared)?,
        FormatId::Qoi => codecs::simple::encode_qoi(&prepared)?,
        FormatId::Exr => codecs::simple::encode_exr(&prepared)?,
        FormatId::Ico => codecs::icons::encode_ico(&prepared)?,
        FormatId::Icns => codecs::icons::encode_icns(&prepared)?,
        FormatId::Pdf => {
            codecs::pdf::encode(&prepared, &meta, &codecs::pdf::PdfOptions { lossless: s.lossless, quality })?
        }
        other => return Err(Error::WriteUnsupported(other)),
    };
    Ok(Encoded { bytes, prepared, meta, frames })
}

/// Decode an encoder's output the way Verify should see it. PDFs are read back directly (the
/// stored image, not a re-rendered page).
pub fn decode_output(bytes: &[u8], format: FormatId) -> Result<Decoded> {
    match format {
        FormatId::Pdf => codecs::pdf::read_own(bytes),
        _ => codecs::decode(bytes),
    }
}

/// What a correct decode of the output should equal: icons hold resized renditions, whose
/// largest is what decoders return.
pub fn expected_output(prepared: &DynamicImage, format: FormatId) -> std::borrow::Cow<'_, DynamicImage> {
    use std::borrow::Cow;
    let standard = match format {
        FormatId::Ico => codecs::icons::ICO_SIZES,
        FormatId::Icns => codecs::icons::ICNS_SIZES,
        _ => return Cow::Borrowed(prepared),
    };
    let square = crate::resize::pad_square(&prepared.to_rgba8());
    let side = *codecs::icons::sizes_for(square.width(), standard).last().unwrap();
    Cow::Owned(DynamicImage::ImageRgba8(crate::resize::lanczos(&square, side, side)))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Kept {
    pub source: bool,
    pub output: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyReport {
    pub width: u32,
    pub height: u32,
    pub bit_depth: u8,
    pub channels: u8,
    pub alpha: bool,
    pub icc: Kept,
    /// The output's profile is the one we meant to embed: byte-identical, or an equivalent that
    /// renders every color the same (JPEG XL may store a standard profile as an enumeration).
    pub icc_identical: bool,
    pub icc_description: Option<String>,
    pub exif: Kept,
    pub xmp: Kept,
    pub gps: Kept,
    /// Decoded output equals the encoded pixels exactly.
    pub pixels_identical: bool,
    /// Peak signal-to-noise ratio of the output against the encoded pixels (dB); None if identical.
    pub psnr: Option<f64>,
    pub decoder: &'static str,
    /// Animation frames in the source and in the output, when the source is animated.
    pub frames: Option<[u32; 2]>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertReport {
    pub source: PathBuf,
    /// `None` if the item was skipped (conflict policy).
    pub output: Option<PathBuf>,
    pub bytes_in: u64,
    pub bytes_out: u64,
    pub warnings: Vec<Warning>,
    pub verify: Option<VerifyReport>,
    pub elapsed_ms: u64,
    /// The other versions saved, in the order asked.
    pub variants: Vec<VariantReport>,
}

/// One more version of a photo: where it went, or why it wasn't saved.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VariantReport {
    pub suffix: String,
    pub format: FormatId,
    /// `None` if skipped (the name was taken, or the format can't hold this photo).
    pub output: Option<PathBuf>,
    pub bytes_out: u64,
    pub warnings: Vec<Warning>,
    pub verify: Option<VerifyReport>,
}

pub fn verify(encoded: &Encoded, src: &Decoded, format: FormatId) -> Result<VerifyReport> {
    let out = decode_output(&encoded.bytes, format)?;
    let bits = out.info.bit_depth.min(16);
    let expected = expected_output(&encoded.prepared, format);
    let (identical, psnr) = compare(&expected, &out.image, bits);
    let src_meta = src.meta.summary();
    let out_meta = out.meta.summary();
    let profile_kept = |d: &Decoded, m: &MetadataSummary| m.icc || d.info.cicp.is_some();
    Ok(VerifyReport {
        width: out.info.width,
        height: out.info.height,
        bit_depth: out.info.bit_depth,
        channels: out.info.channels,
        alpha: out.info.alpha,
        icc: Kept { source: profile_kept(src, &src_meta), output: profile_kept(&out, &out_meta) },
        icc_identical: match (&encoded.meta.icc, &out.meta.icc) {
            (Some(a), Some(b)) => color::equivalent(a, b),
            (a, b) => a == b,
        },
        icc_description: out_meta.icc_description,
        exif: Kept { source: src_meta.exif, output: out_meta.exif },
        xmp: Kept { source: src_meta.xmp, output: out_meta.xmp },
        gps: Kept { source: src_meta.gps, output: out_meta.gps },
        pixels_identical: identical,
        psnr,
        decoder: out.info.decoder,
        frames: src.info.animated.then_some([src.info.frames, out.info.frames]),
    })
}

/// Compare two images at `bits` precision: (identical, PSNR in dB when not identical).
pub fn compare(a: &DynamicImage, b: &DynamicImage, bits: u8) -> (bool, Option<f64>) {
    if a.dimensions() != b.dimensions() {
        return (false, Some(0.0));
    }
    let channels = if a.color().has_alpha() || b.color().has_alpha() { 4 } else { 3 };
    let (av, bv) = if channels == 4 {
        (a.to_rgba16().into_raw(), b.to_rgba16().into_raw())
    } else {
        (a.to_rgb16().into_raw(), b.to_rgb16().into_raw())
    };
    let bits = bits.clamp(1, 16) as u32;
    let max = ((1u32 << bits) - 1) as f64;
    let q = |v: u16| ((v as u32 * ((1 << bits) - 1) + 32767) / 65535) as i64;
    let mut se = 0f64;
    let mut identical = true;
    for (&x, &y) in av.iter().zip(&bv) {
        let d = q(x) - q(y);
        if d != 0 {
            identical = false;
            se += (d * d) as f64;
        }
    }
    if identical {
        return (true, None);
    }
    let mse = se / av.len() as f64;
    (false, Some(10.0 * (max * max / mse).log10()))
}

/// Resolve the output path for `source` according to the naming template and conflict policy.
/// `Ok(None)` means skip.
/// Where an output goes, and whether writing it may replace an existing file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub path: PathBuf,
    pub replace: bool,
}

/// Pick the output path. `claimed` holds paths that sibling items of the same batch have already
/// taken: those are never reused, whatever the conflict policy, because "replace" means replacing
/// a file that was there before, not one this batch just wrote.
pub fn output_path(
    source: &Path,
    info: &SourceInfo,
    s: &ConvertSettings,
    o: &OutputSettings,
    claimed: &Mutex<HashSet<PathBuf>>,
) -> Result<Option<Target>> {
    // One page of a document gets the page number in its name: "report-p3".
    let (file, page) = codecs::split_page(source);
    let source = file.as_path();
    let base = source.file_stem().and_then(|s| s.to_str()).unwrap_or("image");
    let stem_owned = match page {
        Some(p) => format!("{base}-p{p}"),
        None => base.to_string(),
    };
    let stem = stem_owned.as_str();
    let spec = registry::spec(s.format);
    let mut name = o
        .template
        .replace("{name}", stem)
        .replace("{w}", &info.width.to_string())
        .replace("{h}", &info.height.to_string())
        .replace("{format}", spec.extensions[0]);
    // Never let a template escape the destination folder.
    name = name.replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_");
    if name.trim().is_empty() {
        name = stem.to_string();
    }
    let dir = o.dir.clone().unwrap_or_else(|| source.parent().map(Path::to_path_buf).unwrap_or_default());
    let ext = spec.extensions[0];
    let candidate = dir.join(format!("{name}.{ext}"));

    let same_as_source = |p: &Path| match (fs::canonicalize(p), fs::canonicalize(source)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };

    let mut claimed = claimed.lock().unwrap_or_else(|e| e.into_inner());
    let on_disk = candidate.exists();
    if !claimed.contains(&candidate) {
        let replace = match (on_disk, o.conflict) {
            (false, _) => Some(false),
            (true, Conflict::Skip) => return Ok(None),
            (true, Conflict::Overwrite) if same_as_source(&candidate) => {
                return Err(Error::WouldOverwriteSource(candidate));
            }
            (true, Conflict::Overwrite) => Some(true),
            (true, Conflict::Rename) => None,
        };
        if let Some(replace) = replace {
            claimed.insert(candidate.clone());
            return Ok(Some(Target { path: candidate, replace }));
        }
    }
    // Rename policy, or a sibling in this batch already took the name.
    for i in 1..10_000 {
        let p = dir.join(format!("{name} ({i}).{ext}"));
        if !p.exists() && !claimed.contains(&p) {
            claimed.insert(p.clone());
            return Ok(Some(Target { path: p, replace: false }));
        }
    }
    Err(Error::Exists(candidate))
}

/// Write via a temporary file in the same folder, so a crash or a full disk never leaves a
/// truncated image under the final name. Unless `replace` is set, the final step refuses to
/// clobber a file that appeared in the meantime (a hard link fails if the name exists).
fn write_atomic(target: &Target, bytes: &[u8]) -> Result<()> {
    let path = &target.path;
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir).map_err(|source| Error::Write { path: dir.to_path_buf(), source })?;
    let tmp = dir.join(format!(".{}.pictotoy-tmp", path.file_name().and_then(|n| n.to_str()).unwrap_or("out")));
    // A watched folder mustn't pick up what we save into it.
    crate::watch::wrote(path);
    fs::write(&tmp, bytes).map_err(|source| Error::Write { path: tmp.clone(), source })?;
    let committed = if target.replace {
        fs::rename(&tmp, path)
    } else {
        match fs::hard_link(&tmp, path) {
            Ok(()) => fs::remove_file(&tmp).or(Ok(())),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(e),
            // File systems without hard links (FAT, some network shares): check, then rename.
            Err(_) if path.exists() => Err(io::ErrorKind::AlreadyExists.into()),
            Err(_) => fs::rename(&tmp, path),
        }
    };
    committed.map_err(|source| {
        let _ = fs::remove_file(&tmp);
        if source.kind() == io::ErrorKind::AlreadyExists {
            Error::Exists(path.clone())
        } else {
            Error::Write { path: path.clone(), source }
        }
    })
}

pub fn read(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).map_err(|source| Error::Read { path: path.to_path_buf(), source })
}

/// The steps of one conversion, reported as progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    Reading,
    Decoding,
    /// Finding faces and retouching skin.
    Retouching,
    /// Applying a look.
    Grading,
    Upscaling,
    Encoding,
    Verifying,
    Writing,
}

impl Stage {
    /// Rough share of the work done when this stage starts. Encoding dominates, unless the
    /// conversion upscales: then upscaling does.
    pub fn progress(self, upscaling: bool) -> f32 {
        match (self, upscaling) {
            (Stage::Reading, _) => 0.02,
            (Stage::Decoding, _) => 0.1,
            (Stage::Retouching, _) => 0.11,
            (Stage::Grading, _) => 0.12,
            (Stage::Upscaling, _) => 0.15,
            (Stage::Encoding, false) => 0.3,
            (Stage::Encoding, true) => 0.75,
            (Stage::Verifying, false) => 0.8,
            (Stage::Verifying, true) => 0.9,
            (Stage::Writing, false) => 0.92,
            (Stage::Writing, true) => 0.96,
        }
    }

    /// Overall progress at `fraction` of the way through this stage.
    pub fn progress_at(self, fraction: f32, upscaling: bool) -> f32 {
        let next = match self {
            Stage::Reading => Stage::Decoding,
            Stage::Decoding => Stage::Retouching,
            Stage::Retouching => Stage::Grading,
            Stage::Grading => Stage::Upscaling,
            Stage::Upscaling => Stage::Encoding,
            Stage::Encoding => Stage::Verifying,
            Stage::Verifying => Stage::Writing,
            Stage::Writing => return 0.92 + 0.08 * fraction.clamp(0.0, 1.0),
        };
        let (a, b) = (self.progress(upscaling), next.progress(upscaling));
        a + (b - a).max(0.0) * fraction.clamp(0.0, 1.0)
    }
}

/// What a batch lends one conversion: a checkpoint called before each stage, and again during
/// long ones with how far they've got (0–1). It reports progress, waits while paused and returns
/// `Error::Cancelled` to stop. Also the batch's claimed outputs.
pub struct Context<'a> {
    pub checkpoint: &'a (dyn Fn(Stage, f32) -> Result<()> + Sync),
    pub claimed: &'a Mutex<HashSet<PathBuf>>,
}

/// Retouch skin as the settings ask: the given people, or every face found.
pub fn retouched(decoded: Decoded, s: &ConvertSettings, subjects: Option<&[Subject]>, starting: &dyn Fn() -> Result<()>) -> Result<Decoded> {
    let Some(r) = s.retouch.filter(|r| !r.is_neutral()) else { return Ok(decoded) };
    if !looks::supported(decoded.info.cicp) || !decoded.frames.is_empty() {
        return Ok(decoded);
    }
    starting()?;
    let found;
    let people = match subjects {
        Some(p) => p,
        None => {
            found = faces::detect(&decoded.image)?;
            &found[..]
        }
    };
    retouch::apply(decoded, &r, people)
}

pub fn convert(source: &Path, s: &ConvertSettings, o: &OutputSettings) -> Result<ConvertReport> {
    let claimed = Mutex::default();
    convert_in(source, s, o, &Context { checkpoint: &|_, _| Ok(()), claimed: &claimed }, None)
}

/// Convert one file. `subjects` are the people to retouch (when retouching is on); `None`
/// finds every face.
pub fn convert_in(source: &Path, s: &ConvertSettings, o: &OutputSettings, cx: &Context, subjects: Option<&[Subject]>) -> Result<ConvertReport> {
    let started = Instant::now();
    (cx.checkpoint)(Stage::Reading, 0.0)?;
    let (file, _) = codecs::split_page(source);
    let bytes = read(&file)?;
    (cx.checkpoint)(Stage::Decoding, 0.0)?;
    let (_, page) = codecs::split_page(source);
    let opts = codecs::DecodeOptions { hint: registry::from_extension(&file), page: page.map_or(0, |p| p - 1) };
    let decoded = codecs::decode_with(&bytes, &opts)?;
    let inspection = inspect_decoded(&decoded, &bytes);
    let warnings = plan(&inspection, s);
    if let Some(block) = warnings.iter().find(|w| w.severity == Severity::Block) {
        return Err(Error::encode(s.format, &block.message));
    }

    // Each file's name, for the size it will have, taken before any time is spent.
    let main = output_path(source, &sized(&decoded.info, s), s, o, cx.claimed)?;
    let mut versions = Vec::new();
    for v in &s.variants {
        let mut vs = v.settings(s);
        // A smaller version isn't upscaled only to be shrunk again.
        if let (Some(max), Some(_)) = (vs.max_edge, vs.upscale.as_ref()) {
            let plain = sized(&decoded.info, &ConvertSettings { upscale: None, max_edge: None, ..vs.clone() });
            if max <= plain.width.max(plain.height) {
                vs.upscale = None;
            }
        }
        let vw = plan(&inspection, &vs);
        let target = if vw.iter().any(|w| w.severity == Severity::Block) {
            None
        } else {
            output_path(source, &sized(&decoded.info, &vs), &vs, &v.template(o), cx.claimed)?
        };
        versions.push((v, vs, vw, target));
    }
    let report = |output: Option<PathBuf>, bytes_out: usize, verify: Option<VerifyReport>, variants: Vec<VariantReport>| ConvertReport {
        source: source.to_path_buf(),
        output,
        bytes_in: bytes.len() as u64,
        bytes_out: bytes_out as u64,
        warnings: warnings.clone(),
        verify,
        elapsed_ms: started.elapsed().as_millis() as u64,
        variants,
    };
    let version_report = |v: &Variant, vw: Vec<Warning>| VariantReport {
        suffix: v.suffix.clone(),
        format: v.format,
        output: None,
        bytes_out: 0,
        warnings: vw,
        verify: None,
    };
    let release = |t: &Target| {
        cx.claimed.lock().unwrap_or_else(|e| e.into_inner()).remove(&t.path);
    };
    if main.is_none() && versions.iter().all(|(.., t)| t.is_none()) {
        let variants = versions.into_iter().map(|(v, _, vw, _)| version_report(v, vw)).collect();
        return Ok(report(None, 0, None, variants));
    }

    // Retouched once; then each file is framed, graded, sized and saved from that.
    let retouched = retouched(decoded, s, subjects, &|| (cx.checkpoint)(Stage::Retouching, 0.0)).inspect_err(|_| {
        main.iter().for_each(release);
        versions.iter().filter_map(|(.., t)| t.as_ref()).for_each(release);
    })?;
    let todo = usize::from(main.is_some()) + versions.iter().filter(|(.., t)| t.is_some()).count();
    let mut shared = Some(retouched);
    let mut done = 0;
    let mut next = || {
        done += 1;
        if done == todo { shared.take().expect("one per file") } else { shared.clone().expect("one per file") }
    };

    let (output, bytes_out, verify) = match &main {
        Some(target) => match save(next(), s, target, cx, source) {
            Ok((len, verify)) => (Some(target.path.clone()), len, verify),
            Err(e) => {
                release(target);
                versions.iter().filter_map(|(.., t)| t.as_ref()).for_each(release);
                return Err(e);
            }
        },
        None => (None, 0, None),
    };
    let mut variants = Vec::new();
    let mut versions = versions.into_iter();
    while let Some((v, vs, mut vw, target)) = versions.next() {
        let Some(target) = target else {
            variants.push(version_report(v, vw));
            continue;
        };
        match save(next(), &vs, &target, cx, source) {
            Ok((len, verify)) => variants.push(VariantReport { output: Some(target.path), bytes_out: len as u64, verify, ..version_report(v, vw) }),
            Err(Error::Cancelled) => {
                release(&target);
                versions.filter_map(|(.., t)| t).for_each(|t| release(&t));
                return Err(Error::Cancelled);
            }
            Err(e) => {
                release(&target);
                vw.push(warn("variantFailed", Severity::Warn, format!("The {} version wasn't saved: {e}", v.suffix), None));
                variants.push(version_report(v, vw));
            }
        }
    }
    Ok(report(output, bytes_out, verify, variants))
}

/// The size a photo will be saved at with `s` (framed, upscaled, limited).
fn sized(info: &SourceInfo, s: &ConvertSettings) -> SourceInfo {
    let keeps_animation = registry::spec(s.format).animation;
    let mut sized = info.clone();
    if let Some(f) = active_frame(s, info, keeps_animation) {
        (sized.width, sized.height) = frame::resolve(&f, sized.width, sized.height, &[]).out;
    }
    if let Some(u) = s.upscale.as_ref().filter(|_| !(keeps_animation && info.animated)) {
        sized.width *= u.factor();
        sized.height *= u.factor();
    }
    if let Some(max) = s.max_edge.filter(|_| !(keeps_animation && info.animated)) {
        (sized.width, sized.height) = upscale::fit_size(sized.width, sized.height, max);
    }
    sized
}

/// A retouched photo framed, graded, sized, encoded, checked and written to `target` as `s`
/// asks. Returns the bytes written and the check.
fn save(decoded: Decoded, s: &ConvertSettings, target: &Target, cx: &Context, source: &Path) -> Result<(usize, Option<VerifyReport>)> {
    let keeps_animation = registry::spec(s.format).animation;
    // Everyone found counts for framing, retouched or not.
    let decoded = framed(decoded, s, &|| faces::detect_file(source))?;
    let decoded = match s.look.filter(|l| l.strength > 0) {
        Some(look) => {
            (cx.checkpoint)(Stage::Grading, 0.0)?;
            looks::apply(decoded, &look)?
        }
        None => decoded,
    };
    let decoded = if s.upscale.is_some() || s.max_edge.is_some() {
        (cx.checkpoint)(Stage::Upscaling, 0.0)?;
        let progress = |f: f32| (cx.checkpoint)(Stage::Upscaling, f);
        upscale::apply_all(decoded, s.upscale.as_ref(), s.max_edge, keeps_animation, &progress)?
    } else {
        decoded
    };
    (cx.checkpoint)(Stage::Encoding, 0.0)?;
    let encoded = encode(&decoded, s)?;
    let verify = if s.verify {
        (cx.checkpoint)(Stage::Verifying, 0.0)?;
        Some(verify(&encoded, &decoded, s.format)?)
    } else {
        None
    };
    (cx.checkpoint)(Stage::Writing, 0.0)?;
    write_atomic(target, &encoded.bytes)?;
    Ok((encoded.bytes.len(), verify))
}
