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
