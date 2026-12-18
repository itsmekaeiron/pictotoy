//! Seasonal color looks, inspired by the light and colors of Japan's seasons.
//!
//! A look is a color grade defined by a handful of parameters, not a lookup table: white balance
//! and exposure in linear light, then tone, chroma and hue adjustments in OKLab, which is
//! perceptually uniform, so a hue keeps its identity while it gets lighter or more saturated.
//!
//! - Pixels are graded at their own precision (8/16-bit, float) and returned in the same
//!   layout, color profile and bit depth. 8-bit output is dithered, so gradients don't band.
//! - The tone curve keeps black at black and white at white (unless a look fades them on
//!   purpose) and is strictly increasing, so tones never invert.
//! - Colors pushed outside the gamut are pulled back toward their own lightness, keeping hue,
//!   instead of being clipped channel by channel.
//! - Gray images get only the tonal part, and stay gray.
//! - Strength mixes the graded image with the original in linear light.

use std::f32::consts::PI;

use image::{DynamicImage, ImageBuffer, Luma, LumaA, Rgb, RgbImage, Rgba, RgbaImage};
use lcms2::Profile;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::{
    codecs::Decoded,
    color::{self, Cicp},
    error::{Error, Result},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LookId {
    Sakura,
    Hanagasumi,
    Shinryoku,
    Ajisai,
    Natsuzora,
    Hanabi,
    Momiji,
    Akibare,
    Yukigeshiki,
    FuyuNoAkari,
    Ume,
    Nanohana,
    Kosame,
    Hotaru,
    Umi,
    Yuuyake,
    Ichou,
    Tsukimi,
    Hatsuhinode,
    Sumie,
    /// A neutral starting point for the user's own grade: every control at rest.
    Custom,
}

/// The finished looks, grouped by season: the order of the look picker and of `previews`.
pub const ALL: [LookId; 20] = [
    LookId::Sakura,
    LookId::Hanagasumi,
    LookId::Ume,
    LookId::Nanohana,
    LookId::Shinryoku,
    LookId::Ajisai,
    LookId::Kosame,
    LookId::Hotaru,
    LookId::Natsuzora,
    LookId::Hanabi,
    LookId::Umi,
    LookId::Yuuyake,
    LookId::Momiji,
    LookId::Akibare,
    LookId::Ichou,
    LookId::Tsukimi,
    LookId::Yukigeshiki,
    LookId::FuyuNoAkari,
    LookId::Hatsuhinode,
    LookId::Sumie,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LookSettings {
    pub id: LookId,
    /// 0–100: how much of the look is applied.
    pub strength: u8,
    /// The user's edit of the look's controls; `None` uses the look as it comes.
    #[serde(default)]
    pub recipe: Option<Recipe>,
}

impl LookSettings {
    /// The grade to apply: the user's recipe, or the look's own.
    fn grade(&self) -> Grade {
        match &self.recipe {
            Some(r) => Grade::from_recipe(r),
            None => *self.id.grade(),
        }
    }
}

/// Selective-color slots in a recipe.
pub const MAX_BANDS: usize = 8;

/// A look broken down into the controls the user can edit, in whole slider units (so settings
/// compare and hash exactly). Out-of-range values are clamped when the grade is built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Recipe {
    /// Hundredths of a stop, −200…200.
    pub exposure: i16,
    /// Change of the tone curve's slope at middle gray, percent: −50…100.
    pub contrast: i16,
    /// Black lift, thousandths of OKLab lightness: 0…150.
    pub fade: i16,
    /// How far white is lowered, thousandths: 0…150.
    pub soften: i16,
    /// Cool (−100) … warm (100).
    pub temperature: i16,
    /// Green (−100) … magenta (100).
    pub tint: i16,
    /// Percent change: −100 (gray) … 100.
    pub saturation: i16,
    /// −100…100: extra color for muted colors, sparing skin.
    pub vibrance: i16,
    /// 0…100: color removed near white.
    pub clean_highlights: i16,
    pub shadows: ToneRecipe,
    pub highlights: ToneRecipe,
    pub bands: [BandRecipe; MAX_BANDS],
}

/// A tint for shadows or highlights.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToneRecipe {
    /// OKLab hue, degrees.
    pub hue: i16,
    /// Thousandths of OKLab chroma: 0…100.
    pub amount: i16,
}

/// One selective-color adjustment; a width of 0 marks an empty slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BandRecipe {
    /// Center hue (OKLab), degrees.
    pub hue: i16,
    /// Half-width, degrees: 0 (empty) or 10…120.
    pub width: i16,
    /// Hue rotation, degrees: −90…90.
    pub shift: i16,
    /// Percent change of chroma: −100…100.
    pub saturation: i16,
    /// Thousandths of OKLab lightness: −100…100.
    pub lightness: i16,
}

/// Every look's recipe, `ALL` in order and then Custom: what the editor starts from.
pub fn recipes() -> Vec<Recipe> {
    ALL.iter().chain([&LookId::Custom]).map(|id| id.grade().recipe()).collect()
}

impl LookId {
    pub fn name(self) -> &'static str {
        match self {
            LookId::Sakura => "Sakura",
            LookId::Hanagasumi => "Hanagasumi",
            LookId::Shinryoku => "Shinryoku",
            LookId::Ajisai => "Ajisai",
            LookId::Natsuzora => "Natsuzora",
            LookId::Hanabi => "Hanabi",
            LookId::Momiji => "Momiji",
            LookId::Akibare => "Akibare",
            LookId::Yukigeshiki => "Yukigeshiki",
            LookId::FuyuNoAkari => "Fuyu no Akari",
            LookId::Ume => "Ume",
            LookId::Nanohana => "Nanohana",
            LookId::Kosame => "Kosame",
            LookId::Hotaru => "Hotaru",
            LookId::Umi => "Umi",
            LookId::Yuuyake => "Yūyake",
            LookId::Ichou => "Ichō",
            LookId::Tsukimi => "Tsukimi",
            LookId::Hatsuhinode => "Hatsuhinode",
            LookId::Sumie => "Sumi-e",
            LookId::Custom => "Custom",
        }
    }

    fn grade(self) -> &'static Grade {
        match self {
            LookId::Sakura => &SAKURA,
            LookId::Hanagasumi => &HANAGASUMI,
            LookId::Shinryoku => &SHINRYOKU,
            LookId::Ajisai => &AJISAI,
            LookId::Natsuzora => &NATSUZORA,
            LookId::Hanabi => &HANABI,
            LookId::Momiji => &MOMIJI,
            LookId::Akibare => &AKIBARE,
            LookId::Yukigeshiki => &YUKIGESHIKI,
            LookId::FuyuNoAkari => &FUYU_NO_AKARI,
            LookId::Ume => &UME,
            LookId::Nanohana => &NANOHANA,
            LookId::Kosame => &KOSAME,
            LookId::Hotaru => &HOTARU,
            LookId::Umi => &UMI,
            LookId::Yuuyake => &YUUYAKE,
            LookId::Ichou => &ICHOU,
            LookId::Tsukimi => &TSUKIMI,
            LookId::Hatsuhinode => &HATSUHINODE,
            LookId::Sumie => &SUMIE,
            LookId::Custom => &CUSTOM,
        }
    }
}

/// A hue range to adjust. OKLab hue angles: red ≈ 25°, orange ≈ 55°, yellow ≈ 105°,
/// green ≈ 140°, cyan ≈ 195°, blue ≈ 260°, purple ≈ 305°, magenta/pink ≈ 340°.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Band {
    /// Center hue, degrees.
    hue: f32,
    /// Half-width, degrees: the weight falls smoothly to zero this far from the center.
    width: f32,
    /// Hue rotation, degrees.
    shift: f32,
    /// Chroma multiplier.
    chroma: f32,
    /// Lightness offset (OKLab L).
    light: f32,
}

const fn band(hue: f32, width: f32, shift: f32, chroma: f32, light: f32) -> Band {
    Band { hue, width, shift, chroma, light }
}

/// A tint added to shadows or highlights: hue (degrees) and amount (OKLab chroma).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Tint {
    hue: f32,
    amount: f32,
}

const fn tint(hue: f32, amount: f32) -> Tint {
    Tint { hue, amount }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Grade {
    /// Stops.
    exposure: f32,
    /// −1 (cool) … 1 (warm).
    temperature: f32,
    /// −1 (green) … 1 (magenta).
    tint: f32,
    /// Tone-curve slope at middle gray; 1 leaves contrast alone.
    contrast: f32,
    /// Black level (OKLab L): fades the blacks.
    lift: f32,
    /// How far white is lowered (OKLab L), with a gentle shoulder. Under 1/3.
    matte: f32,
    /// Chroma multiplier.
    saturation: f32,
    /// Extra chroma for muted colors, sparing saturated colors and skin.
    vibrance: f32,
    /// Chroma removed near white, so highlights stay clean.
    highlight_desaturation: f32,
    shadows: Tint,
    highlights: Tint,
    /// Selective color; empty slots have a width of 0.
    bands: [Band; MAX_BANDS],
}

/// Fill the band slots from a list (at most `MAX_BANDS`).
const fn bands(list: &[Band]) -> [Band; MAX_BANDS] {
    let mut out = [band(0.0, 0.0, 0.0, 1.0, 0.0); MAX_BANDS];
    let mut i = 0;
    while i < list.len() {
        out[i] = list[i];
        i += 1;
    }
    out
}

/// The identity grade: the tests run it to prove the color paths add nothing.
const NEUTRAL: Grade = Grade {
    exposure: 0.0,
    temperature: 0.0,
    tint: 0.0,
    contrast: 1.0,
    lift: 0.0,
    matte: 0.0,
    saturation: 1.0,
    vibrance: 0.0,
    highlight_desaturation: 0.0,
    shadows: tint(0.0, 0.0),
    highlights: tint(0.0, 0.0),
    bands: bands(&[]),
};

// ---- The looks. Spring 春.

/// 桜: cherry blossoms. Airy and bright, blossoms pushed from magenta toward soft pink, gentle
/// contrast, a breath of pink in the highlights and calm greens.
const SAKURA: Grade = Grade {
    exposure: 0.15,
    temperature: 0.02,
    tint: 0.22,
    contrast: 0.9,
    lift: 0.04,
    matte: 0.03,
    saturation: 0.96,
    vibrance: 0.2,
    highlight_desaturation: 0.2,
    shadows: tint(280.0, 0.02),
    highlights: tint(355.0, 0.022),
    bands: bands(&[
        band(345.0, 45.0, 6.0, 1.25, 0.03),
        band(20.0, 25.0, 6.0, 0.95, 0.01),
        band(135.0, 45.0, 10.0, 0.78, 0.015),
        band(245.0, 40.0, 0.0, 0.9, 0.02),
    ]),
};

/// 花霞: the spring haze of blossoms seen from afar. Soft, low-contrast pastels with lifted
/// blacks and pale, slightly cool highlights.
const HANAGASUMI: Grade = Grade {
    exposure: 0.2,
    temperature: -0.04,
    tint: 0.1,
    contrast: 0.8,
    lift: 0.08,
    matte: 0.07,
    saturation: 0.8,
    vibrance: 0.12,
    highlight_desaturation: 0.3,
    shadows: tint(290.0, 0.022),
    highlights: tint(335.0, 0.014),
    bands: bands(&[
        band(345.0, 50.0, 4.0, 1.15, 0.03),
        band(135.0, 50.0, 8.0, 0.8, 0.02),
        band(240.0, 45.0, 0.0, 0.85, 0.02),
    ]),
};

// ---- Early summer and the rainy season 初夏・梅雨.

/// 新緑: fresh May greens. Clear and luminous, young leaves brightened toward a vivid yellow-
/// green, skies clean, a little crispness.
const SHINRYOKU: Grade = Grade {
    exposure: 0.1,
    temperature: 0.04,
    tint: -0.08,
    contrast: 1.06,
    lift: 0.0,
    matte: 0.0,
    saturation: 1.04,
    vibrance: 0.25,
    highlight_desaturation: 0.2,
    shadows: tint(175.0, 0.014),
    highlights: tint(105.0, 0.012),
    bands: bands(&[
        band(130.0, 45.0, -10.0, 1.3, 0.04),
        band(100.0, 25.0, -4.0, 1.1, 0.02),
        band(235.0, 40.0, -4.0, 1.08, 0.0),
    ]),
};

/// 紫陽花: hydrangeas in the June rain. Cool, moody and damp: blues and violets deepened,
/// greens dark and rich, teal shadows, restrained warmth.
const AJISAI: Grade = Grade {
    exposure: -0.12,
    temperature: -0.34,
    tint: 0.1,
    contrast: 1.0,
    lift: 0.03,
    matte: 0.05,
    saturation: 0.9,
    vibrance: 0.15,
    highlight_desaturation: 0.3,
    shadows: tint(205.0, 0.035),
    highlights: tint(285.0, 0.014),
    bands: bands(&[
        band(290.0, 32.0, 6.0, 1.25, -0.02),
        band(250.0, 30.0, 0.0, 1.08, -0.01),
        band(320.0, 30.0, -6.0, 1.15, 0.0),
        band(140.0, 40.0, 18.0, 0.85, -0.04),
        band(55.0, 35.0, 0.0, 0.85, 0.0),
    ]),
};

// ---- Summer 夏.

/// 夏空: the deep blue summer sky over the sea. Bright and clear, deeper blues leaning cyan,
/// turquoise water, crisp contrast, sunny warmth on skin.
const NATSUZORA: Grade = Grade {
    exposure: 0.06,
    temperature: 0.0,
    tint: 0.0,
    contrast: 1.15,
    lift: 0.0,
    matte: 0.0,
    saturation: 1.08,
    vibrance: 0.3,
    highlight_desaturation: 0.2,
    shadows: tint(245.0, 0.018),
    highlights: tint(215.0, 0.008),
    bands: bands(&[
        band(255.0, 35.0, -8.0, 1.3, -0.035),
        band(205.0, 30.0, -6.0, 1.25, 0.01),
        band(140.0, 40.0, 4.0, 1.06, 0.0),
        band(60.0, 30.0, 0.0, 1.05, 0.01),
    ]),
};

/// 花火: a summer night of fireworks and festival lanterns. Deep blue-black shadows, glowing
/// amber and red lights, rich saturation.
const HANABI: Grade = Grade {
    exposure: -0.2,
    temperature: 0.0,
    tint: 0.06,
    contrast: 1.2,
    lift: 0.0,
    matte: 0.0,
    saturation: 1.1,
    vibrance: 0.15,
    highlight_desaturation: 0.1,
    shadows: tint(265.0, 0.05),
    highlights: tint(65.0, 0.03),
    bands: bands(&[
        band(45.0, 35.0, 4.0, 1.22, 0.03),
        band(20.0, 25.0, 0.0, 1.15, 0.0),
        band(330.0, 30.0, 0.0, 1.15, 0.0),
        band(260.0, 40.0, 4.0, 1.15, -0.03),
        band(140.0, 40.0, 10.0, 0.8, -0.02),
    ]),
};

// ---- Autumn 秋.

/// 紅葉: autumn leaves. Maple reds and ginkgo golds made rich and glowing, greens turned toward
/// olive, warm light, a full-bodied tone.
const MOMIJI: Grade = Grade {
    exposure: 0.0,
    temperature: 0.26,
    tint: 0.05,
    contrast: 1.1,
    lift: 0.015,
    matte: 0.02,
    saturation: 1.03,
    vibrance: 0.15,
    highlight_desaturation: 0.2,
    shadows: tint(30.0, 0.02),
    highlights: tint(75.0, 0.018),
    bands: bands(&[
        band(30.0, 30.0, -4.0, 1.3, 0.0),
        band(60.0, 25.0, -4.0, 1.22, 0.01),
        band(95.0, 25.0, -6.0, 1.18, 0.02),
        band(140.0, 40.0, -24.0, 0.7, -0.02),
        band(230.0, 40.0, 0.0, 0.85, 0.0),
    ]),
};

/// 秋晴れ: a clear autumn day. Golden, low-angled light and mellow contrast, warm highlights
/// over cooler shadows, gently muted greens.
const AKIBARE: Grade = Grade {
    exposure: 0.04,
    temperature: 0.3,
    tint: 0.02,
    contrast: 0.97,
    lift: 0.03,
    matte: 0.05,
    saturation: 0.92,
    vibrance: 0.12,
    highlight_desaturation: 0.2,
    shadows: tint(235.0, 0.022),
    highlights: tint(80.0, 0.03),
    bands: bands(&[
        band(75.0, 35.0, -4.0, 1.15, 0.015),
        band(140.0, 45.0, -14.0, 0.8, 0.0),
        band(250.0, 40.0, 4.0, 0.95, 0.0),
    ]),
};

// ---- Winter 冬.

/// 雪景色: a snowscape. Clean, bright whites kept neutral, cool blue shadows, quiet desaturated
/// colors, crisp but soft.
const YUKIGESHIKI: Grade = Grade {
    exposure: 0.15,
    temperature: -0.3,
    tint: 0.0,
    contrast: 1.06,
    lift: 0.0,
    matte: 0.0,
    saturation: 0.75,
    vibrance: 0.08,
    highlight_desaturation: 0.45,
    shadows: tint(255.0, 0.045),
    highlights: tint(235.0, 0.01),
    bands: bands(&[
        band(250.0, 45.0, -6.0, 1.1, 0.0),
        band(30.0, 30.0, 0.0, 1.08, 0.0),
        band(140.0, 45.0, 10.0, 0.7, 0.0),
    ]),
};

/// 冬の灯: winter illuminations and warm windows on long nights. Warm, glowing lights against
/// cool blue shadows, deep contrast.
const FUYU_NO_AKARI: Grade = Grade {
    exposure: -0.1,
    temperature: -0.06,
    tint: 0.0,
    contrast: 1.14,
    lift: 0.01,
    matte: 0.02,
    saturation: 1.02,
    vibrance: 0.12,
    highlight_desaturation: 0.15,
    shadows: tint(245.0, 0.048),
    highlights: tint(70.0, 0.04),
    bands: bands(&[
        band(60.0, 35.0, -4.0, 1.2, 0.03),
        band(25.0, 25.0, 0.0, 1.12, 0.0),
        band(250.0, 40.0, 0.0, 1.1, -0.03),
        band(140.0, 40.0, 6.0, 0.8, 0.0),
    ]),
};

// ---- More of spring 春.

/// 梅: plum blossoms in the cold air of early spring. Crisp and slightly cool, blossoms a
/// deep magenta-pink, greens held back, clean whites.
const UME: Grade = Grade {
    exposure: 0.08,
    temperature: -0.08,
    tint: 0.12,
    contrast: 1.04,
    lift: 0.01,
    matte: 0.02,
    saturation: 0.95,
    vibrance: 0.18,
    highlight_desaturation: 0.3,
    shadows: tint(270.0, 0.02),
    highlights: tint(350.0, 0.016),
    bands: bands(&[
        band(345.0, 40.0, -6.0, 1.3, 0.0),
        band(20.0, 25.0, -4.0, 1.1, 0.0),
        band(140.0, 45.0, 6.0, 0.8, 0.0),
        band(250.0, 40.0, 0.0, 0.95, 0.0),
    ]),
};

/// 菜の花: rapeseed fields in bloom. Sunny and warm, yellows vivid and luminous, fresh
/// yellow-greens under a clear blue sky.
const NANOHANA: Grade = Grade {
    exposure: 0.12,
    temperature: 0.14,
    tint: -0.04,
    contrast: 1.06,
    lift: 0.01,
    matte: 0.02,
    saturation: 1.05,
    vibrance: 0.25,
    highlight_desaturation: 0.2,
    shadows: tint(200.0, 0.012),
    highlights: tint(95.0, 0.02),
    bands: bands(&[
        band(100.0, 30.0, -6.0, 1.3, 0.03),
        band(135.0, 35.0, -10.0, 1.1, 0.02),
        band(255.0, 40.0, -4.0, 1.12, -0.02),
    ]),
};

// ---- More of the rainy season 梅雨.

/// 小雨: a light rain. Soft and gray-teal, low contrast, quiet colors and damp, cool air.
const KOSAME: Grade = Grade {
    exposure: 0.05,
    temperature: -0.18,
    tint: -0.04,
    contrast: 0.88,
    lift: 0.05,
    matte: 0.06,
    saturation: 0.78,
    vibrance: 0.1,
    highlight_desaturation: 0.35,
    shadows: tint(195.0, 0.03),
    highlights: tint(210.0, 0.012),
    bands: bands(&[
        band(140.0, 45.0, 12.0, 0.9, 0.0),
        band(240.0, 40.0, -6.0, 0.9, 0.0),
        band(55.0, 30.0, 0.0, 0.85, 0.0),
    ]),
};

/// 蛍: fireflies over a stream at dusk. Dark teal night, small yellow-green glows,
/// deep contrast.
const HOTARU: Grade = Grade {
    exposure: -0.25,
    temperature: -0.12,
    tint: -0.06,
    contrast: 1.15,
    lift: 0.01,
    matte: 0.0,
    saturation: 1.0,
    vibrance: 0.15,
    highlight_desaturation: 0.1,
    shadows: tint(215.0, 0.05),
    highlights: tint(110.0, 0.04),
    bands: bands(&[
        band(100.0, 35.0, 8.0, 1.3, 0.04),
        band(140.0, 40.0, 12.0, 0.95, -0.03),
        band(55.0, 30.0, 10.0, 1.1, 0.0),
        band(255.0, 40.0, -10.0, 1.1, -0.02),
    ]),
};

// ---- More of summer 夏.

/// 海: the summer sea. Turquoise water and sun-bleached sand, airy and bright.
const UMI: Grade = Grade {
    exposure: 0.12,
    temperature: 0.06,
    tint: -0.02,
    contrast: 1.0,
    lift: 0.02,
    matte: 0.03,
    saturation: 1.02,
    vibrance: 0.3,
    highlight_desaturation: 0.25,
    shadows: tint(215.0, 0.02),
    highlights: tint(85.0, 0.012),
    bands: bands(&[
        band(200.0, 35.0, -6.0, 1.35, 0.03),
        band(250.0, 35.0, -14.0, 1.15, 0.0),
        band(60.0, 30.0, 0.0, 1.05, 0.02),
        band(140.0, 40.0, 18.0, 0.9, 0.0),
    ]),
};

/// 夕焼け: a summer sunset. A warm orange and rose glow over violet shadows.
const YUUYAKE: Grade = Grade {
    exposure: -0.05,
    temperature: 0.35,
    tint: 0.1,
    contrast: 1.1,
    lift: 0.01,
    matte: 0.02,
    saturation: 1.06,
    vibrance: 0.2,
    highlight_desaturation: 0.15,
    shadows: tint(295.0, 0.035),
    highlights: tint(50.0, 0.035),
    bands: bands(&[
        band(50.0, 35.0, -6.0, 1.25, 0.02),
        band(25.0, 25.0, 0.0, 1.15, 0.0),
        band(340.0, 30.0, 0.0, 1.15, 0.0),
        band(260.0, 40.0, 10.0, 0.9, -0.02),
    ]),
};

// ---- More of autumn 秋.

/// 銀杏: ginkgo trees turned gold. Luminous yellows, soft warm light, greens faded to olive.
const ICHOU: Grade = Grade {
    exposure: 0.08,
    temperature: 0.2,
    tint: -0.02,
    contrast: 1.02,
    lift: 0.02,
    matte: 0.03,
    saturation: 1.0,
    vibrance: 0.2,
    highlight_desaturation: 0.2,
    shadows: tint(250.0, 0.016),
    highlights: tint(90.0, 0.03),
    bands: bands(&[
        band(95.0, 30.0, -8.0, 1.35, 0.03),
        band(65.0, 25.0, 0.0, 1.1, 0.01),
        band(135.0, 40.0, -24.0, 0.8, 0.0),
        band(245.0, 40.0, 0.0, 0.92, 0.0),
    ]),
};

/// 月見: moon viewing on an autumn night. Deep indigo shadows, pale gold moonlight,
/// quiet colors.
const TSUKIMI: Grade = Grade {
    exposure: -0.2,
    temperature: -0.2,
    tint: 0.04,
    contrast: 1.12,
    lift: 0.02,
    matte: 0.03,
    saturation: 0.85,
    vibrance: 0.1,
    highlight_desaturation: 0.25,
    shadows: tint(265.0, 0.045),
    highlights: tint(85.0, 0.025),
    bands: bands(&[
        band(260.0, 40.0, 4.0, 1.12, -0.03),
        band(90.0, 30.0, -4.0, 1.15, 0.02),
        band(140.0, 40.0, 20.0, 0.7, -0.02),
    ]),
};

// ---- More of winter 冬.

/// 初日の出: the first sunrise of the year. Gold and rose light over deep blue shadows, crisp
/// and clear.
const HATSUHINODE: Grade = Grade {
    exposure: 0.0,
    temperature: 0.18,
    tint: 0.08,
    contrast: 1.12,
    lift: 0.0,
    matte: 0.01,
    saturation: 1.02,
    vibrance: 0.18,
    highlight_desaturation: 0.15,
    shadows: tint(255.0, 0.045),
    highlights: tint(55.0, 0.04),
    bands: bands(&[
        band(55.0, 35.0, -4.0, 1.25, 0.02),
        band(345.0, 30.0, 6.0, 1.15, 0.01),
        band(255.0, 40.0, -4.0, 1.1, -0.03),
        band(140.0, 40.0, 10.0, 0.8, 0.0),
    ]),
};

/// 墨絵: ink painting. Black and white with soft, warm paper whites and cool ink shadows.
const SUMIE: Grade = Grade {
    exposure: 0.05,
    temperature: 0.0,
    tint: 0.0,
    contrast: 1.12,
    lift: 0.02,
    matte: 0.04,
    saturation: 0.0,
    vibrance: 0.0,
    highlight_desaturation: 0.0,
    shadows: tint(250.0, 0.006),
    highlights: tint(80.0, 0.01),
    bands: bands(&[

    ]),
};

// ---- Custom.

/// The user's own grade: everything at rest, with a selective-color slot for each main hue.
const CUSTOM: Grade = Grade {
    bands: bands(&[
        band(25.0, 30.0, 0.0, 1.0, 0.0),
        band(55.0, 30.0, 0.0, 1.0, 0.0),
        band(100.0, 30.0, 0.0, 1.0, 0.0),
        band(140.0, 35.0, 0.0, 1.0, 0.0),
        band(195.0, 35.0, 0.0, 1.0, 0.0),
        band(255.0, 35.0, 0.0, 1.0, 0.0),
        band(300.0, 30.0, 0.0, 1.0, 0.0),
        band(340.0, 30.0, 0.0, 1.0, 0.0),
    ]),
    ..NEUTRAL
};

// ---- OKLab (Björn Ottosson), from and to linear BT.709 / sRGB primaries.

pub(crate) fn to_oklab([r, g, b]: [f32; 3]) -> [f32; 3] {
    let l = (0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

pub(crate) fn from_oklab([l, a, b]: [f32; 3]) -> [f32; 3] {
    let l_ = l + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = l - 0.105_561_346 * a - 0.063_854_17 * b;
    let s_ = l - 0.089_484_18 * a - 1.291_485_5 * b;
    let (l, m, s) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    [
        4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s,
        -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
    ]
}

pub(crate) fn luminance([r, g, b]: [f32; 3]) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

pub(crate) fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Signed angular distance a − b, degrees, in (−180, 180].
fn hue_distance(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(360.0);
    if d > 180.0 { d - 360.0 } else { d }
}

/// OKLab L of 18% gray: the tone curve's pivot.
const PIVOT: f32 = 0.564_6;

impl Grade {
    /// The grade a recipe describes, with every value clamped to its range.
    fn from_recipe(r: &Recipe) -> Grade {
        let v = |x: i16, lo: i16, hi: i16, scale: f64| (f64::from(x.clamp(lo, hi)) / scale) as f32;
        let tone = |t: &ToneRecipe| tint(f32::from(t.hue.rem_euclid(360)), v(t.amount, 0, 100, 1000.0));
        Grade {
            exposure: v(r.exposure, -200, 200, 100.0),
            temperature: v(r.temperature, -100, 100, 100.0),
            tint: v(r.tint, -100, 100, 100.0),
            contrast: (1.0 + f64::from(r.contrast.clamp(-50, 100)) / 100.0) as f32,
            lift: v(r.fade, 0, 150, 1000.0),
            matte: v(r.soften, 0, 150, 1000.0),
            saturation: (1.0 + f64::from(r.saturation.clamp(-100, 100)) / 100.0) as f32,
            vibrance: v(r.vibrance, -100, 100, 100.0),
            highlight_desaturation: v(r.clean_highlights, 0, 100, 100.0),
            shadows: tone(&r.shadows),
            highlights: tone(&r.highlights),
            bands: r.bands.map(|b| {
                let width = if b.width <= 0 { 0.0 } else { f32::from(b.width.clamp(10, 120)) };
                band(
                    f32::from(b.hue.rem_euclid(360)),
                    width,
                    f32::from(b.shift.clamp(-90, 90)),
                    (1.0 + f64::from(b.saturation.clamp(-100, 100)) / 100.0) as f32,
                    v(b.lightness, -100, 100, 1000.0),
                )
            }),
        }
    }

    /// This grade as editable controls (exact for every built-in look).
    fn recipe(&self) -> Recipe {
        let r = |x: f32, scale: f64| (f64::from(x) * scale).round() as i16;
        let tone = |t: &Tint| ToneRecipe { hue: t.hue.round() as i16, amount: r(t.amount, 1000.0) };
        Recipe {
            exposure: r(self.exposure, 100.0),
            contrast: r(self.contrast - 1.0, 100.0),
            fade: r(self.lift, 1000.0),
            soften: r(self.matte, 1000.0),
            temperature: r(self.temperature, 100.0),
            tint: r(self.tint, 100.0),
            saturation: r(self.saturation - 1.0, 100.0),
            vibrance: r(self.vibrance, 100.0),
            clean_highlights: r(self.highlight_desaturation, 100.0),
            shadows: tone(&self.shadows),
            highlights: tone(&self.highlights),
            bands: self.bands.map(|b| BandRecipe {
                hue: b.hue.round() as i16,
                width: b.width.round() as i16,
                shift: b.shift.round() as i16,
                saturation: r(b.chroma - 1.0, 100.0),
                lightness: r(b.light, 1000.0),
            }),
        }
    }

    /// Linear-light white balance and exposure, as channel gains that keep luminance.
    pub(crate) fn gains(&self) -> [f32; 3] {
        let g = [
            (0.5 * self.temperature).exp2(),
            (-0.3 * self.tint).exp2(),
            (-0.5 * self.temperature).exp2(),
        ];
        let norm = self.exposure.exp2() / luminance(g);
        [g[0] * norm, g[1] * norm, g[2] * norm]
    }

    /// The tone curve on OKLab L: contrast around middle gray, a shoulder that lowers white by
    /// `matte`, and the black lift. Strictly increasing; 0 → lift and 1 → 1 − matte (scaled
    /// by the lift). Above 1 (HDR) it continues linearly.
    fn tone(&self, l: f32) -> f32 {
        let c = self.contrast;
        let l = if l <= 0.0 {
            l
        } else if l < PIVOT {
            PIVOT * (l / PIVOT).powf(c)
        } else if l <= 1.0 {
            1.0 - (1.0 - PIVOT) * ((1.0 - l) / (1.0 - PIVOT)).powf(c)
        } else {
            l
        };
        let l = if l <= 1.0 { l - self.matte * l * l * l } else { 1.0 - self.matte + (l - 1.0) * (1.0 - 3.0 * self.matte) };
        self.lift + l * (1.0 - self.lift)
    }

    /// Grade one linear-light RGB pixel. `color` is false for gray images: only tone applies.
    pub(crate) fn apply(&self, rgb: [f32; 3], gains: [f32; 3], color: bool) -> [f32; 3] {
        let rgb = if color { [rgb[0] * gains[0], rgb[1] * gains[1], rgb[2] * gains[2]] } else { rgb.map(|v| v * gains[1].max(0.0)) };
        let [l0, a, b] = to_oklab(rgb);
        let mut l = self.tone(l0);
        if !color {
            return from_oklab([l, 0.0, 0.0]);
        }
        let mut c = a.hypot(b);
        let mut h = b.atan2(a).to_degrees();
        let hue0 = h;
        let neutral = smoothstep(0.012, 0.05, c);

        // Selective color, weighted by the original hue and by how colorful the pixel is.
        for band in &self.bands {
            let d = hue_distance(hue0, band.hue).abs();
            if band.width <= 0.0 || d >= band.width {
                continue;
            }
            let w = 0.5 * (1.0 + (PI * d / band.width).cos()) * neutral;
            h += w * band.shift;
            c *= 1.0 + w * (band.chroma - 1.0);
            l += w * band.light * smoothstep(0.05, 0.3, l);
        }

        c *= self.saturation;
        if self.vibrance != 0.0 {
            let skin = 1.0 - (hue_distance(hue0, 55.0).abs() / 30.0).min(1.0);
            let muted = 1.0 - (c / 0.2).min(1.0);
            c *= 1.0 + self.vibrance * muted * (1.0 - 0.7 * skin);
        }
        c *= 1.0 - self.highlight_desaturation * smoothstep(0.82, 1.0, l);

        let (sin, cos) = h.to_radians().sin_cos();
        let (mut a, mut b) = (c * cos, c * sin);
        // Split toning: shadows and highlights, faded out toward the middle.
        let ws = (1.0 - l / 0.6).clamp(0.0, 1.0).powi(2);
        let wh = ((l - 0.45) / 0.55).clamp(0.0, 1.0).powi(2);
        let (ss, sc) = self.shadows.hue.to_radians().sin_cos();
        let (hs, hc) = self.highlights.hue.to_radians().sin_cos();
        a += self.shadows.amount * sc * ws + self.highlights.amount * hc * wh;
        b += self.shadows.amount * ss * ws + self.highlights.amount * hs * wh;
        from_oklab([l, a, b])
    }
}

/// Pull a linear color back inside [0, 1] toward its own luminance, keeping its hue.
fn fit_gamut(rgb: [f32; 3]) -> [f32; 3] {
    fit_toward(rgb, luminance(rgb).clamp(0.0, 1.0))
}

/// Pull a linear color inside [0, 1] along the line to the gray `y` (the white point is gray in
/// every RGB space, so this line is the same in any of them).
pub(crate) fn fit_toward(rgb: [f32; 3], y: f32) -> [f32; 3] {
    let lo = rgb[0].min(rgb[1]).min(rgb[2]);
    let hi = rgb[0].max(rgb[1]).max(rgb[2]);
    let mut t = 1.0f32;
    if lo < 0.0 && y > lo {
        t = t.min(y / (y - lo));
    }
    if hi > 1.0 && hi > y {
        t = t.min((1.0 - y) / (hi - y));
    }
    if t >= 1.0 { rgb } else { rgb.map(|v| y + (v - y) * t.max(0.0)) }
}

pub(crate) fn srgb_decode(v: f32) -> f32 {
    let a = v.abs();
    let d = if a <= 0.040_45 { a / 12.92 } else { ((a + 0.055) / 1.055).powf(2.4) };
    d.copysign(v)
}

/// How a buffer's values relate to linear BT.709 light.
pub(crate) enum Space {
    /// Untagged or sRGB integer data: the sRGB curve.
    Srgb,
    /// Float data without a profile: already linear BT.709.
    Linear,
    /// Anything else, through lcms2.
    Icc(Profile),
}

/// Whether a look can be applied to this source. HDR (PQ/HLG) isn't graded yet.
pub fn supported(cicp: Option<Cicp>) -> bool {
    !cicp.is_some_and(|c| c.hdr_transfer().is_some())
}

/// Grade a decoded image (every frame of an animation). Strength 0 returns it untouched.
pub fn apply(mut decoded: Decoded, look: &LookSettings) -> Result<Decoded> {
    if look.strength == 0 || !supported(decoded.info.cicp) {
        return Ok(decoded);
    }
    let profile = color::source_profile(decoded.meta.icc.as_deref(), decoded.info.cicp)?;
    decoded.image = apply_image(&decoded.image, profile.as_deref(), look)?;
    for frame in &mut decoded.frames {
        let graded = apply_image(&DynamicImage::ImageRgba8(std::mem::take(&mut frame.image)), profile.as_deref(), look)?;
        frame.image = graded.into_rgba8();
    }
    Ok(decoded)
}

/// Grade one image whose values are described by `profile` (`None` = sRGB, or linear BT.709
/// for float data). Returns the same layout and depth.
pub fn apply_image(img: &DynamicImage, profile: Option<&[u8]>, look: &LookSettings) -> Result<DynamicImage> {
    let float = matches!(img, DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_));
    let space = Space::of(img, profile)?;
    let color = img.color().has_color();
    let (w, h) = (img.width(), img.height());
    let mut px: Vec<[f32; 4]> = img.to_rgba32f().pixels().map(|p| p.0).collect();
    grade_pixels(&mut px, &space, &look.grade(), f32::from(look.strength.min(100)) / 100.0, color, !float)?;
    Ok(rebuild(img, w, h, &px))
}

impl Space {
    /// How `img`'s values relate to linear light, given its profile (`None` = sRGB, or linear
    /// for float data).
    pub(crate) fn of(img: &DynamicImage, profile: Option<&[u8]>) -> Result<Space> {
        let float = matches!(img, DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_));
        Ok(match profile {
            Some(icc) => Space::Icc(Profile::new_icc(icc).map_err(|e| Error::Color(e.to_string()))?),
            None if float => Space::Linear,
            None => Space::Srgb,
        })
    }
}

/// Run `edit` on `px` in linear BT.709 light, converting from and back to `space`. With
/// `bounded` (integer output), colors pushed outside the gamut are fitted, keeping hue.
pub(crate) fn in_linear(px: &mut [[f32; 4]], space: &Space, bounded: bool, edit: impl FnOnce(&mut [[f32; 4]])) -> Result<()> {
    let linear709 = match space {
        Space::Icc(_) => Some(color::linear_709_profile()?),
        _ => None,
    };
    match space {
        Space::Srgb => px.par_iter_mut().for_each(|p| {
            for v in &mut p[..3] {
                *v = srgb_decode(*v);
            }
        }),
        Space::Linear => {}
        Space::Icc(profile) => color::transform_rgba_f32(px, profile, linear709.as_ref().unwrap())?,
    }
    edit(px);
    let srgb = matches!(space, Space::Srgb);
    px.par_iter_mut().for_each(|p| {
        for v in &mut p[..3] {
            if !v.is_finite() {
                *v = 0.0;
            }
        }
        if srgb && bounded {
            let fit = fit_gamut([p[0], p[1], p[2]]);
            p[..3].copy_from_slice(&fit);
        }
    });
    match space {
        Space::Srgb => px.par_iter_mut().for_each(|p| {
            for v in &mut p[..3] {
                *v = color::srgb_encode(*v);
            }
        }),
        Space::Linear => {}
        Space::Icc(profile) => {
            color::transform_rgba_f32(px, linear709.as_ref().unwrap(), profile)?;
            // The transform is unbounded; integer data can't hold what's outside the profile's
            // gamut, so fit it there, keeping hue, rather than clipping each channel.
            if bounded {
                fit_into_profile(px, profile, linear709.as_ref().unwrap())?;
            }
        }
    }
    Ok(())
}

fn grade_pixels(px: &mut [[f32; 4]], space: &Space, grade: &Grade, strength: f32, color: bool, bounded: bool) -> Result<()> {
    let gains = grade.gains();
    in_linear(px, space, bounded, |px| {
        px.par_iter_mut().for_each(|p| {
            let src = [p[0], p[1], p[2]];
            let graded = grade.apply(src, gains, color);
            for i in 0..3 {
                let v = src[i] + (graded[i] - src[i]) * strength;
                p[i] = if v.is_finite() { v } else { src[i] };
            }
        });
    })
}

/// Bring colors outside a profile's gamut (encoded values outside [0, 1]) back inside: each is
/// desaturated toward its own gray, in linear light, just enough to fit. Only out-of-gamut
/// pixels are touched; usually there are few.
fn fit_into_profile(px: &mut [[f32; 4]], profile: &Profile, linear709: &Profile) -> Result<()> {
    use lcms2::{DisallowCache, Flags, GlobalContext, Intent, PixelFormat, Transform};
    let make = |from: &Profile, to: &Profile| {
        Transform::<[f32; 3], [f32; 3], GlobalContext, DisallowCache>::new_flags_context(
            GlobalContext::new(),
            from,
            PixelFormat::RGB_FLT,
            to,
            PixelFormat::RGB_FLT,
            Intent::RelativeColorimetric,
            Flags::NO_CACHE,
        )
        .map_err(|e| Error::Color(e.to_string()))
    };
    let (to_linear, to_profile) = (make(profile, linear709)?, make(linear709, profile)?);
    const EPS: f32 = 1e-4;
    let inside = |c: &[f32; 3]| c.iter().all(|v| (-EPS..=1.0 + EPS).contains(v));
    px.par_iter_mut().for_each(|p| {
        let enc = [p[0], p[1], p[2]];
        if inside(&enc) {
            return;
        }
        let mut lin = [[0.0f32; 3]];
        to_linear.transform_pixels(&[enc], &mut lin);
        let lin = lin[0];
        let y = luminance(lin).clamp(0.0, 1.0);
        let at = |t: f32| {
            let mut out = [[0.0f32; 3]];
            to_profile.transform_pixels(&[lin.map(|v| y + (v - y) * t)], &mut out);
            out[0]
        };
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        for _ in 0..16 {
            let mid = 0.5 * (lo + hi);
            if inside(&at(mid)) { lo = mid } else { hi = mid }
        }
        let fitted = at(lo).map(|v| v.clamp(0.0, 1.0));
        p[..3].copy_from_slice(&fitted);
    });
    Ok(())
}

/// Linear Display P3 → linear BT.709, and back (D65).
pub(crate) const P3_TO_709: [[f32; 3]; 3] = [
    [1.224_940_1, -0.224_940_4, 0.0],
    [-0.042_056_955, 1.042_057_1, 0.0],
    [-0.019_637_555, -0.078_636_05, 1.098_273_5],
];
pub(crate) const BT709_TO_P3: [[f32; 3]; 3] = [
    [0.822_462_1, 0.177_538, 0.0],
    [0.033_194_2, 0.966_805_8, 0.0],
    [0.017_082_67, 0.072_397_4, 0.910_519_9],
];

pub(crate) fn mul(m: &[[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2])
}

pub(crate) fn srgb_lut() -> &'static [f32; 256] {
    static LUT: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    LUT.get_or_init(|| std::array::from_fn(|i| srgb_decode(i as f32 / 255.0)))
}

/// Grade an 8-bit RGBA display tile in place (sRGB, or Display P3, which shares the sRGB
/// curve): the viewer's live preview of a look. Pointwise, so tiles can be graded one at a
/// time as they're shown; `width` is the tile's width, for the dither pattern.
pub fn grade_tile(rgba: &mut [u8], width: u32, look: &LookSettings, display_p3: bool, color: bool) {
    let tile = TilePixel::new(look, display_p3, color);
    if tile.strength == 0.0 {
        return;
    }
    let width = width.max(1) as usize;
    rgba.par_chunks_mut(4 * width).enumerate().for_each(|(y, row)| {
        for (x, p) in row.chunks_exact_mut(4).enumerate() {
            let out = tile.shade([p[0], p[1], p[2]]);
            for c in 0..3 {
                p[c] = q8(out[c], x as u32, y as u32, c as u32);
            }
        }
    });
}

/// One display pixel through a look, as `grade_tile` does it before quantizing.
pub struct TilePixel {
    grade: Grade,
    gains: [f32; 3],
    pub(crate) strength: f32,
    display_p3: bool,
    color: bool,
}

impl TilePixel {
    pub(crate) fn new(look: &LookSettings, display_p3: bool, color: bool) -> Self {
        let grade = look.grade();
        let gains = grade.gains();
        Self { grade, gains, strength: f32::from(look.strength.min(100)) / 100.0, display_p3, color }
    }

    /// The display pixel in linear BT.709 light.
    pub(crate) fn source(&self, rgb: [f32; 3]) -> [f32; 3] {
        let src = rgb.map(srgb_decode);
        if self.display_p3 { mul(&P3_TO_709, src) } else { src }
    }

    /// The fully graded color, linear BT.709 (not yet mixed by strength or fitted); the source's
    /// channel where the grade has no finite answer.
    pub(crate) fn graded(&self, src: [f32; 3]) -> [f32; 3] {
        let g = self.grade.apply(src, self.gains, self.color);
        std::array::from_fn(|i| if g[i].is_finite() { g[i] } else { src[i] })
    }

    /// Mix by strength, fit into the display's gamut toward the color's own gray (as the
    /// conversion does), and encode: display values in [0, 1].
    pub(crate) fn finish(&self, src: [f32; 3], graded: [f32; 3]) -> [f32; 3] {
        let out: [f32; 3] = std::array::from_fn(|i| {
            let v = src[i] + (graded[i] - src[i]) * self.strength;
            if v.is_finite() { v } else { src[i] }
        });
        let gray = luminance(out).clamp(0.0, 1.0);
        fit_toward(if self.display_p3 { mul(&BT709_TO_P3, out) } else { out }, gray).map(color::srgb_encode)
    }

    pub(crate) fn shade(&self, p: [u8; 3]) -> [f32; 3] {
        let lin = srgb_lut();
        let mut src = [lin[p[0] as usize], lin[p[1] as usize], lin[p[2] as usize]];
        if self.display_p3 {
            src = mul(&P3_TO_709, src);
        }
        self.finish(src, self.graded(src))
    }
}

/// A look as a 3D table for the GPU preview: `size`³ display colors (red fastest, then green,
/// then blue; node i is i / (size − 1)) → the fully graded color, linear BT.709 with the sRGB
/// curve (signed), as f32 RGB: interpolating in even steps keeps dark tones accurate. The GPU
/// decodes what it interpolates, then mixes by strength, fits and encodes as `TilePixel::finish`.
pub fn bake_lut(look: &LookSettings, display_p3: bool, color: bool, size: usize) -> Vec<f32> {
    let tile = TilePixel::new(&LookSettings { strength: 100, ..*look }, display_p3, color);
    let n = size.max(2);
    let step = 1.0 / (n - 1) as f32;
    let mut out = vec![0.0f32; n * n * n * 3];
    out.par_chunks_mut(n * 3).enumerate().for_each(|(row, chunk)| {
        let (g, b) = ((row % n) as f32 * step, (row / n) as f32 * step);
        for (r, px) in chunk.chunks_exact_mut(3).enumerate() {
            let src = tile.source([r as f32 * step, g, b]);
            px.copy_from_slice(&tile.graded(src).map(color::srgb_encode));
        }
    });
    out
}

/// Triangular dither in [−1, 1] LSB from a pixel position: breaks up banding in 8-bit output.
fn dither(x: u32, y: u32, c: u32) -> f32 {
    let hash = |mut v: u32| {
        v ^= v >> 16;
        v = v.wrapping_mul(0x7feb_352d);
        v ^= v >> 15;
        v = v.wrapping_mul(0x846c_a68b);
        v ^= v >> 16;
        v as f32 / u32::MAX as f32
    };
    let seed = x.wrapping_mul(0x9e37_79b9) ^ y.wrapping_mul(0x85eb_ca6b) ^ c.wrapping_mul(0xc2b2_ae35);
    hash(seed) + hash(seed ^ 0x68e3_1da4) - 1.0
}

pub(crate) fn q8(v: f32, x: u32, y: u32, c: u32) -> u8 {
    (v * 255.0 + 0.5 * dither(x, y, c)).round().clamp(0.0, 255.0) as u8
}

fn q16(v: f32) -> u16 {
    (v * 65535.0).round().clamp(0.0, 65535.0) as u16
}

/// Build an image of the original's layout from graded RGBA (alpha passes through untouched).
pub(crate) fn rebuild(original: &DynamicImage, w: u32, h: u32, px: &[[f32; 4]]) -> DynamicImage {
    let at = |x: u32, y: u32| px[(y * w + x) as usize];
    let gray = |p: [f32; 4]| luminance([p[0], p[1], p[2]]);
    match original {
        DynamicImage::ImageLuma8(_) => DynamicImage::ImageLuma8(ImageBuffer::from_fn(w, h, |x, y| Luma([q8(gray(at(x, y)), x, y, 0)]))),
        DynamicImage::ImageLumaA8(src) => DynamicImage::ImageLumaA8(ImageBuffer::from_fn(w, h, |x, y| {
            LumaA([q8(gray(at(x, y)), x, y, 0), src.get_pixel(x, y)[1]])
        })),
        DynamicImage::ImageLuma16(_) => DynamicImage::ImageLuma16(ImageBuffer::from_fn(w, h, |x, y| Luma([q16(gray(at(x, y)))]))),
        DynamicImage::ImageLumaA16(src) => DynamicImage::ImageLumaA16(ImageBuffer::from_fn(w, h, |x, y| {
            LumaA([q16(gray(at(x, y))), src.get_pixel(x, y)[1]])
        })),
        DynamicImage::ImageRgb16(_) => DynamicImage::ImageRgb16(ImageBuffer::from_fn(w, h, |x, y| {
            let p = at(x, y);
            Rgb([q16(p[0]), q16(p[1]), q16(p[2])])
        })),
        DynamicImage::ImageRgba16(src) => DynamicImage::ImageRgba16(ImageBuffer::from_fn(w, h, |x, y| {
            let p = at(x, y);
            Rgba([q16(p[0]), q16(p[1]), q16(p[2]), src.get_pixel(x, y)[3]])
        })),
        DynamicImage::ImageRgb32F(_) => DynamicImage::ImageRgb32F(ImageBuffer::from_fn(w, h, |x, y| {
            let p = at(x, y);
            Rgb([p[0], p[1], p[2]])
        })),
        DynamicImage::ImageRgba32F(src) => DynamicImage::ImageRgba32F(ImageBuffer::from_fn(w, h, |x, y| {
            let p = at(x, y);
            Rgba([p[0], p[1], p[2], src.get_pixel(x, y)[3]])
        })),
        DynamicImage::ImageRgba8(src) => DynamicImage::ImageRgba8(RgbaImage::from_fn(w, h, |x, y| {
            let p = at(x, y);
            Rgba([q8(p[0], x, y, 0), q8(p[1], x, y, 1), q8(p[2], x, y, 2), src.get_pixel(x, y)[3]])
        })),
        // RGB8, and any layout added to `image` later, as RGB8.
        _ => DynamicImage::ImageRgb8(RgbImage::from_fn(w, h, |x, y| {
            let p = at(x, y);
            Rgb([q8(p[0], x, y, 0), q8(p[1], x, y, 1), q8(p[2], x, y, 2)])
        })),
    }
}

/// Small previews of every look, for the look picker: the original first, then `ALL` in order.
/// JPEG bytes with the source's profile embedded, so the webview color-manages them.
pub fn previews(decoded: &Decoded, edge: u32) -> Result<Vec<Vec<u8>>> {
    let img = &decoded.image;
    let float = matches!(img, DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_));
    let profile = color::source_profile(decoded.meta.icc.as_deref(), decoded.info.cicp)?;
    // Shrink first (an area average), so a large image is never converted whole.
    let img = &img.thumbnail(edge, edge);
    let base = if float && profile.is_none() {
        // Linear float data: encode with the sRGB curve, so the preview is plain sRGB.
        let rgb = img.to_rgb32f();
        DynamicImage::ImageRgb8(RgbImage::from_fn(rgb.width(), rgb.height(), |x, y| {
            Rgb(rgb.get_pixel(x, y).0.map(|v| (color::srgb_encode(v) * 255.0).round().clamp(0.0, 255.0) as u8))
        }))
    } else if img.color().has_color() {
        DynamicImage::ImageRgb8(img.to_rgb8())
    } else {
        DynamicImage::ImageLuma8(img.to_luma8())
    };
    let small = base;
    let meta = crate::metadata::Metadata { icc: profile.clone(), exif: None, xmp: None };
    // Gray previews are encoded as RGB, which the (gray → RGB) profile describes.
    let encode = |img: &DynamicImage| crate::codecs::jpeg::encode(&DynamicImage::ImageRgb8(img.to_rgb8()), &meta, 88);
    let grade = supported(decoded.info.cicp);
    let mut out = vec![encode(&small)?];
    let looks: Vec<Result<Vec<u8>>> = ALL
        .par_iter()
        .map(|&id| {
            if !grade {
                return encode(&small);
            }
            encode(&apply_image(&small, profile.as_deref(), &LookSettings { id, strength: 100, recipe: None })?)
        })
        .collect();
    for look in looks {
        out.push(look?);
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) fn neutral_roundtrip(img: &DynamicImage, profile: Option<&[u8]>) -> Result<DynamicImage> {
    let float = matches!(img, DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_));
    let space = match profile {
        Some(icc) => Space::Icc(Profile::new_icc(icc).map_err(|e| Error::Color(e.to_string()))?),
        None if float => Space::Linear,
        None => Space::Srgb,
    };
    let (w, h) = (img.width(), img.height());
    let mut px: Vec<[f32; 4]> = img.to_rgba32f().pixels().map(|p| p.0).collect();
    grade_pixels(&mut px, &space, &NEUTRAL, 1.0, img.color().has_color(), !float)?;
    Ok(rebuild(img, w, h, &px))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp16() -> DynamicImage {
        DynamicImage::ImageRgb16(ImageBuffer::from_fn(256, 64, |x, y| {
            let v = (x * 257) as u16;
            match y / 16 {
                0 => Rgb([v, v, v]),
                1 => Rgb([v, v / 2, v / 4]),
                2 => Rgb([v / 3, v / 2, v]),
                _ => Rgb([v / 2, v, v / 3]),
            }
        }))
    }

    fn oklab_of(p: [u8; 3]) -> [f32; 3] {
        to_oklab(p.map(|v| srgb_decode(f32::from(v) / 255.0)))
    }

    /// The neutral grade through every color path is lossless at 16-bit: the conversions
    /// themselves add nothing.
    #[test]
    fn neutral_grade_round_trips() {
        let src = ramp16();
        let out = neutral_roundtrip(&src, None).unwrap();
        let (a, b) = (src.as_rgb16().unwrap(), out.as_rgb16().expect("16-bit RGB kept"));
        let max = a.pixels().zip(b.pixels()).flat_map(|(p, q)| (0..3).map(move |i| (i32::from(p[i]) - i32::from(q[i])).abs())).max();
        assert!(max <= Some(2), "sRGB path drifted by {max:?}");

        let p3 = color::test_p3_icc();
        let out = neutral_roundtrip(&src, Some(&p3)).unwrap();
        let b = out.as_rgb16().unwrap();
        let max = a.pixels().zip(b.pixels()).flat_map(|(p, q)| (0..3).map(move |i| (i32::from(p[i]) - i32::from(q[i])).abs())).max();
        assert!(max <= Some(8), "ICC path drifted by {max:?}");

        let hdr = DynamicImage::ImageRgb32F(ImageBuffer::from_fn(32, 8, |x, _| Rgb([x as f32 * 0.25, 0.5, 0.01])));
        let out = neutral_roundtrip(&hdr, None).unwrap();
        for (p, q) in hdr.as_rgb32f().unwrap().pixels().zip(out.as_rgb32f().unwrap().pixels()) {
            for i in 0..3 {
                assert!((p[i] - q[i]).abs() < 1e-3 * p[i].abs().max(1.0), "{p:?} → {q:?}");
            }
        }
    }

    /// Every look keeps tones in order (no inversions), keeps the layout, and changes the
    /// image noticeably but not destructively.
    #[test]
    fn every_look_is_monotone_and_moderate() {
        let src = ramp16();
        for id in ALL {
            let g = id.grade();
            let mut last = f32::MIN;
            for i in 0..=1000 {
                let l = i as f32 / 1000.0 * 1.2;
                let t = g.tone(l);
                assert!(t > last, "{id:?}: tone not increasing at {l}");
                last = t;
            }
            assert!(g.matte < 1.0 / 3.0);
            let out = apply_image(&src, None, &LookSettings { id, strength: 100, recipe: None }).unwrap();
            assert!(out.as_rgb16().is_some(), "{id:?}: layout changed");
            // The gray row stays ordered in luminance.
            let row: Vec<f32> = (0..256).map(|x| {
                let p = out.as_rgb16().unwrap().get_pixel(x, 0);
                luminance([0, 1, 2].map(|i| srgb_decode(f32::from(p[i]) / 65535.0)))
            }).collect();
            assert!(row.windows(2).all(|w| w[1] >= w[0] - 1e-4), "{id:?}: gray ramp inverted");
            let (_, psnr) = crate::pipeline::compare(&src, &out, 16);
            let psnr = psnr.unwrap_or(f64::INFINITY);
            assert!((14.0..45.0).contains(&psnr), "{id:?}: PSNR {psnr:.1} dB is too subtle or too strong");
        }
    }

    /// Every look's recipe is exact, Custom at rest changes nothing, edits take effect and any
    /// values (even absurd ones from a hand-edited preset) give a safe, increasing tone curve.
    #[test]
    fn recipes_round_trip_and_edits_are_safe() {
        for id in ALL.iter().chain([&LookId::Custom]) {
            let g = id.grade();
            assert_eq!(&Grade::from_recipe(&g.recipe()), g, "{id:?}: recipe isn't exact");
        }
        assert_eq!(recipes().len(), ALL.len() + 1);
        let src = ramp16();
        let custom = apply_image(&src, None, &LookSettings { id: LookId::Custom, strength: 100, recipe: None }).unwrap();
        let (_, p) = crate::pipeline::compare(&src, &custom, 16);
        assert!(p.is_none_or(|p| p > 60.0), "custom at rest changed the image: {p:?}");

        let red = DynamicImage::ImageRgb8(RgbImage::from_pixel(4, 4, Rgb([190, 60, 40])));
        let mut gray = LookId::Momiji.grade().recipe();
        gray.saturation = -100;
        gray.vibrance = 0;
        gray.shadows.amount = 0;
        gray.highlights.amount = 0;
        let out = apply_image(&red, None, &LookSettings { id: LookId::Momiji, strength: 100, recipe: Some(gray) }).unwrap();
        let p = oklab_of(out.as_rgb8().unwrap().get_pixel(1, 1).0);
        assert!(p[1].hypot(p[2]) < 0.01, "saturation −100 should give gray: {p:?}");

        let wild = |v: i16| Recipe {
            exposure: v,
            contrast: v,
            fade: v,
            soften: v,
            temperature: v,
            tint: v,
            saturation: v,
            vibrance: v,
            clean_highlights: v,
            shadows: ToneRecipe { hue: v, amount: v },
            highlights: ToneRecipe { hue: v, amount: v },
            bands: [BandRecipe { hue: v, width: v, shift: v, saturation: v, lightness: v }; MAX_BANDS],
        };
        for v in [i16::MIN, -1000, 1000, i16::MAX] {
            let g = Grade::from_recipe(&wild(v));
            let mut last = f32::MIN;
            for i in 0..=1000 {
                let t = g.tone(i as f32 / 1000.0 * 1.2);
                assert!(t > last && t.is_finite(), "{v}: tone not increasing");
                last = t;
            }
            let look = LookSettings { id: LookId::Custom, strength: 100, recipe: Some(wild(v)) };
            let out = apply_image(&src, None, &look).unwrap();
            assert!(out.as_rgb16().is_some());
        }
    }

    #[test]
    fn strength_zero_is_untouched_and_strength_scales() {
        let src = ramp16();
        let none = apply_image(&src, None, &LookSettings { id: LookId::Momiji, strength: 0, recipe: None }).unwrap();
        let (_, p0) = crate::pipeline::compare(&src, &none, 16);
        assert!(p0.is_none_or(|p| p > 70.0), "strength 0 changed the image: {p0:?}");
        let half = apply_image(&src, None, &LookSettings { id: LookId::Momiji, strength: 50, recipe: None }).unwrap();
        let full = apply_image(&src, None, &LookSettings { id: LookId::Momiji, strength: 100, recipe: None }).unwrap();
        let (_, ph) = crate::pipeline::compare(&src, &half, 16);
        let (_, pf) = crate::pipeline::compare(&src, &full, 16);
        assert!(ph.unwrap() > pf.unwrap() + 3.0, "half {ph:?} vs full {pf:?}");
    }

    /// The looks do what their names promise on characteristic colors.
    #[test]
    fn looks_have_their_character() {
        let patch = |rgb: [u8; 3], id: LookId| {
            let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(4, 4, Rgb(rgb)));
            let out = apply_image(&img, None, &LookSettings { id, strength: 100, recipe: None }).unwrap();
            let p = out.as_rgb8().unwrap().get_pixel(1, 1).0;
            (oklab_of(rgb), oklab_of(p))
        };
        let chroma = |l: [f32; 3]| l[1].hypot(l[2]);
        // Momiji: maple red and ginkgo gold get richer; greens lose chroma toward olive.
        let (a, b) = patch([190, 60, 40], LookId::Momiji);
        assert!(chroma(b) > chroma(a) * 1.08, "momiji red {a:?} → {b:?}");
        let (a, b) = patch([70, 140, 60], LookId::Momiji);
        assert!(chroma(b) < chroma(a), "momiji green {a:?} → {b:?}");
        // Sakura: a blossom pink gets pinker and lighter.
        let (a, b) = patch([230, 170, 190], LookId::Sakura);
        assert!(chroma(b) > chroma(a) && b[0] > a[0], "sakura pink {a:?} → {b:?}");
        // Yukigeshiki: snow stays bright and nearly neutral; shadow gray turns cool blue.
        let (_, b) = patch([245, 245, 245], LookId::Yukigeshiki);
        assert!(b[0] > 0.95 && chroma(b) < 0.02, "snow {b:?}");
        let (_, b) = patch([50, 50, 50], LookId::Yukigeshiki);
        assert!(b[2] < -0.01, "snow shadows should be blue: {b:?}");
        // Natsuzora: sky blue deepens.
        let (a, b) = patch([90, 150, 220], LookId::Natsuzora);
        assert!(chroma(b) > chroma(a) * 1.1, "summer sky {a:?} → {b:?}");
        // Hanabi: night shadows go blue-black, lantern light warm.
        let (_, b) = patch([25, 25, 25], LookId::Hanabi);
        assert!(b[2] < -0.01, "hanabi shadows {b:?}");
        // Vibrance spares skin: a skin tone changes far less than a muted blue.
        let (a, b) = patch([224, 172, 140], LookId::Natsuzora);
        assert!((chroma(b) - chroma(a)).abs() < 0.03, "skin {a:?} → {b:?}");
    }

    #[test]
    fn gray_stays_gray_and_alpha_is_kept() {
        let gray = DynamicImage::ImageLumaA16(ImageBuffer::from_fn(64, 4, |x, _| LumaA([(x * 1000) as u16, 1234])));
        let out = apply_image(&gray, None, &LookSettings { id: LookId::Ajisai, strength: 100, recipe: None }).unwrap();
        let out = out.as_luma_alpha16().expect("gray + alpha kept");
        assert!(out.pixels().all(|p| p[1] == 1234), "alpha changed");
        let rgba = DynamicImage::ImageRgba8(RgbaImage::from_fn(16, 16, |x, y| Rgba([x as u8 * 16, y as u8 * 16, 128, x as u8 * 10])));
        let out = apply_image(&rgba, None, &LookSettings { id: LookId::Hanabi, strength: 100, recipe: None }).unwrap();
        for (p, q) in rgba.as_rgba8().unwrap().pixels().zip(out.as_rgba8().unwrap().pixels()) {
            assert_eq!(p[3], q[3]);
        }
    }

    #[test]
    fn hdr_values_survive() {
        let hdr = DynamicImage::ImageRgb32F(ImageBuffer::from_fn(64, 4, |x, _| Rgb([x as f32 * 0.1, x as f32 * 0.08, 0.02])));
        for id in ALL {
            let out = apply_image(&hdr, None, &LookSettings { id, strength: 100, recipe: None }).unwrap();
            let out = out.as_rgb32f().expect("float kept");
            assert!(out.pixels().all(|p| p.0.iter().all(|v| v.is_finite())), "{id:?}: NaN");
            assert!(out.get_pixel(63, 0)[0] > 2.0, "{id:?}: HDR highlights clipped");
        }
    }

    /// For tuning by eye: PICTOTOY_LOOK_SHEET=photo PICTOTOY_LOOK_OUT=sheet.png renders the
    /// original and every look side by side.
    #[test]
    #[ignore]
    fn contact_sheet() {
        let src = std::env::var("PICTOTOY_LOOK_SHEET").expect("set PICTOTOY_LOOK_SHEET");
        let out = std::env::var("PICTOTOY_LOOK_OUT").expect("set PICTOTOY_LOOK_OUT");
        let (_, decoded) = crate::codecs::open(std::path::Path::new(&src)).unwrap();
        // One season per row, four looks each (the original preview is left out).
        let tiles = previews(&decoded, 400).unwrap();
        let imgs: Vec<_> = tiles[1..].iter().map(|b| image::load_from_memory(b).unwrap().to_rgb8()).collect();
        let (tw, th) = (imgs[0].width(), imgs[0].height());
        let rows = (imgs.len() as u32).div_ceil(4);
        let mut sheet = RgbImage::from_pixel(tw * 4 + 30, th * rows + 10 * (rows - 1), Rgb([30, 30, 30]));
        for (i, img) in imgs.iter().enumerate() {
            let (cx, cy) = ((i as u32 % 4) * (tw + 10), (i as u32 / 4) * (th + 10));
            image::imageops::overlay(&mut sheet, img, i64::from(cx), i64::from(cy));
        }
        sheet.save(out).unwrap();
    }

    /// The viewer's live tiles match what the conversion writes (8-bit sRGB and Display P3).
    #[test]
    fn live_tiles_match_the_conversion() {
        let img = RgbaImage::from_fn(96, 64, |x, y| Rgba([(x * 2 + 40) as u8, (y * 3 + 20) as u8, ((x + y) * 2) as u8, 255]));
        for id in ALL {
            let look = LookSettings { id, strength: 80, recipe: None };
            let exact = apply_image(&DynamicImage::ImageRgba8(img.clone()), None, &look).unwrap().into_rgba8();
            let mut tile = img.clone().into_raw();
            grade_tile(&mut tile, 96, &look, false, true);
            let max = exact.as_raw().iter().zip(&tile).map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs()).max().unwrap();
            assert!(max <= 2, "{id:?}: live tile differs by {max}");

            let p3 = color::test_p3_icc();
            let exact = apply_image(&DynamicImage::ImageRgba8(img.clone()), Some(&p3), &look).unwrap().into_rgba8();
            let mut tile = img.clone().into_raw();
            grade_tile(&mut tile, 96, &look, true, true);
            let max = exact.as_raw().iter().zip(&tile).map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs()).max().unwrap();
            assert!(max <= 4, "{id:?}: live P3 tile differs by {max}");
        }
    }

    #[test]
    fn gamut_fit_keeps_hue() {
        let out = fit_gamut([1.4, 0.5, -0.1]);
        assert!(out.iter().all(|v| (-1e-6..=1.0 + 1e-6).contains(v)), "{out:?}");
        assert!(out[0] > out[1] && out[1] > out[2], "order (hue) kept: {out:?}");
    }
}
