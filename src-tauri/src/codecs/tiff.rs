//! TIFF encoding: 8/16-bit integer and 32-bit float, gray/RGB with optional alpha, Deflate
//! compression with a predictor, ICC (tag 34675) and XMP (tag 700).

use std::{borrow::Cow, io::Cursor};

use image::DynamicImage;
use tiff::{
    encoder::{Compression, DeflateLevel, ImageEncoder, TiffEncoder, TiffKind, TiffValue, colortype},
    tags::{ExtraSamples, Predictor, Tag, Type},
};

use crate::{
    error::{Error, Result},
    metadata::Metadata,
    registry::FormatId,
};

/// A byte string written with the TIFF UNDEFINED type, as the ICC and XMP tags require.
struct Undefined<'a>(&'a [u8]);

impl TiffValue for Undefined<'_> {
    const BYTE_LEN: u8 = 1;
    const FIELD_TYPE: Type = Type::UNDEFINED;
    fn count(&self) -> usize {
        self.0.len()
    }
    fn data(&self) -> Cow<'_, [u8]> {
        Cow::Borrowed(self.0)
    }
}

/// A byte string written with the TIFF BYTE type (XMP's registered type).
struct Bytes<'a>(&'a [u8]);

impl TiffValue for Bytes<'_> {
    const BYTE_LEN: u8 = 1;
    const FIELD_TYPE: Type = Type::BYTE;
    fn count(&self) -> usize {
        self.0.len()
    }
    fn data(&self) -> Cow<'_, [u8]> {
        Cow::Borrowed(self.0)
    }
}

pub fn encode(image: &DynamicImage, meta: &Metadata) -> Result<Vec<u8>> {
    let err = |e: tiff::TiffError| Error::encode(FormatId::Tiff, e);
    let mut out = Cursor::new(Vec::new());
    let (w, h) = (image.width(), image.height());
    let bytes = image.as_bytes().len() as u64;
    // Classic TIFF tops out at 4 GiB; switch to BigTIFF before that.
    let big = bytes > 3_500_000_000;
    let predictor = match image {
        DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_) => Predictor::None,
        _ => Predictor::Horizontal,
    };
    let compression = Compression::Deflate(DeflateLevel::Balanced);

    macro_rules! write {
        ($kind:ident, $ct:ty, $data:expr, $alpha:expr) => {{
            let mut enc = TiffEncoder::<_, $kind>::new_generic(&mut out)
                .map_err(err)?
                .with_compression(compression)
                .with_predictor(predictor);
            let mut img: ImageEncoder<_, $ct, $kind> = enc.new_image::<$ct>(w, h).map_err(err)?;
            tags(&mut img, meta, $alpha).map_err(err)?;
            img.write_data($data).map_err(err)?;
        }};
    }
    macro_rules! dispatch {
        ($kind:ident) => {
            match image {
                DynamicImage::ImageLuma8(b) => write!($kind, colortype::Gray8, b.as_raw(), false),
                DynamicImage::ImageLuma16(b) => write!($kind, colortype::Gray16, b.as_raw(), false),
                DynamicImage::ImageRgb8(b) => write!($kind, colortype::RGB8, b.as_raw(), false),
                DynamicImage::ImageRgb16(b) => write!($kind, colortype::RGB16, b.as_raw(), false),
                DynamicImage::ImageRgb32F(b) => write!($kind, colortype::RGB32Float, b.as_raw(), false),
                DynamicImage::ImageRgba8(b) => write!($kind, colortype::RGBA8, b.as_raw(), true),
                DynamicImage::ImageRgba16(b) => write!($kind, colortype::RGBA16, b.as_raw(), true),
                DynamicImage::ImageRgba32F(b) => write!($kind, colortype::RGBA32Float, b.as_raw(), true),
                _ => return Err(Error::Internal("TIFF encoder received an unprepared buffer".into())),
            }
        };
    }
    if big {
        dispatch!(TiffKindBig);
    } else {
        dispatch!(TiffKindStandard);
    }
    Ok(out.into_inner())
}

use tiff::encoder::{TiffKindBig, TiffKindStandard};

fn tags<W: std::io::Write + std::io::Seek, C: colortype::ColorType, K: TiffKind>(
    img: &mut ImageEncoder<'_, W, C, K>,
    meta: &Metadata,
    alpha: bool,
) -> tiff::TiffResult<()> {
    let dir = img.encoder();
    if alpha {
        // The 4th sample is straight (unassociated) alpha. Written directly because the
        // encoder's extra_samples() would add a 5th sample instead of labelling the 4th.
        dir.write_tag(Tag::ExtraSamples, &[ExtraSamples::UnassociatedAlpha.to_u16()][..])?;
    }
    dir.write_tag(Tag::Software, "Pictotoy")?;
    if let Some(icc) = &meta.icc {
        dir.write_tag(Tag::IccProfile, Undefined(icc))?;
    }
    if let Some(xmp) = &meta.xmp {
        dir.write_tag(Tag::Unknown(700), Bytes(xmp))?;
    }
    Ok(())
}
