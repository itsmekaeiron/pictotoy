//! Photoshop PSD/PSB: the flattened composite that Photoshop stores after the layers ("Maximize
//! compatibility"). Layers themselves are not read. Bitmap, grayscale, duotone (as its gray
//! plate), indexed, RGB and CMYK at 1/8/16/32 bits; raw, RLE and ZIP compression; ICC, EXIF and
//! XMP from the image resources.

use image::{DynamicImage, ImageBuffer};

use super::{Decoded, check_size};
use crate::{
    error::{Error, Result},
    metadata::{self, Metadata},
    registry::FormatId,
};

const F: FormatId = FormatId::Psd;

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.data.len()).ok_or_else(truncated)?;
        let out = &self.data[self.at..end];
        self.at = end;
        Ok(out)
    }
    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_be_bytes(self.take(8)?.try_into().unwrap()))
    }
    /// Section length: 4 bytes in PSD, 8 in PSB for the large sections.
    fn len(&mut self, psb: bool) -> Result<usize> {
        let n = if psb { self.u64()? } else { u64::from(self.u32()?) };
        usize::try_from(n).map_err(|_| truncated())
    }
}

fn truncated() -> Error {
    Error::decode(F, "the file is truncated or damaged")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Bitmap,
    Gray,
    Indexed,
    Rgb,
    Cmyk,
}

pub fn decode(bytes: &[u8]) -> Result<Decoded> {
    let mut r = Reader { data: bytes, at: 0 };
    if r.take(4)? != b"8BPS" {
        return Err(Error::decode(F, "not a Photoshop file"));
    }
    let psb = match r.u16()? {
        1 => false,
        2 => true,
        v => return Err(Error::decode(F, format!("unknown version {v}"))),
    };
    r.take(6)?;
    let channels = r.u16()? as usize;
    let height = r.u32()?;
    let width = r.u32()?;
    let depth = r.u16()?;
    let mode = match r.u16()? {
        0 => Mode::Bitmap,
        1 | 8 => Mode::Gray, // duotone stores its first plate like grayscale
        2 => Mode::Indexed,
        3 => Mode::Rgb,
        4 => Mode::Cmyk,
        9 => return Err(Error::decode(F, "Lab color PSDs aren't supported yet")),
        m => return Err(Error::decode(F, format!("color mode {m} isn't supported"))),
    };
    check_size(F, width, height)?;
    if !matches!(depth, 1 | 8 | 16 | 32) || (depth == 1) != (mode == Mode::Bitmap) {
        return Err(Error::decode(F, format!("unsupported bit depth {depth}")));
    }
    let color_data_len = r.u32()? as usize;
    let palette = r.take(color_data_len)?;

    // Image resources.
    let mut meta = Metadata::default();
    let mut merged = true;
    let res_len = r.u32()? as usize;
    let mut res = Reader { data: r.take(res_len)?, at: 0 };
    while res.data.len() - res.at >= 12 {
        if res.take(4)? != b"8BIM" {
            break;
        }
        let id = res.u16()?;
        let name_len = res.take(1)?[0] as usize;
        res.take(name_len + (name_len + 1) % 2)?; // Pascal string padded to even (with its length byte)
        let size = res.u32()? as usize;
        let data = res.take(size)?;
        res.take(size % 2).ok();
        match id {
            1039 if data.len() >= 132 => meta.icc = Some(data.to_vec()),
            1058 => meta.exif = metadata::normalize_exif(data),
            1060 => meta.xmp = metadata::normalize_xmp(data),
            // Version info: hasRealMergedData follows the version number.
            1057 if data.len() > 4 => merged = data[4] != 0,
            _ => {}
        }
    }
    if !merged {
        return Err(Error::decode(
            F,
            "this PSD was saved without a flattened image (turn on “Maximize compatibility” in Photoshop)",
        ));
    }

    // Layer and mask information: only the layer count's sign matters here. Negative means the
    // first extra channel of the composite is its transparency.
    let layer_section = r.len(psb)?;
    let mut transparency = false;
    if layer_section > 0 {
        let mut l = Reader { data: r.take(layer_section)?, at: 0 };
        if l.len(psb).unwrap_or(0) >= 2 {
            transparency = (l.u16()? as i16) < 0;
        }
    }

    let color_channels = match mode {
        Mode::Bitmap | Mode::Gray | Mode::Indexed => 1,
        Mode::Rgb => 3,
        Mode::Cmyk => 4,
    };
    if channels < color_channels {
        return Err(Error::decode(F, "the file has fewer channels than its color mode needs"));
    }
    let alpha = transparency && channels > color_channels;
    let wanted = color_channels + usize::from(alpha);

    let compression = r.u16()?;
    let row_bytes = (width as usize * depth as usize).div_ceil(8);
    let plane_len = row_bytes * height as usize;
    let rest = &bytes[r.at..];
    let planes: Vec<Vec<u8>> = match compression {
        0 => (0..wanted)
            .map(|c| rest.get(c * plane_len..(c + 1) * plane_len).map(<[u8]>::to_vec).ok_or_else(truncated))
            .collect::<Result<_>>()?,
        1 => rle_planes(rest, channels, wanted, height as usize, row_bytes, psb)?,
        2 | 3 => {
            use std::io::Read;
            let mut all = Vec::new();
            flate2::read::ZlibDecoder::new(rest)
                .take((plane_len * wanted) as u64)
                .read_to_end(&mut all)
                .map_err(|e| Error::decode(F, e))?;
            if all.len() < plane_len * wanted {
                return Err(truncated());
            }
            let mut planes: Vec<Vec<u8>> = all.chunks(plane_len).take(wanted).map(<[u8]>::to_vec).collect();
            if compression == 3 {
                for p in &mut planes {
                    unpredict(p, row_bytes, depth);
                }
            }
            planes
        }
        c => return Err(Error::decode(F, format!("unknown compression {c}"))),
    };

    let (w, h) = (width, height);
    let n = w as usize * h as usize;
    let mut image = match (mode, depth) {
        (Mode::Cmyk, 8 | 16) => {
            let planes: Vec<Vec<u16>> = planes
                .iter()
                .map(|p| match depth {
                    8 => p.iter().map(|&v| v as u16 * 257).collect(),
                    _ => p.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect(),
                })
                .collect();
            cmyk_to_rgb(&planes, w, h, meta.icc.as_deref())?
        }
        (Mode::Cmyk, _) => return Err(Error::decode(F, "32-bit CMYK PSDs aren't supported")),
        (Mode::Bitmap, _) => {
            let px: Vec<u8> = (0..n)
                .map(|i| {
                    let (y, x) = (i / w as usize, i % w as usize);
                    let bit = planes[0][y * row_bytes + x / 8] >> (7 - x % 8) & 1;
                    if bit == 1 { 0 } else { 255 } // 1 = black ink
                })
                .collect();
            DynamicImage::ImageLuma8(ImageBuffer::from_raw(w, h, px).ok_or_else(truncated)?)
        }
        (Mode::Indexed, 8) => {
            if palette.len() < 768 {
                return Err(Error::decode(F, "indexed PSD without a palette"));
            }
            let px: Vec<u8> = planes[0]
                .iter()
                .flat_map(|&i| {
                    let i = i as usize;
                    [palette[i], palette[256 + i], palette[512 + i]]
                })
                .collect();
            DynamicImage::ImageRgb8(ImageBuffer::from_raw(w, h, px).ok_or_else(truncated)?)
        }
        (Mode::Indexed, _) => return Err(Error::decode(F, "indexed PSDs must be 8-bit")),
        (_, 8) => interleave8(&planes, w, h)?,
        (_, 16) => {
            let planes: Vec<Vec<u16>> =
                planes.iter().map(|p| p.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect()).collect();
            interleave16(&planes, w, h)?
        }
        (_, 32) => {
            let planes: Vec<Vec<f32>> = planes
                .iter()
                .map(|p| p.chunks_exact(4).map(|c| f32::from_be_bytes(c.try_into().unwrap())).collect())
                .collect();
            interleave32(&planes, w, h)?
        }
        _ => return Err(Error::decode(F, format!("unsupported bit depth {depth}"))),
    };
    if alpha && mode == Mode::Indexed {
        // Indexed composites don't carry transparency the same way; keep them opaque.
        image = DynamicImage::ImageRgb8(image.to_rgb8());
    }

    let mut cmyk = false;
    if mode == Mode::Cmyk {
        meta.icc = Some(srgb_icc());
        cmyk = true;
    }
    let mut decoded = Decoded::still(F, image, meta, "Pictotoy PSD reader");
    decoded.info.cmyk = cmyk;
    decoded.info.bit_depth = match depth {
        1 => 8,
        d => d as u8,
    };
    Ok(decoded)
}

/// RLE (PackBits) composite: a table of compressed row lengths for every row of every channel,
/// then the rows. Only the first `wanted` channels are expanded.
fn rle_planes(
    data: &[u8],
    channels: usize,
    wanted: usize,
    height: usize,
    row_bytes: usize,
    psb: bool,
) -> Result<Vec<Vec<u8>>> {
    let mut r = Reader { data, at: 0 };
    let rows = channels * height;
    let mut lengths = Vec::with_capacity(rows);
    for _ in 0..rows {
        lengths.push(if psb { r.u32()? as usize } else { r.u16()? as usize });
    }
    let mut planes = Vec::with_capacity(wanted);
    for c in 0..wanted {
        let mut plane = Vec::with_capacity(row_bytes * height);
        for y in 0..height {
            let row = r.take(lengths[c * height + y])?;
            packbits(row, row_bytes, &mut plane)?;
        }
        planes.push(plane);
    }
    Ok(planes)
}

fn packbits(mut src: &[u8], len: usize, out: &mut Vec<u8>) -> Result<()> {
    let start = out.len();
    while out.len() - start < len && !src.is_empty() {
        let n = src[0] as i8;
        src = &src[1..];
        if n >= 0 {
            let count = n as usize + 1;
            out.extend_from_slice(src.get(..count).ok_or_else(truncated)?);
            src = &src[count..];
        } else if n != -128 {
            let count = (1 - n as isize) as usize;
            let value = *src.first().ok_or_else(truncated)?;
            out.extend(std::iter::repeat_n(value, count));
            src = &src[1..];
        }
    }
    // Tolerate rows that decode a few bytes short or long.
    out.resize(start + len, 0);
    Ok(())
}

/// Undo ZIP-with-prediction: horizontal deltas per row (per sample for 8/16 bit; for 32 bit,
/// bytes deltas over the row with the four byte planes split).
fn unpredict(plane: &mut [u8], row_bytes: usize, depth: u16) {
    for row in plane.chunks_mut(row_bytes) {
        match depth {
            16 => {
                let mut prev = 0u16;
                for c in row.chunks_exact_mut(2) {
                    let v = u16::from_be_bytes([c[0], c[1]]).wrapping_add(prev);
                    c.copy_from_slice(&v.to_be_bytes());
                    prev = v;
                }
            }
            32 => {
                for i in 1..row.len() {
                    row[i] = row[i].wrapping_add(row[i - 1]);
                }
                let w = row.len() / 4;
                let split = row.to_vec();
                for x in 0..w {
                    for b in 0..4 {
                        row[x * 4 + b] = split[b * w + x];
                    }
                }
            }
            _ => {
                for i in 1..row.len() {
                    row[i] = row[i].wrapping_add(row[i - 1]);
                }
            }
        }
    }
}

fn interleave<T: Copy + Default>(planes: &[Vec<T>], n: usize) -> Vec<T> {
    let c = planes.len();
    let mut out = vec![T::default(); n * c];
    for (ch, plane) in planes.iter().enumerate() {
        for (i, &v) in plane.iter().take(n).enumerate() {
            out[i * c + ch] = v;
        }
    }
    out
}

fn interleave8(planes: &[Vec<u8>], w: u32, h: u32) -> Result<DynamicImage> {
    let px = interleave(planes, w as usize * h as usize);
    Ok(match planes.len() {
        1 => DynamicImage::ImageLuma8(ImageBuffer::from_raw(w, h, px).ok_or_else(truncated)?),
        2 => DynamicImage::ImageLumaA8(ImageBuffer::from_raw(w, h, px).ok_or_else(truncated)?),
        3 => DynamicImage::ImageRgb8(ImageBuffer::from_raw(w, h, px).ok_or_else(truncated)?),
        4 => DynamicImage::ImageRgba8(ImageBuffer::from_raw(w, h, px).ok_or_else(truncated)?),
        _ => return Err(Error::decode(F, "unexpected channel count")),
    })
}

fn interleave16(planes: &[Vec<u16>], w: u32, h: u32) -> Result<DynamicImage> {
    let px = interleave(planes, w as usize * h as usize);
    Ok(match planes.len() {
        1 => DynamicImage::ImageLuma16(ImageBuffer::from_raw(w, h, px).ok_or_else(truncated)?),
        2 => DynamicImage::ImageLumaA16(ImageBuffer::from_raw(w, h, px).ok_or_else(truncated)?),
        3 => DynamicImage::ImageRgb16(ImageBuffer::from_raw(w, h, px).ok_or_else(truncated)?),
        4 => DynamicImage::ImageRgba16(ImageBuffer::from_raw(w, h, px).ok_or_else(truncated)?),
        _ => return Err(Error::decode(F, "unexpected channel count")),
    })
}

fn interleave32(planes: &[Vec<f32>], w: u32, h: u32) -> Result<DynamicImage> {
    let n = w as usize * h as usize;
    // DynamicImage has no float gray: expand to RGB.
    let expanded: Vec<Vec<f32>> = match planes.len() {
        1 => vec![planes[0].clone(), planes[0].clone(), planes[0].clone()],
        2 => vec![planes[0].clone(), planes[0].clone(), planes[0].clone(), planes[1].clone()],
        3 | 4 => planes.to_vec(),
        _ => return Err(Error::decode(F, "32-bit CMYK PSDs aren't supported")),
    };
    let px = interleave(&expanded, n);
    Ok(if expanded.len() == 4 {
        DynamicImage::ImageRgba32F(ImageBuffer::from_raw(w, h, px).ok_or_else(truncated)?)
    } else {
        DynamicImage::ImageRgb32F(ImageBuffer::from_raw(w, h, px).ok_or_else(truncated)?)
    })
}

fn srgb_icc() -> Vec<u8> {
    lcms2::Profile::new_srgb().icc().unwrap_or_default()
}

/// Photoshop stores CMYK inverted (255 = no ink). Convert to 16-bit sRGB with the document's
/// CMYK profile when it has one, else with the naive formula (the planner warns either way).
fn cmyk_to_rgb(planes: &[Vec<u16>], w: u32, h: u32, icc: Option<&[u8]>) -> Result<DynamicImage> {
    let n = w as usize * h as usize;
    if planes.len() < 4 || planes.iter().any(|p| p.len() < n) {
        return Err(truncated());
    }
    // Ink amounts, 0 = none.
    let ink: Vec<[u16; 4]> = (0..n).map(|i| [!planes[0][i], !planes[1][i], !planes[2][i], !planes[3][i]]).collect();
    let mut rgb = vec![[0u16; 3]; n];
    let profile = icc
        .filter(|p| crate::color::icc_color_space(p) == Some(*b"CMYK"))
        .and_then(|p| lcms2::Profile::new_icc(p).ok());
    match profile {
        Some(cmyk) => {
            let t = lcms2::Transform::<[u16; 4], [u16; 3]>::new(
                &cmyk,
                lcms2::PixelFormat::CMYK_16,
                &lcms2::Profile::new_srgb(),
                lcms2::PixelFormat::RGB_16,
                lcms2::Intent::Perceptual,
            )
            .map_err(|e| Error::Color(e.to_string()))?;
            t.transform_pixels(&ink, &mut rgb);
        }
        None => {
            for (o, k) in rgb.iter_mut().zip(&ink) {
                let black = 65535 - k[3] as u32;
                for c in 0..3 {
                    o[c] = ((65535 - k[c] as u32) * black / 65535) as u16;
                }
            }
        }
    }
    if let Some(a) = planes.get(4) {
        let px: Vec<u16> = rgb.iter().zip(a).flat_map(|(p, &a)| [p[0], p[1], p[2], a]).collect();
        Ok(DynamicImage::ImageRgba16(ImageBuffer::from_raw(w, h, px).ok_or_else(truncated)?))
    } else {
        Ok(DynamicImage::ImageRgb16(ImageBuffer::from_raw(w, h, rgb.concat()).ok_or_else(truncated)?))
    }
}

#[cfg(test)]
pub(crate) fn build_test_psd(width: u32, height: u32, rgba: &[u8], icc: Option<&[u8]>) -> Vec<u8> {
    // 8-bit RGBA composite, RLE-compressed, negative layer count so alpha is transparency.
    let mut f = b"8BPS".to_vec();
    f.extend(1u16.to_be_bytes());
    f.extend([0u8; 6]);
    f.extend(4u16.to_be_bytes());
    f.extend(height.to_be_bytes());
    f.extend(width.to_be_bytes());
    f.extend(8u16.to_be_bytes());
    f.extend(3u16.to_be_bytes());
    f.extend(0u32.to_be_bytes());
    let mut res = Vec::new();
    if let Some(icc) = icc {
        res.extend(b"8BIM");
        res.extend(1039u16.to_be_bytes());
        res.extend([0u8, 0]);
        res.extend((icc.len() as u32).to_be_bytes());
        res.extend(icc);
        if icc.len() % 2 == 1 {
            res.push(0);
        }
    }
    f.extend((res.len() as u32).to_be_bytes());
    f.extend(res);
    // Layer section: layer info of length 2 holding count -1.
    f.extend(6u32.to_be_bytes());
    f.extend(2u32.to_be_bytes());
    f.extend((-1i16).to_be_bytes());
    f.extend(1u16.to_be_bytes()); // RLE
    let mut rows = Vec::new();
    let mut lengths = Vec::new();
    for c in 0..4 {
        for y in 0..height as usize {
            // Literal runs of up to 128 bytes.
            let row: Vec<u8> = (0..width as usize).map(|x| rgba[(y * width as usize + x) * 4 + c]).collect();
            let mut enc = Vec::new();
            for chunk in row.chunks(128) {
                enc.push((chunk.len() - 1) as u8);
                enc.extend(chunk);
            }
            lengths.push(enc.len() as u16);
            rows.extend(enc);
        }
    }
    for l in lengths {
        f.extend(l.to_be_bytes());
    }
    f.extend(rows);
    f
}
