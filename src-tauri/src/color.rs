//! Color profiles. Pictotoy never strips a profile and assumes sRGB: profiles are carried
//! through unchanged, and when a source signals color with CICP/nclx codes instead of an ICC
//! profile (common in AVIF/HEIF), an equivalent ICC profile is synthesized with Little CMS.

use lcms2::{CIExyY, CIExyYTRIPLE, Locale, MLU, Profile, Tag, TagSignature, ToneCurve};
use serde::Serialize;

use crate::error::{Error, Result};

/// CICP (ITU-T H.273) color description, as carried in an AVIF/HEIF `nclx` box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cicp {
    pub primaries: u16,
    pub transfer: u16,
    pub matrix: u16,
    pub full_range: bool,
}

impl Cicp {
    pub const TRANSFER_PQ: u16 = 16;
    pub const TRANSFER_HLG: u16 = 18;

    /// HDR transfer functions that an SDR target cannot represent.
    pub fn hdr_transfer(&self) -> Option<&'static str> {
        match self.transfer {
            Self::TRANSFER_PQ => Some("PQ (HDR10)"),
            Self::TRANSFER_HLG => Some("HLG"),
            _ => None,
        }
    }
}

fn xy(x: f64, y: f64) -> CIExyY {
    CIExyY { x, y, Y: 1.0 }
}

fn primaries(code: u16) -> Option<(CIExyYTRIPLE, &'static str)> {
    let triple = |r: (f64, f64), g: (f64, f64), b: (f64, f64)| CIExyYTRIPLE {
        Red: xy(r.0, r.1),
        Green: xy(g.0, g.1),
        Blue: xy(b.0, b.1),
    };
    Some(match code {
        // 2 = unspecified: HEIF/MIAF define the default as BT.709/sRGB primaries.
        1 | 2 => (triple((0.64, 0.33), (0.30, 0.60), (0.15, 0.06)), "BT.709"),
        9 => (triple((0.708, 0.292), (0.170, 0.797), (0.131, 0.046)), "BT.2020"),
        12 => (triple((0.680, 0.320), (0.265, 0.690), (0.150, 0.060)), "Display P3"),
        _ => return None,
    })
}

fn transfer(code: u16) -> Option<(ToneCurve, &'static str)> {
    Some(match code {
        // 2 = unspecified: MIAF default is the sRGB transfer function.
        13 | 2 => {
            (ToneCurve::new_parametric(4, &[2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.04045]).ok()?, "sRGB")
        }
        1 | 6 | 14 | 15 => {
            (ToneCurve::new_parametric(4, &[1.0 / 0.45, 1.0 / 1.099, 0.099 / 1.099, 1.0 / 4.5, 0.081]).ok()?, "BT.709")
        }
        8 => (ToneCurve::new(1.0), "linear"),
        4 => (ToneCurve::new(2.2), "gamma 2.2"),
        5 => (ToneCurve::new(2.8), "gamma 2.8"),
        _ => return None,
    })
}

/// Build an ICC profile equivalent to a CICP description. `Ok(None)` if the combination has
/// no ICC equivalent (e.g. HDR transfer functions), which the planner reports to the user.
pub fn icc_from_cicp(cicp: Cicp) -> Result<Option<Vec<u8>>> {
    let (Some((prims, prim_name)), Some((curve, trc_name))) = (primaries(cicp.primaries), transfer(cicp.transfer))
    else {
        return Ok(None);
    };
    let d65 = xy(0.3127, 0.3290);
    let mut profile =
        Profile::new_rgb(&d65, &prims, &[&curve, &curve, &curve]).map_err(|e| Error::Color(e.to_string()))?;
    set_description(&mut profile, &format!("{prim_name} ({trc_name})"));
    profile.icc().map(Some).map_err(|e| Error::Color(e.to_string()))
}

fn set_description(profile: &mut Profile, text: &str) {
    let mut mlu = MLU::new(1);
    mlu.set_text(text, Locale::none());
    profile.write_tag(TagSignature::ProfileDescriptionTag, Tag::MLU(&mlu));
}

/// The 4-character color space of an ICC profile: `RGB `, `GRAY`, `CMYK`, …
pub fn icc_color_space(icc: &[u8]) -> Option<[u8; 4]> {
    icc.get(16..20)?.try_into().ok()
}

/// For a grayscale ICC profile, build the RGB profile that renders R=G=B pixels identically:
/// the gray tone curve on all three channels. Neutral colors in any RGB primaries map onto the
/// white point, so this is an exact equivalent, not an approximation.
pub fn gray_icc_to_rgb(icc: &[u8]) -> Result<Vec<u8>> {
    let gray = Profile::new_icc(icc).map_err(|e| Error::Color(e.to_string()))?;
    let Tag::ToneCurve(curve) = gray.read_tag(TagSignature::GrayTRCTag) else {
        return Err(Error::Color("grayscale profile has no tone curve".into()));
    };
    let curve: ToneCurve = curve.to_owned();
    let (prims, _) = primaries(1).unwrap();
    let mut rgb = Profile::new_rgb(&xy(0.3127, 0.3290), &prims, &[&curve, &curve, &curve])
        .map_err(|e| Error::Color(e.to_string()))?;
    let name = icc_description(icc).unwrap_or_else(|| "Gray".into());
    set_description(&mut rgb, &format!("{name} (as RGB)"));
    rgb.icc().map_err(|e| Error::Color(e.to_string()))
}

/// The profile's human-readable name (`desc` tag), for v2 (`desc`) and v4 (`mluc`) profiles.
pub fn icc_description(icc: &[u8]) -> Option<String> {
    let be32 =
        |at: usize| -> Option<usize> { Some(u32::from_be_bytes(icc.get(at..at + 4)?.try_into().ok()?) as usize) };
    let count = be32(128)?;
    for i in 0..count.min(256) {
        let at = 132 + i * 12;
        if icc.get(at..at + 4)? != b"desc" {
            continue;
        }
        let (off, size) = (be32(at + 4)?, be32(at + 8)?);
        let tag = icc.get(off..off.checked_add(size)?)?;
        return match tag.get(..4)? {
            b"desc" => {
                let len = u32::from_be_bytes(tag.get(8..12)?.try_into().ok()?) as usize;
                let text = tag.get(12..12 + len)?;
                let text = text.split(|&b| b == 0).next()?;
                Some(String::from_utf8_lossy(text).trim().to_string()).filter(|s| !s.is_empty())
            }
            b"mluc" => {
                // First record: language, country, length, offset (from tag start).
                let len = u32::from_be_bytes(tag.get(20..24)?.try_into().ok()?) as usize;
                let off = u32::from_be_bytes(tag.get(24..28)?.try_into().ok()?) as usize;
                let units: Vec<u16> =
                    tag.get(off..off + len)?.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
                Some(String::from_utf16_lossy(&units).trim_end_matches('\0').trim().to_string())
                    .filter(|s| !s.is_empty())
            }
            _ => None,
        };
    }
    None
}

/// Whether a profile is (a variant of) sRGB, by its name. Converting between near-identical
/// sRGB profiles would only add rounding noise, so these pass through untouched.
pub fn is_srgb(icc: &[u8]) -> bool {
    icc_color_space(icc) == Some(*b"RGB ") && icc_description(icc).is_some_and(|d| is_srgb_name(&d))
}

/// "sRGB IEC61966-2.1", "sRGB built-in", … but not "Display P3 (sRGB)" (a P3 profile with the
/// sRGB curve) or linear variants.
pub fn is_srgb_name(description: &str) -> bool {
    let d = description.trim().to_ascii_lowercase();
    d.starts_with("srgb") && !d.contains("linear")
}

/// The profile describing a source's pixels: its ICC, else one synthesized from CICP. `None`
/// means sRGB (untagged images are sRGB by convention, which is the only assumption we make).
pub fn source_profile(icc: Option<&[u8]>, cicp: Option<Cicp>) -> Result<Option<Vec<u8>>> {
    Ok(match icc {
        Some(icc) if icc_color_space(icc) == Some(*b"GRAY") => Some(gray_icc_to_rgb(icc)?),
        Some(icc) if is_srgb(icc) => None,
        Some(icc) => Some(icc.to_vec()),
        None => match cicp {
            // BT.709 primaries with the sRGB curve is sRGB.
            Some(Cicp { primaries: 1 | 2, transfer: 13 | 2, .. }) | None => None,
            Some(c) => icc_from_cicp(c)?,
        },
    })
}

/// Linear-light BT.709 (scRGB without the offset): OpenEXR's default meaning.
pub fn linear_709_profile() -> Result<Profile> {
    let icc = icc_from_cicp(Cicp { primaries: 1, transfer: 8, matrix: 0, full_range: true })?
        .ok_or_else(|| Error::Color("no linear profile".into()))?;
    Profile::new_icc(&icc).map_err(|e| Error::Color(e.to_string()))
}

/// Convert float RGBA pixels between profiles (unbounded: out-of-gamut values survive).
pub fn transform_rgba_f32(pixels: &mut [[f32; 4]], from: &Profile, to: &Profile) -> Result<()> {
    use lcms2::{DisallowCache, Flags, GlobalContext, Intent, PixelFormat, Transform};
    use rayon::prelude::*;
    let t = Transform::<[f32; 4], [f32; 4], GlobalContext, DisallowCache>::new_flags_context(
        GlobalContext::new(),
        from,
        PixelFormat::RGBA_FLT,
        to,
        PixelFormat::RGBA_FLT,
        Intent::RelativeColorimetric,
        Flags::NO_CACHE | Flags::COPY_ALPHA,
    )
    .map_err(|e| Error::Color(e.to_string()))?;
    pixels.par_chunks_mut(1 << 14).for_each(|chunk| {
        let src = chunk.to_vec();
        t.transform_pixels(&src, chunk);
    });
    Ok(())
}

/// The sRGB transfer function (encode), applied to linear values; negatives mirror, values
/// above 1 extend the curve (they are clipped later, when stored as integers).
pub fn srgb_encode(v: f32) -> f32 {
    let a = v.abs();
    let e = if a <= 0.003_130_8 { a * 12.92 } else { 1.055 * a.powf(1.0 / 2.4) - 0.055 };
    e.copysign(v)
}

/// Whether two profiles render colors the same (within ΔE 0.5 on a grid of test colors),
/// e.g. an ICC profile and the equivalent one a codec synthesized from its own color encoding.
pub fn equivalent(a: &[u8], b: &[u8]) -> bool {
    if a == b {
        return true;
    }
    let (Ok(pa), Ok(pb)) = (Profile::new_icc(a), Profile::new_icc(b)) else { return false };
    if pa.color_space() != pb.color_space() {
        return false;
    }
    let gray = pa.color_space() == lcms2::ColorSpaceSignature::GrayData;
    let lab = Profile::new_lab4_context(lcms2::GlobalContext::new(), lcms2::CIExyY::d50()).ok();
    let Some(lab) = lab else { return false };
    let steps = [0u16, 8192, 21845, 43690, 65535];
    if gray {
        let input: Vec<u16> = steps.to_vec();
        let mk = |p: &Profile| {
            lcms2::Transform::<u16, [f64; 3]>::new(
                p,
                lcms2::PixelFormat::GRAY_16,
                &lab,
                lcms2::PixelFormat::Lab_DBL,
                lcms2::Intent::RelativeColorimetric,
            )
            .ok()
        };
        let (Some(ta), Some(tb)) = (mk(&pa), mk(&pb)) else { return false };
        let (mut oa, mut ob) = (vec![[0.0; 3]; input.len()], vec![[0.0; 3]; input.len()]);
        ta.transform_pixels(&input, &mut oa);
        tb.transform_pixels(&input, &mut ob);
        return oa.iter().zip(&ob).all(|(x, y)| delta_e(x, y) < 0.5);
    }
    let mut input: Vec<[u16; 3]> = Vec::new();
    for r in steps {
        for g in steps {
            for b in steps {
                input.push([r, g, b]);
            }
        }
    }
    let mk = |p: &Profile| {
        lcms2::Transform::<[u16; 3], [f64; 3]>::new(
            p,
            lcms2::PixelFormat::RGB_16,
            &lab,
            lcms2::PixelFormat::Lab_DBL,
            lcms2::Intent::RelativeColorimetric,
        )
        .ok()
    };
    let (Some(ta), Some(tb)) = (mk(&pa), mk(&pb)) else { return false };
    let (mut oa, mut ob) = (vec![[0.0; 3]; input.len()], vec![[0.0; 3]; input.len()]);
    ta.transform_pixels(&input, &mut oa);
    tb.transform_pixels(&input, &mut ob);
    oa.iter().zip(&ob).all(|(x, y)| delta_e(x, y) < 0.5)
}

fn delta_e(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

#[cfg(test)]
pub fn test_p3_icc() -> Vec<u8> {
    icc_from_cicp(Cicp { primaries: 12, transfer: 13, matrix: 6, full_range: true }).unwrap().unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthesizes_display_p3_from_cicp() {
        let icc = test_p3_icc();
        assert_eq!(icc_color_space(&icc), Some(*b"RGB "));
        assert_eq!(icc_description(&icc).as_deref(), Some("Display P3 (sRGB)"));
    }

    #[test]
    fn hdr_has_no_icc_equivalent() {
        let pq = Cicp { primaries: 9, transfer: Cicp::TRANSFER_PQ, matrix: 9, full_range: false };
        assert_eq!(icc_from_cicp(pq).unwrap(), None);
        assert_eq!(pq.hdr_transfer(), Some("PQ (HDR10)"));
    }

    #[test]
    fn reads_srgb_description() {
        let icc = Profile::new_srgb().icc().unwrap();
        assert!(icc_description(&icc).is_some());
    }

    #[test]
    fn gray_profile_becomes_equivalent_rgb() {
        let gray = Profile::new_gray(&xy(0.3127, 0.3290), &ToneCurve::new(2.2)).unwrap().icc().unwrap();
        let rgb = gray_icc_to_rgb(&gray).unwrap();
        assert_eq!(icc_color_space(&rgb), Some(*b"RGB "));
    }
}
