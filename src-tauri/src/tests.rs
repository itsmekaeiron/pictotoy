//! Cross-format tests: every source layout through every writable target, decoded again.
//!
//! Lossless targets must reproduce the encoded pixels exactly; lossy ones must clear a PSNR
//! floor. ICC profiles must come back byte-identical, EXIF/XMP must survive (or GPS must be
//! gone when stripping), and bit depth / alpha must be kept wherever the target can hold them.

use image::{DynamicImage, ImageBuffer, Rgb, Rgb32FImage, Rgba};

use crate::{
    codecs::{self, Decoded, SourceInfo},
    color,
    metadata::{self, Metadata},
    pipeline::{self, ConvertSettings, Severity},
    registry::{self, FormatId},
};

const W: u32 = 67; // odd sizes catch stride and chroma-siting bugs
const H: u32 = 45;

/// Deterministic noise so lossless round-trips are tested on non-trivial data.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
}

/// A smooth gradient with mild noise: realistic for lossy PSNR, hard for lossless.
fn sample16(x: u32, y: u32, c: u32, rng: &mut Lcg, noise: u32) -> u16 {
    let base = (x * 65535 / W + y * 30000 / H + c * 9000) % 65536;
    (base as i64 + (rng.next() % (2 * noise + 1)) as i64 - noise as i64).clamp(0, 65535) as u16
}

/// Noisy content: ±2 levels at 8 bits on every channel. The hardest case for lossless coders.
fn rgba16() -> ImageBuffer<Rgba<u16>, Vec<u16>> {
    rgba16_with_noise(512)
}

/// Photo-like content for lossy tests: gradients with sub-level grain.
fn rgba16_with_noise(noise: u32) -> ImageBuffer<Rgba<u16>, Vec<u16>> {
    let mut rng = Lcg(7);
    ImageBuffer::from_fn(W, H, |x, y| {
        let a = if x < 8 {
            0
        } else if x < 16 {
            32768
        } else {
            65535
        };
        Rgba([
            sample16(x, y, 0, &mut rng, noise),
            sample16(x, y, 1, &mut rng, noise),
            sample16(x, y, 2, &mut rng, noise),
            a,
        ])
    })
}

fn sources() -> Vec<(&'static str, DynamicImage)> {
    let rgba16 = DynamicImage::ImageRgba16(rgba16());
    let mut rng = Lcg(3);
    let float: Rgb32FImage = ImageBuffer::from_fn(W, H, |x, y| {
        Rgb([x as f32 / W as f32, y as f32 / H as f32, (rng.next() % 1000) as f32 / 999.0])
    });
    vec![
        ("rgb8", DynamicImage::ImageRgb8(rgba16.to_rgb8())),
        ("rgba8", DynamicImage::ImageRgba8(rgba16.to_rgba8())),
        ("rgb16", DynamicImage::ImageRgb16(rgba16.to_rgb16())),
        ("rgba16", rgba16.clone()),
        ("l8", DynamicImage::ImageLuma8(rgba16.to_luma8())),
        ("l16", DynamicImage::ImageLuma16(rgba16.to_luma16())),
        ("rgb32f", DynamicImage::ImageRgb32F(float)),
    ]
}

fn test_metadata(gray: bool) -> Metadata {
    let icc = if gray {
        lcms2::Profile::new_gray(&lcms2::CIExyY { x: 0.3127, y: 0.3290, Y: 1.0 }, &lcms2::ToneCurve::new(2.2))
            .unwrap()
            .icc()
            .unwrap()
    } else {
        color::test_p3_icc()
    };
    Metadata {
        icc: Some(icc),
        exif: Some(metadata::exif::build_test_exif(1, Some((52.37, 4.89)))),
        xmp: Some(
            br#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:exif="http://ns.adobe.com/exif/1.0/" xmlns:dc="http://purl.org/dc/elements/1.1/" exif:GPSLatitude="52,22.2N"><dc:creator>Test</dc:creator></rdf:Description></rdf:RDF></x:xmpmeta>"#
                .to_vec(),
        ),
    }
}

fn decoded(image: DynamicImage) -> Decoded {
    let (bit_depth, float, channels, alpha, grayscale) = codecs::layout_of(&image);
    Decoded {
        meta: test_metadata(grayscale),
        info: SourceInfo {
            format: FormatId::Png,
            width: image.width(),
            height: image.height(),
            bit_depth,
            float,
            channels,
            alpha,
            grayscale,
            cicp: None,
            gain_map: false,
            animated: false,
            cmyk: false,
            decoder: "test",
            orientation: 1,
            frames: 1,
            pages: None,
            rendered_dpi: None,
        },
        image,
        frames: Vec::new(),
    }
}

fn settings(format: FormatId, lossless: bool) -> ConvertSettings {
    ConvertSettings {
        format,
        lossless,
        quality: registry::spec(format).default_quality,
        keep_metadata: true,
        strip_gps: false,
        background: [255, 255, 255],
        verify: true,
        upscale: None,
        max_edge: None,
        retouch: None,
        look: None,
        frame: None,
        variants: Vec::new(),
    }
}

/// Targets that carry the source's color profile (the others convert to sRGB; tested separately).
fn writable() -> Vec<FormatId> {
    [FormatId::Jpeg, FormatId::Png, FormatId::Webp, FormatId::Tiff, FormatId::Avif, FormatId::Jxl, FormatId::Pdf]
        .into_iter()
        .filter(|&f| registry::availability(f).write)
        .collect()
}

#[test]
fn avif_is_available_in_default_builds() {
    if cfg!(feature = "libheif") {
        assert!(registry::availability(FormatId::Avif).write, "libheif was built without an AV1 encoder");
        assert!(registry::availability(FormatId::Avif).read, "libheif was built without an AV1 decoder");
    }
}

#[test]
fn lossless_round_trips_are_pixel_identical() {
    for (name, image) in sources() {
        let src = decoded(image);
        for format in writable() {
            let spec = registry::spec(format);
            if !spec.lossless {
                continue;
            }
            let s = settings(format, true);
            let pipeline::Encoded { bytes, prepared, meta: written, .. } =
                pipeline::encode(&src, &s).unwrap_or_else(|e| panic!("{name}→{format}: {e}"));
            let out = pipeline::decode_output(&bytes, format).unwrap_or_else(|e| panic!("{name}→{format} decode: {e}"));
            let bits = pipeline::output_bit_depth(&src.info, format);

            if format == FormatId::Tiff && src.info.float {
                // Float must come back bit-exact as float.
                assert_eq!(
                    out.image.as_rgb32f().map(|b| b.as_raw()),
                    prepared.as_rgb32f().map(|b| b.as_raw()),
                    "{name}→{format}"
                );
            } else {
                let (identical, psnr) = pipeline::compare(&prepared, &out.image, bits);
                assert!(identical, "{name}→{format}: pixels differ (PSNR {psnr:?})");
            }

            // Bit depth kept wherever the target can hold it.
            let expected_bits = if src.info.float && spec.float { 32 } else { bits };
            assert_eq!(out.info.bit_depth, expected_bits, "{name}→{format}: bit depth");
            if src.info.bit_depth == 16 && spec.bit_depths.contains(&16) {
                assert_eq!(out.info.bit_depth, 16, "{name}→{format}: 16-bit not kept");
            }
            // Alpha kept wherever the target can hold it.
            assert_eq!(out.info.alpha, src.info.alpha && spec.alpha, "{name}→{format}: alpha");
            // Profile byte-identical to what was written (JPEG XL may store an equivalent
            // enumerated encoding instead, which renders identically).
            if format == FormatId::Jxl {
                assert!(
                    color::equivalent(out.meta.icc.as_deref().unwrap(), written.icc.as_deref().unwrap()),
                    "{name}→{format}: ICC"
                );
            } else {
                assert_eq!(out.meta.icc, written.icc, "{name}→{format}: ICC");
            }
            assert!(out.meta.icc.is_some(), "{name}→{format}: ICC lost");
        }
    }
}

/// Photo-like content: smooth, non-wrapping gradients in different directions per channel,
/// with sensor-like grain.
fn photo() -> DynamicImage {
    let mut rng = Lcg(11);
    let (w, h) = (256u32, 192u32);
    DynamicImage::ImageRgba16(ImageBuffer::from_fn(w, h, |x, y| {
        let mut grain = || (rng.next() % 193) as i64 - 96;
        let r = (x * 65535 / (w - 1)) as i64 + grain();
        let g = (y * 65535 / (h - 1)) as i64 + grain();
        let b = ((x + y) * 65535 / (w + h - 2)) as i64 + grain();
        let a = if x < 16 { 0 } else { 65535 };
        Rgba([r.clamp(0, 65535) as u16, g.clamp(0, 65535) as u16, b.clamp(0, 65535) as u16, a])
    }))
}

/// Default lossy settings must be visually lossless on photo-like content.
#[test]
fn lossy_round_trips_meet_psnr_floor() {
    let photo = photo();
    let images = [
        ("rgb8", DynamicImage::ImageRgb8(photo.to_rgb8())),
        ("rgba8", DynamicImage::ImageRgba8(photo.to_rgba8())),
        ("rgb16", DynamicImage::ImageRgb16(photo.to_rgb16())),
        ("l8", DynamicImage::ImageLuma8(photo.to_luma8())),
    ];
    for (name, image) in images {
        let src = decoded(image);
        for format in writable() {
            if !registry::spec(format).lossy {
                continue;
            }
            let floor = match format {
                FormatId::Jpeg => 45.0,
                FormatId::Webp => 40.0, // always 4:2:0
                _ => 45.0,
            };
            let s = settings(format, false);
            let pipeline::Encoded { bytes, prepared, .. } = pipeline::encode(&src, &s).unwrap();
            let out = pipeline::decode_output(&bytes, format).unwrap();
            let (identical, psnr) = pipeline::compare(&prepared, &out.image, 8);
            let psnr = if identical { f64::INFINITY } else { psnr.unwrap() };
            eprintln!("{name}→{format} q{}: {psnr:.1} dB, {} bytes", s.quality, bytes.len());
            assert!(psnr > floor, "{name}→{format} q{}: PSNR {psnr:.1} dB < {floor}", s.quality);
        }
    }
}

#[test]
fn metadata_survives_every_target() {
    let src = decoded(sources().remove(0).1);
    for format in writable() {
        let spec = registry::spec(format);
        let s = settings(format, spec.default_lossless);
        let pipeline::Encoded { bytes, meta: written, .. } = pipeline::encode(&src, &s).unwrap();
        let out = pipeline::decode_output(&bytes, format).unwrap();
        assert_eq!(out.meta.icc, src.meta.icc, "{format}: ICC must be byte-identical");
        assert_eq!(out.meta.exif.is_some(), spec.metadata.exif, "{format}: EXIF");
        assert_eq!(out.meta.xmp.is_some(), spec.metadata.xmp, "{format}: XMP");
        if spec.metadata.exif {
            assert_eq!(out.meta.exif, written.exif, "{format}: EXIF bytes");
            assert!(metadata::exif::has_gps(out.meta.exif.as_ref().unwrap()), "{format}: GPS dropped without asking");
        }
        if spec.metadata.xmp {
            assert_eq!(out.meta.xmp, src.meta.xmp, "{format}: XMP bytes");
        }
    }
}

#[test]
fn strip_gps_removes_location_from_exif_and_xmp() {
    let src = decoded(sources().remove(0).1);
    for format in writable() {
        let mut s = settings(format, registry::spec(format).default_lossless);
        s.strip_gps = true;
        let pipeline::Encoded { bytes, .. } = pipeline::encode(&src, &s).unwrap();
        let out = pipeline::decode_output(&bytes, format).unwrap();
        let summary = out.meta.summary();
        assert!(!summary.gps, "{format}: GPS still present");
        if let Some(xmp) = &out.meta.xmp {
            assert!(String::from_utf8_lossy(xmp).contains("<dc:creator>Test</dc:creator>"), "{format}: other XMP lost");
        }
        // Raw bytes: the latitude rational (52/1) must be gone from the whole file.
        assert!(!bytes.windows(8).any(|w| w == [52, 0, 0, 0, 1, 0, 0, 0]), "{format}: GPS bytes remain");
    }
}

#[test]
fn strip_metadata_keeps_the_profile() {
    let src = decoded(sources().remove(0).1);
    for format in writable() {
        let mut s = settings(format, registry::spec(format).default_lossless);
        s.keep_metadata = false;
        let pipeline::Encoded { bytes, .. } = pipeline::encode(&src, &s).unwrap();
        let out = pipeline::decode_output(&bytes, format).unwrap();
        assert!(out.meta.exif.is_none() && out.meta.xmp.is_none(), "{format}");
        assert_eq!(out.meta.icc, src.meta.icc, "{format}: the profile must never be stripped");
    }
}

#[test]
fn gray_profile_is_converted_for_rgb_only_targets() {
    let src = decoded(DynamicImage::ImageLuma8(DynamicImage::ImageRgba16(rgba16()).to_luma8()));
    let s = settings(FormatId::Webp, true);
    let pipeline::Encoded { bytes, .. } = pipeline::encode(&src, &s).unwrap();
    let out = codecs::decode(&bytes).unwrap();
    assert_eq!(out.meta.icc.as_deref().and_then(color::icc_color_space), Some(*b"RGB "));
}

#[test]
fn jpeg_flattens_alpha_onto_the_background() {
    let mut img = rgba16();
    for p in img.pixels_mut() {
        p[3] = 0;
    }
    let src = decoded(DynamicImage::ImageRgba16(img));
    let mut s = settings(FormatId::Jpeg, false);
    s.background = [255, 0, 0];
    let pipeline::Encoded { bytes, .. } = pipeline::encode(&src, &s).unwrap();
    let out = codecs::decode(&bytes).unwrap().image.to_rgb8();
    let p = out.get_pixel(W / 2, H / 2);
    assert!(p[0] > 240 && p[1] < 15 && p[2] < 15, "{p:?}");
}

#[test]
fn cicp_only_sources_get_an_equivalent_icc_profile() {
    let mut src = decoded(sources().remove(0).1);
    src.meta.icc = None;
    src.info.cicp = Some(color::Cicp { primaries: 12, transfer: 13, matrix: 6, full_range: true });
    let pipeline::Encoded { bytes, .. } = pipeline::encode(&src, &settings(FormatId::Png, true)).unwrap();
    let out = codecs::decode(&bytes).unwrap();
    assert_eq!(out.meta.summary().icc_description.as_deref(), Some("Display P3 (sRGB)"));
}

#[test]
fn orientation_is_applied_and_reset() {
    // A real JPEG carrying EXIF orientation 6 (rotate 90° clockwise to display).
    let mut src = decoded(DynamicImage::ImageRgb8(DynamicImage::ImageRgba16(rgba16()).to_rgb8()));
    src.meta.exif = Some(metadata::exif::build_test_exif(6, None));
    let pipeline::Encoded { bytes: jpeg, .. } = pipeline::encode(&src, &settings(FormatId::Jpeg, false)).unwrap();
    let decoded = codecs::decode(&jpeg).unwrap();
    assert_eq!((decoded.image.width(), decoded.image.height()), (H, W), "pixels must be upright");
    assert_eq!(decoded.info.orientation, 6);
    assert_eq!(metadata::exif::orientation(decoded.meta.exif.as_ref().unwrap()), Some(1));
}

#[test]
fn planner_announces_losses() {
    let inspect = |d: &Decoded| pipeline::Inspection {
        info: d.info.clone(),
        metadata: d.meta.summary(),
        file_size: 0,
        exif_unreadable: false,
    };
    let rgba16 = decoded(DynamicImage::ImageRgba16(rgba16()));
    let webp_lossy = pipeline::plan(&inspect(&rgba16), &settings(FormatId::Webp, false));
    assert!(webp_lossy.iter().any(|w| w.kind == "chromaSubsampled"));
    let kinds =
        |s: &ConvertSettings| pipeline::plan(&inspect(&rgba16), s).into_iter().map(|w| w.kind).collect::<Vec<_>>();

    let jpeg = kinds(&settings(FormatId::Jpeg, false));
    assert!(
        jpeg.contains(&"alphaFlattened") && jpeg.contains(&"bitDepthReduced") && jpeg.contains(&"lossy"),
        "{jpeg:?}"
    );
    assert!(kinds(&settings(FormatId::Png, true)).iter().all(|k| *k != "bitDepthReduced" && *k != "alphaFlattened"));
    assert!(kinds(&settings(FormatId::Tiff, true)).contains(&"metadataDropped"));

    let mut hdr = rgba16.clone();
    hdr.info.cicp = Some(color::Cicp { primaries: 9, transfer: 16, matrix: 9, full_range: false });
    let blocks = pipeline::plan(&inspect(&hdr), &settings(FormatId::Png, true));
    assert!(
        blocks
            .iter()
            .any(|w| w.kind == "hdrToSdr" && w.severity == Severity::Block && w.suggestion == Some(FormatId::Avif))
    );
    assert!(
        !pipeline::plan(&inspect(&hdr), &settings(FormatId::Avif, true)).iter().any(|w| w.severity == Severity::Block)
    );
}

/// Framing keeps everything a lossless save keeps, and the EXIF says the new size.
#[test]
fn framing_keeps_profile_depth_alpha_and_metadata_and_records_the_new_size() {
    use crate::frame::{CropRect, FrameSettings};
    use metadata::exif_writer::{build, Value};
    let frames = [
        // Exact: turn, flip and crop move whole pixels.
        FrameSettings { quarter: 1, flip_v: true, aspect: Some([1, 1]), ..Default::default() },
        FrameSettings { crop: Some(CropRect { x: 0.1, y: 0.2, w: 0.5, h: 0.5 }), ..Default::default() },
        // Resampled.
        FrameSettings { quarter: 3, angle: -4.0, ..Default::default() },
    ];
    for (name, img) in sources() {
        for f in frames {
            let mut src = decoded(img.clone());
            src.meta.exif = Some(build(
                vec![(0x0100, Value::Short(W as u16)), (0x0101, Value::Short(H as u16)), (0x0112, Value::Short(1))],
                vec![(0xA002, Value::Long(W)), (0xA003, Value::Short(H as u16))],
                vec![],
            ));
            let format = if src.info.float { FormatId::Tiff } else { FormatId::Png };
            let s = ConvertSettings { frame: Some(f), ..settings(format, true) };
            let asked = std::cell::Cell::new(false);
            let framed = pipeline::framed(src.clone(), &s, &|| {
                asked.set(true);
                Ok(Vec::new())
            })
            .unwrap();
            assert!(!asked.get(), "{name}: faces looked for without the faces anchor");
            let p = crate::frame::resolve(&f, W, H, &[]);
            assert_eq!((framed.image.width(), framed.image.height()), p.out, "{name} {f:?}");
            assert_eq!((framed.info.width, framed.info.height), p.out);
            assert_eq!(framed.image.color(), src.image.color(), "{name}: layout and depth kept");
            if f.angle == 0.0 {
                // Exact moves: every output pixel is a source pixel.
                let turned = src.image.rotate90();
                let turned = if f.quarter == 1 { turned } else { src.image.clone() };
                let turned = if f.flip_v { turned.flipv() } else { turned };
                let [x, y, w, h] = p.rect.map(|v| v as u32);
                assert_eq!(framed.image, turned.crop_imm(x, y, w, h), "{name} {f:?}");
            }
            let encoded = pipeline::encode(&framed, &s).unwrap();
            let out = pipeline::decode_output(&encoded.bytes, format).unwrap();
            assert_eq!((out.image.width(), out.image.height()), p.out, "{name}");
            assert_eq!(out.image, framed.image, "{name}: lossless after framing");
            assert_eq!(out.meta.icc, src.meta.icc, "{name}: ICC byte-identical");
            assert_eq!(out.meta.xmp, src.meta.xmp, "{name}: XMP kept");
            // TIFF doesn't carry EXIF yet (the planner says so); PNG does.
            if format == FormatId::Png {
                let written = encoded.meta.exif.as_deref().unwrap();
                assert_eq!(metadata::exif::dimensions(written), Some(p.out), "{name}: EXIF size");
                assert_eq!(metadata::exif::orientation(written), Some(1));
                assert_eq!(out.meta.exif.as_deref(), Some(written), "{name}: EXIF written");
            }
        }
    }
}

/// Filling around keeps the photo's own pixels, its depth, profile and metadata, and says what
/// it did.
#[test]
fn a_fill_keeps_the_photo_exact_and_everything_a_lossless_save_keeps() {
    use crate::frame::{Fill, FrameSettings};
    for fill in [Fill::Blur, Fill::Mirror, Fill::Color { color: [200, 30, 40] }] {
        let f = FrameSettings { aspect: Some([1, 1]), fill: Some(fill), ..Default::default() };
        for (name, img) in sources() {
            let src = decoded(img.clone());
            let format = if src.info.float { FormatId::Tiff } else { FormatId::Png };
            let s = ConvertSettings { frame: Some(f), ..settings(format, true) };
            let framed = pipeline::framed(src.clone(), &s, &|| panic!("faces aren't needed to fill")).unwrap();
            let p = crate::frame::resolve(&f, W, H, &[]);
            assert_eq!((framed.image.width(), framed.image.height()), p.out, "{name} {fill:?}");
            assert_eq!(framed.image.width(), framed.image.height());
            let (iw, ih) = p.inner();
            let photo = framed.image.crop_imm(p.pad.0, p.pad.1, iw, ih);
            if !matches!(fill, Fill::Color { .. }) || src.image.color().has_color() {
                assert_eq!(framed.image.color(), src.image.color(), "{name} {fill:?}: layout and depth kept");
                assert_eq!(photo, src.image, "{name} {fill:?}: the photo untouched");
            } else {
                // Grey photo, coloured fill: made colour, same values and depth.
                assert!(framed.image.color().has_color());
                assert_eq!(framed.image.color().bits_per_pixel() / framed.image.color().channel_count() as u16, src.image.color().bits_per_pixel() / src.image.color().channel_count() as u16);
                assert_eq!(photo.to_rgba16(), src.image.to_rgba16(), "{name} {fill:?}: the photo untouched");
            }
            let encoded = pipeline::encode(&framed, &s).unwrap();
            let out = pipeline::decode_output(&encoded.bytes, format).unwrap();
            assert_eq!(out.image, framed.image, "{name}: lossless after filling");
            if framed.image.color().has_color() == src.image.color().has_color() {
                assert_eq!(out.meta.icc, src.meta.icc, "{name}: ICC byte-identical");
            } else {
                // A grey profile on what is now a colour image: its RGB equivalent, as for any.
                let gray = src.meta.icc.as_deref().unwrap();
                assert_eq!(out.meta.icc, Some(crate::color::gray_icc_to_rgb(gray).unwrap()), "{name}: grey profile as RGB");
            }
        }
    }
    let inspect = |d: &Decoded| pipeline::Inspection { info: d.info.clone(), metadata: d.meta.summary(), file_size: 0, exif_unreadable: false };
    let small = decoded(DynamicImage::ImageRgb8(image::RgbImage::new(400, 300)));
    let f = FrameSettings { aspect: Some([4, 5]), fill: Some(Fill::Blur), ..Default::default() };
    let w = pipeline::plan(&inspect(&small), &ConvertSettings { frame: Some(f), ..settings(FormatId::Png, true) });
    let framed = w.iter().find(|w| w.kind == "framed").expect("framing announced");
    assert_eq!(framed.message, "Filled out to 400 × 500 with a blur of the photo.");
    assert!(!w.iter().any(|w| w.kind == "cropSmall"), "nothing is cut, so nothing is small");
}

/// With the faces anchor and no one in the photo, the crop goes to what stands out.
#[test]
fn with_no_faces_the_crop_goes_to_what_stands_out() {
    use crate::frame::{Anchor, FrameSettings};
    let mut img = image::RgbImage::from_pixel(400, 300, image::Rgb([90, 110, 100]));
    for y in 120..180 {
        for x in 330..390 {
            img.put_pixel(x, y, image::Rgb([240, 40, 30]));
        }
    }
    let src = decoded(DynamicImage::ImageRgb8(img));
    let f = FrameSettings { aspect: Some([1, 1]), anchor: Anchor::Faces, ..Default::default() };
    let s = ConvertSettings { frame: Some(f), ..settings(FormatId::Png, true) };
    let asked = std::cell::Cell::new(false);
    let framed = pipeline::framed(src.clone(), &s, &|| {
        asked.set(true);
        Ok(Vec::new())
    })
    .unwrap();
    assert!(asked.get(), "faces are looked for first");
    // The square slid right to the red patch, as far as the photo goes.
    assert_eq!(framed.image, src.image.crop_imm(100, 0, 300, 300));
}

#[test]
fn the_planner_sees_the_framed_size_and_leaves_animations_alone() {
    use crate::frame::{CropRect, FrameSettings};
    let inspect = |d: &Decoded| pipeline::Inspection {
        info: d.info.clone(),
        metadata: d.meta.summary(),
        file_size: 0,
        exif_unreadable: false,
    };
    let mut big = decoded(DynamicImage::ImageRgb8(image::RgbImage::new(4000, 3000)));
    let crop = FrameSettings { crop: Some(CropRect { x: 0.0, y: 0.0, w: 0.25, h: 0.25 }), ..Default::default() };
    let s = ConvertSettings { frame: Some(crop), max_edge: Some(2048), ..settings(FormatId::Png, true) };
    let w = pipeline::plan(&inspect(&big), &s);
    let framed = w.iter().find(|w| w.kind == "framed").expect("framing announced");
    assert!(framed.message.contains("1000 × 750"), "{}", framed.message);
    assert!(w.iter().any(|w| w.kind == "cropSmall"));
    // The resize is planned from the crop, which is already small enough.
    assert!(w.iter().any(|w| w.kind == "resizeKept" && w.message.contains("1000 × 750")));
    // Upscaling answers it.
    let up = Some(crate::upscale::UpscaleSettings { factor: 2, model: crate::upscale::Model::Lanczos, denoise: 0 });
    let w = pipeline::plan(&inspect(&big), &ConvertSettings { upscale: up, ..s.clone() });
    assert!(!w.iter().any(|w| w.kind == "cropSmall"));
    assert!(w.iter().any(|w| w.kind == "upscaled" && w.message.contains("2000 × 1500")));
    // A turn alone isn't a crop.
    let turn = ConvertSettings { frame: Some(FrameSettings { quarter: 1, ..Default::default() }), ..settings(FormatId::Png, true) };
    let w = pipeline::plan(&inspect(&big), &turn);
    assert!(w.iter().any(|w| w.kind == "framed" && w.message == "Turned or flipped."));
    assert!(!w.iter().any(|w| w.kind == "cropSmall"));
    // Animations kept as animations aren't framed, and say so.
    big.info.animated = true;
    big.info.frames = 3;
    let w = pipeline::plan(&inspect(&big), &ConvertSettings { format: FormatId::Webp, ..s });
    assert!(w.iter().any(|w| w.kind == "frameAnimation"));
    assert!(!w.iter().any(|w| w.kind == "framed"));
}

#[test]
fn convert_writes_atomically_and_never_overwrites_the_source() {
    let dir = tempfile::tempdir().unwrap();
    let src_path = dir.path().join("photo.png");
    let src = decoded(DynamicImage::ImageRgb8(DynamicImage::ImageRgba16(rgba16()).to_rgb8()));
    let pipeline::Encoded { bytes: png, .. } = pipeline::encode(&src, &settings(FormatId::Png, true)).unwrap();
    std::fs::write(&src_path, &png).unwrap();

    let output =
        pipeline::OutputSettings { dir: None, template: "{name}".into(), conflict: pipeline::Conflict::Rename };
    // Same format, same name: must rename, not overwrite.
    let report = pipeline::convert(&src_path, &settings(FormatId::Png, true), &output).unwrap();
    assert_eq!(report.output.as_deref(), Some(dir.path().join("photo (1).png").as_path()));
    let verify = report.verify.unwrap();
    assert!(verify.pixels_identical && verify.icc_identical && verify.exif.output && verify.xmp.output);

    let overwrite = pipeline::OutputSettings { conflict: pipeline::Conflict::Overwrite, ..output.clone() };
    assert!(matches!(
        pipeline::convert(&src_path, &settings(FormatId::Png, true), &overwrite),
        Err(crate::error::Error::WouldOverwriteSource(_))
    ));
    let skip = pipeline::OutputSettings { conflict: pipeline::Conflict::Skip, ..output };
    assert!(pipeline::convert(&src_path, &settings(FormatId::Png, true), &skip).unwrap().output.is_none());
    // No temp files left behind.
    let leftovers: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().contains("pictotoy-tmp"))
        .collect();
    assert!(leftovers.is_empty());
}

/// Real-world samples: every file in `fixtures/` (or `PICTOTOY_FIXTURES`) must decode, and
/// convert to PNG with its profile and metadata intact. HEIC files are also decoded by libheif
/// alone and compared with the OS decoder's pixels.
#[test]
fn fixtures_convert_without_losing_metadata() {
    let dir = std::env::var("PICTOTOY_FIXTURES")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures"));
    let Ok(entries) = std::fs::read_dir(&dir) else { return };
    let mut checked = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        if !registry::is_supported_path(&path) {
            continue;
        }
        let (bytes, src) = codecs::open(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let pipeline::Encoded { bytes: png, .. } = pipeline::encode(&src, &settings(FormatId::Png, true)).unwrap();
        let out = codecs::decode(&png).unwrap();
        assert_eq!(out.meta.exif.is_some(), src.meta.exif.is_some(), "{}: EXIF", path.display());
        assert_eq!(out.meta.xmp.is_some(), src.meta.xmp.is_some(), "{}: XMP", path.display());
        assert_eq!(
            out.meta.icc.is_some(),
            src.meta.icc.is_some() || src.info.cicp.is_some(),
            "{}: ICC",
            path.display()
        );

        #[cfg(feature = "libheif")]
        if src.info.format == FormatId::Heic && src.info.decoder != "libheif" {
            let lib = codecs::heif::decode_libheif_only(&bytes).unwrap();
            let (same, psnr) = pipeline::compare(&src.image, &lib.image, 8);
            eprintln!("{}: {} vs libheif: identical={same} PSNR={psnr:.1?}", path.display(), src.info.decoder);
            assert!(
                same || psnr.unwrap() > 30.0,
                "{}: {} and libheif disagree (PSNR {psnr:?})",
                path.display(),
                src.info.decoder
            );
        }
        eprintln!(
            "{}: {:?} {}x{} {}-bit via {}; icc={} exif={} xmp={} cicp={:?}",
            path.display(),
            src.info.format,
            src.info.width,
            src.info.height,
            src.info.bit_depth,
            src.info.decoder,
            src.meta.icc.is_some(),
            src.meta.exif.is_some(),
            src.meta.xmp.is_some(),
            src.info.cicp
        );
        checked += 1;
    }
    eprintln!("checked {checked} fixture(s) in {}", dir.display());
}

// ---------------------------------------------------------------------------------------------
// Batches: worker pool, pause/cancel, output-name claims.

mod batch {
    use std::{
        path::{Path, PathBuf},
        sync::{Arc, Mutex},
        time::Duration,
    };

    use image::DynamicImage;

    use super::{decoded, rgba16, settings};
    use crate::{
        jobs::{Event, ItemState, JobItem, Scheduler},
        pipeline::{self, Conflict, OutputSettings},
        registry::FormatId,
    };

    /// A small PNG whose pixels depend on `seed`, so outputs can be traced back to sources.
    fn write_png(path: &Path, seed: u8) -> DynamicImage {
        let mut img = DynamicImage::ImageRgba16(rgba16()).to_rgb8();
        for p in img.pixels_mut() {
            p.0[0] = p.0[0].wrapping_add(seed.wrapping_mul(37));
        }
        let img = DynamicImage::ImageRgb8(img);
        let pipeline::Encoded { bytes, .. } =
            pipeline::encode(&decoded(img.clone()), &settings(FormatId::Png, true)).unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
        img
    }

    fn read_png(path: &Path) -> DynamicImage {
        image::open(path).unwrap()
    }

    struct Run {
        events: Arc<Mutex<Vec<Event>>>,
    }

    impl Run {
        fn emit(&self) -> crate::jobs::Emit {
            let events = self.events.clone();
            Arc::new(move |e| events.lock().unwrap().push(e))
        }

        fn items(&self) -> Vec<(usize, ItemState)> {
            self.events
                .lock()
                .unwrap()
                .iter()
                .filter_map(|e| match e {
                    Event::Item(i) => Some((i.index, i.state.clone())),
                    Event::Finished(_) => None,
                })
                .collect()
        }

        /// The last state each item reached.
        fn finals(&self, n: usize) -> Vec<ItemState> {
            let items = self.items();
            (0..n).map(|i| items.iter().rev().find(|(j, _)| *j == i).unwrap().1.clone()).collect()
        }

        fn summary(&self) -> crate::jobs::BatchSummary {
            let events = self.events.lock().unwrap();
            let finished: Vec<_> =
                events.iter().filter_map(|e| if let Event::Finished(s) = e { Some(s.clone()) } else { None }).collect();
            assert_eq!(finished.len(), 1, "exactly one Finished event");
            assert!(matches!(events.last(), Some(Event::Finished(_))), "Finished comes last");
            finished[0].clone()
        }
    }

    fn run() -> Run {
        Run { events: Arc::default() }
    }

    fn jobs(paths: &[PathBuf]) -> Vec<JobItem> {
        paths.iter().map(|p| JobItem { path: p.clone(), weight: 1, subjects: None, edits: None }).collect()
    }

    fn out(dir: &Path, conflict: Conflict) -> OutputSettings {
        OutputSettings { dir: Some(dir.join("out")), template: "{name}".into(), conflict }
    }

    fn files_in(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
            .unwrap_or_default();
        names.sort();
        names
    }

    #[test]
    fn a_photo_with_its_own_look_gets_it_and_the_others_keep_the_batch_settings() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a.png"), dir.path().join("b.png"));
        let (img_a, img_b) = (write_png(&a, 3), write_png(&b, 3));
        let mut items = jobs(&[a.clone(), b.clone()]);
        let look = crate::looks::LookSettings { id: crate::looks::LookId::Sakura, strength: 100, recipe: None };
        items[1].edits = Some(pipeline::PhotoEdits { look: Some(look), retouch: None, frame: None });

        let r = run();
        Scheduler::new(2, u64::MAX)
            .start(items, settings(FormatId::Png, true), out(dir.path(), Conflict::Rename), r.emit())
            .wait();
        let output_of = |i: usize| match &r.finals(2)[i] {
            ItemState::Done { report } => report.output.clone().unwrap(),
            other => panic!("{other:?}"),
        };
        assert_eq!(read_png(&output_of(0)).to_rgb8(), img_a.to_rgb8(), "the batch has no look");
        assert_ne!(read_png(&output_of(1)).to_rgb8(), img_b.to_rgb8(), "the photo's own look is applied");
    }

    #[test]
    fn parallel_batch_never_lets_two_items_claim_one_name() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a/photo.png");
        let b = dir.path().join("b/photo.png");
        let (img_a, img_b) = (write_png(&a, 1), write_png(&b, 2));
        let mut paths = vec![a.clone(), b.clone()];
        for i in 0..6 {
            let p = dir.path().join(format!("c/other{i}.png"));
            write_png(&p, 10 + i);
            paths.push(p);
        }

        let r = run();
        let scheduler = Scheduler::new(4, u64::MAX);
        scheduler
            .start(jobs(&paths), settings(FormatId::Png, true), out(dir.path(), Conflict::Rename), r.emit())
            .wait();
        let summary = r.summary();
        assert_eq!((summary.done, summary.failed, summary.cancelled), (8, 0, 0));

        let names = files_in(&dir.path().join("out"));
        assert!(names.contains(&"photo.png".into()) && names.contains(&"photo (1).png".into()), "{names:?}");
        assert_eq!(names.len(), 8, "{names:?}");
        // Each output holds its own source's pixels: nothing was overwritten by a sibling.
        let output_of = |i: usize| match &r.finals(8)[i] {
            ItemState::Done { report } => report.output.clone().unwrap(),
            other => panic!("{other:?}"),
        };
        assert_eq!(read_png(&output_of(0)).to_rgb8(), img_a.to_rgb8());
        assert_eq!(read_png(&output_of(1)).to_rgb8(), img_b.to_rgb8());

        // Every item reported progress before finishing.
        for i in 0..8 {
            let states: Vec<_> = r.items().into_iter().filter(|(j, _)| *j == i).map(|(_, s)| s).collect();
            assert!(matches!(states[0], ItemState::Running { .. }) && states.len() >= 4, "{states:?}");
        }
    }

    #[test]
    fn replace_policy_replaces_old_files_but_not_siblings() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a/photo.png");
        let b = dir.path().join("b/photo.png");
        let (img_a, img_b) = (write_png(&a, 3), write_png(&b, 4));
        std::fs::create_dir_all(dir.path().join("out")).unwrap();
        std::fs::write(dir.path().join("out/photo.png"), b"old").unwrap();

        let r = run();
        Scheduler::new(2, u64::MAX)
            .start(jobs(&[a, b]), settings(FormatId::Png, true), out(dir.path(), Conflict::Overwrite), r.emit())
            .wait();
        assert_eq!(r.summary().done, 2);
        let mut got = [
            read_png(&dir.path().join("out/photo.png")).to_rgb8(),
            read_png(&dir.path().join("out/photo (1).png")).to_rgb8(),
        ];
        got.sort_by_key(|i| i.as_raw()[0]);
        let mut want = [img_a.to_rgb8(), img_b.to_rgb8()];
        want.sort_by_key(|i| i.as_raw()[0]);
        assert_eq!(got, want);
    }

    #[test]
    fn paused_batch_waits_and_cancel_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let paths: Vec<_> = (0..4)
            .map(|i| {
                let p = dir.path().join(format!("in/p{i}.png"));
                write_png(&p, i);
                p
            })
            .collect();
        let scheduler = Scheduler::new(2, u64::MAX);

        // Paused: nothing starts. Resumed: everything finishes.
        let r = run();
        let batch = scheduler.start_with(
            jobs(&paths),
            settings(FormatId::Png, true),
            out(dir.path(), Conflict::Rename),
            r.emit(),
            true,
        );
        std::thread::sleep(Duration::from_millis(200));
        assert!(r.items().is_empty() && !batch.is_finished());
        batch.resume();
        batch.wait();
        assert_eq!(r.summary().done, 4);

        // Cancelled while paused: every item is cancelled and no file appears.
        let r = run();
        let batch = scheduler.start_with(
            jobs(&paths),
            settings(FormatId::Png, true),
            out(dir.path(), Conflict::Rename),
            r.emit(),
            true,
        );
        batch.cancel(None);
        batch.wait();
        let s = r.summary();
        assert_eq!((s.done, s.cancelled), (0, 4));
        assert!(r.finals(4).iter().all(|s| matches!(s, ItemState::Cancelled)));
        assert_eq!(files_in(&dir.path().join("out")).len(), 4, "only the first batch's outputs");
    }

    #[test]
    fn cancelling_one_item_spares_the_rest_and_a_damaged_file_fails_alone() {
        let dir = tempfile::tempdir().unwrap();
        let mut paths: Vec<_> = (0..3)
            .map(|i| {
                let p = dir.path().join(format!("in/p{i}.png"));
                write_png(&p, i);
                p
            })
            .collect();
        let broken = dir.path().join("in/broken.png");
        std::fs::write(&broken, b"\x89PNG\r\n\x1a\nnot really").unwrap();
        paths.push(broken);

        let r = run();
        let batch = Scheduler::new(2, u64::MAX).start_with(
            jobs(&paths),
            settings(FormatId::Png, true),
            out(dir.path(), Conflict::Rename),
            r.emit(),
            true,
        );
        batch.cancel(Some(&paths[1..2]));
        batch.resume();
        batch.wait();
        let finals = r.finals(4);
        assert!(matches!(finals[0], ItemState::Done { .. }) && matches!(finals[2], ItemState::Done { .. }));
        assert!(matches!(finals[1], ItemState::Cancelled), "{:?}", finals[1]);
        assert!(matches!(&finals[3], ItemState::Failed { error } if error.code == "decode"), "{:?}", finals[3]);
        let s = r.summary();
        assert_eq!((s.done, s.cancelled, s.failed), (2, 1, 1));
    }

    #[test]
    fn memory_budget_runs_oversized_items_one_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let paths: Vec<_> = (0..4)
            .map(|i| {
                let p = dir.path().join(format!("in/p{i}.png"));
                write_png(&p, i);
                p
            })
            .collect();
        let r = run();
        // Four slots, but every item weighs more than the whole budget.
        let items = paths.iter().map(|p| JobItem { path: p.clone(), weight: 10, subjects: None, edits: None }).collect();
        Scheduler::new(4, 5)
            .start(items, settings(FormatId::Png, true), out(dir.path(), Conflict::Rename), r.emit())
            .wait();
        assert_eq!(r.summary().done, 4);
        // With one item admitted at a time, each item's events form one unbroken run.
        let order: Vec<usize> = r.items().into_iter().map(|(i, _)| i).collect();
        let mut runs = order.clone();
        runs.dedup();
        assert_eq!(runs.len(), 4, "items interleaved: {order:?}");
    }
}

/// Peak-memory probe for the scheduler's weights: converts PICTOTOY_MEASURE to
/// PICTOTOY_MEASURE_FORMAT once. Run alone and watch the process's peak working set.
#[test]
#[ignore]
fn measure_one_conversion() {
    let path = std::path::PathBuf::from(std::env::var("PICTOTOY_MEASURE").unwrap());
    let format: FormatId =
        serde_json::from_str(&format!("\"{}\"", std::env::var("PICTOTOY_MEASURE_FORMAT").unwrap())).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let output = pipeline::OutputSettings {
        dir: Some(dir.path().into()),
        template: "{name}".into(),
        conflict: pipeline::Conflict::Rename,
    };
    let s = settings(format, registry::spec(format).lossless);
    pipeline::convert(&path, &s, &output).unwrap();
}

/// Phase 5 formats: writers without profiles, icons, animation, float, documents and readers.
mod formats {
    use image::{DynamicImage, ImageBuffer, Rgba, RgbaImage};

    use super::{decoded, photo, settings};
    use crate::{
        codecs::{self, Frame},
        color,
        pipeline::{self, Severity},
        registry::FormatId,
    };

    fn rgba8() -> DynamicImage {
        DynamicImage::ImageRgba8(photo().to_rgba8())
    }

    /// BMP, QOI and the icon formats have no profile slot: pixels are converted to sRGB, then
    /// stored losslessly (icons as exact Lanczos renditions).
    #[test]
    fn profile_less_targets_convert_to_srgb_and_store_exactly() {
        let src = decoded(rgba8()); // tagged Display P3
        for format in [FormatId::Bmp, FormatId::Qoi, FormatId::Ico, FormatId::Icns] {
            let s = settings(format, true);
            let enc = pipeline::encode(&src, &s).unwrap_or_else(|e| panic!("{format}: {e}"));
            let out = pipeline::decode_output(&enc.bytes, format).unwrap_or_else(|e| panic!("{format}: {e}"));
            let expected = pipeline::expected_output(&enc.prepared, format);
            let (identical, psnr) = pipeline::compare(&expected, &out.image, 8);
            assert!(identical, "{format}: pixels differ (PSNR {psnr:?})");
            assert!(out.meta.icc.is_none(), "{format}");
            // Converted, not reinterpreted: P3 pixels differ from their sRGB equivalents.
            assert_ne!(enc.prepared.to_rgba8().as_raw(), src.image.to_rgba8().as_raw(), "{format}: no conversion");
            assert!(out.info.alpha, "{format}: alpha");
            let warnings = pipeline::plan(&pipeline::inspect_decoded(&src, &[]), &s);
            assert!(warnings.iter().any(|w| w.kind == "colorConverted"), "{format}: no colorConverted warning");
        }
    }

    #[test]
    fn icons_hold_every_size_up_to_the_source() {
        let src = decoded(rgba8()); // 256×192: padded to 256×256
        let ico = pipeline::encode(&src, &settings(FormatId::Ico, true)).unwrap();
        // ICONDIR: count at offset 4; entries are 16 bytes from offset 6 (width 0 = 256).
        let count = u16::from_le_bytes([ico.bytes[4], ico.bytes[5]]);
        assert_eq!(count, 7);
        let widths: Vec<u32> =
            (0..count as usize).map(|i| ico.bytes[6 + i * 16]).map(|w| if w == 0 { 256 } else { w as u32 }).collect();
        assert_eq!(widths, vec![16, 24, 32, 48, 64, 128, 256]);

        let icns = pipeline::encode(&src, &settings(FormatId::Icns, true)).unwrap();
        let family = icns::IconFamily::read(std::io::Cursor::new(&icns.bytes)).unwrap();
        let mut sizes: Vec<u32> = family.available_icons().iter().map(|t| t.pixel_width()).collect();
        sizes.sort_unstable();
        sizes.dedup();
        assert_eq!(sizes, vec![16, 32, 64, 128, 256]);
    }

    #[test]
    fn gif_quantizes_but_stays_close() {
        let src = decoded(DynamicImage::ImageRgb8(photo().to_rgb8()));
        let s = settings(FormatId::Gif, true);
        let enc = pipeline::encode(&src, &s).unwrap();
        let out = codecs::decode(&enc.bytes).unwrap();
        let (_, psnr) = pipeline::compare(&enc.prepared, &out.image, 8);
        assert!(psnr.unwrap_or(f64::INFINITY) > 27.0, "GIF PSNR {psnr:?}");
        let warnings = pipeline::plan(&pipeline::inspect_decoded(&src, &[]), &s);
        assert!(warnings.iter().any(|w| w.kind == "paletteReduced"));
    }

    fn animation() -> Vec<Frame> {
        [(255u8, 0u8, 0u8, 120u32), (0, 255, 0, 80), (0, 0, 255, 1000)]
            .into_iter()
            .map(|(r, g, b, delay_ms)| Frame {
                image: RgbaImage::from_fn(
                    40,
                    30,
                    |x, _| if x < 10 { Rgba([0, 0, 0, 0]) } else { Rgba([r, g, b, 255]) },
                ),
                delay_ms,
            })
            .collect()
    }

    fn delays(bytes: &[u8]) -> Vec<u32> {
        use image::AnimationDecoder;
        let frames: Vec<image::Frame> = match registry_sniff(bytes) {
            FormatId::Gif => image::codecs::gif::GifDecoder::new(std::io::Cursor::new(bytes))
                .unwrap()
                .into_frames()
                .collect_frames()
                .unwrap(),
            FormatId::Png => image::codecs::png::PngDecoder::new(std::io::Cursor::new(bytes))
                .unwrap()
                .apng()
                .unwrap()
                .into_frames()
                .collect_frames()
                .unwrap(),
            _ => image::codecs::webp::WebPDecoder::new(std::io::Cursor::new(bytes))
                .unwrap()
                .into_frames()
                .collect_frames()
                .unwrap(),
        };
        frames.iter().map(|f| f.delay().numer_denom_ms()).map(|(n, d)| n / d.max(1)).collect()
    }

    fn registry_sniff(bytes: &[u8]) -> FormatId {
        crate::registry::sniff(bytes).unwrap()
    }

    #[test]
    fn animations_keep_every_frame_and_its_timing() {
        let frames = animation();
        let gif = codecs::anim::encode_gif(&frames).unwrap();
        let src = codecs::decode(&gif).unwrap();
        assert!(src.info.animated);
        assert_eq!(src.info.frames, 3);
        assert_eq!(delays(&gif), vec![120, 80, 1000]);

        for (format, lossless) in
            [(FormatId::Png, true), (FormatId::Webp, true), (FormatId::Webp, false), (FormatId::Gif, true)]
        {
            let mut s = settings(format, lossless);
            s.quality = 90;
            let enc = pipeline::encode(&src, &s).unwrap_or_else(|e| panic!("{format}: {e}"));
            assert_eq!(enc.frames, 3, "{format}");
            let out = codecs::decode(&enc.bytes).unwrap();
            assert_eq!(out.info.frames, 3, "{format} lossless={lossless}: frames");
            assert_eq!(delays(&enc.bytes), vec![120, 80, 1000], "{format} lossless={lossless}: timing");
            // Lossless targets reproduce every frame exactly.
            if lossless && format != FormatId::Gif {
                for (a, b) in src.frames.iter().zip(&out.frames) {
                    assert_eq!(a.image.as_raw(), b.image.as_raw(), "{format}: frame pixels");
                }
            }
            let report = pipeline::verify(&enc, &src, format).unwrap();
            assert_eq!(report.frames, Some([3, 3]), "{format}");
        }
        // A still target keeps the first frame and says so.
        let warnings = pipeline::plan(&pipeline::inspect_decoded(&src, &[]), &settings(FormatId::Jpeg, false));
        assert!(warnings.iter().any(|w| w.kind == "animationFlattened" && w.severity == Severity::Warn));
    }

    #[test]
    fn exr_stores_linear_light_and_reads_back_exactly() {
        let src = decoded(DynamicImage::ImageRgb16(photo().to_rgb16())); // Display P3, sRGB curve
        let s = settings(FormatId::Exr, true);
        let enc = pipeline::encode(&src, &s).unwrap();
        let out = codecs::decode(&enc.bytes).unwrap();
        assert!(out.info.float);
        assert_eq!(out.info.cicp, Some(codecs::generic::LINEAR_709));
        assert_eq!(out.image.as_rgb32f().map(|b| b.as_raw()), enc.prepared.as_rgb32f().map(|b| b.as_raw()));
        // Mid-gray (sRGB 0.5) is 0.214 in linear light; P3 greens leave the BT.709 gamut (< 0).
        let gray = decoded(DynamicImage::ImageRgb8(image::RgbImage::from_pixel(4, 4, image::Rgb([128, 128, 128]))));
        let mut gray = gray;
        gray.meta.icc = None;
        let lin = pipeline::encode(&gray, &s).unwrap().prepared;
        let v = lin.as_rgb32f().unwrap().get_pixel(0, 0)[0];
        assert!((v - 0.2158).abs() < 0.002, "mid-gray in linear light: {v}");
        let green = pipeline::encode(
            &decoded(DynamicImage::ImageRgb8(image::RgbImage::from_pixel(2, 2, image::Rgb([0, 255, 0])))),
            &s,
        )
        .unwrap();
        assert!(green.prepared.as_rgb32f().unwrap().get_pixel(0, 0)[0] < -0.01, "P3 green kept out of gamut");
    }

    #[test]
    fn float_linear_sources_get_the_srgb_curve_in_integer_targets() {
        let exr =
            pipeline::encode(&decoded(DynamicImage::ImageRgb8(photo().to_rgb8())), &settings(FormatId::Exr, true))
                .unwrap();
        let src = codecs::decode(&exr.bytes).unwrap();
        let mut hdr = src.clone();
        // Brighter than white, and linear mid-gray.
        if let DynamicImage::ImageRgb32F(b) = &mut hdr.image {
            b.put_pixel(0, 0, image::Rgb([4.0, 4.0, 4.0]));
            b.put_pixel(1, 0, image::Rgb([0.2140, 0.2140, 0.2140]));
        }
        let png = pipeline::encode(&hdr, &settings(FormatId::Png, true)).unwrap();
        let out = codecs::decode(&png.bytes).unwrap().image.to_rgb16();
        assert_eq!(out.get_pixel(0, 0)[0], 65535, "clipped at white");
        let mid = out.get_pixel(1, 0)[0] as f32 / 65535.0;
        assert!((mid - 0.5).abs() < 0.003, "linear 0.214 → sRGB 0.5, got {mid}");
        let icc = codecs::decode(&png.bytes).unwrap().meta.icc.unwrap();
        assert!(color::icc_description(&icc).unwrap().contains("sRGB"), "curve described by the profile");
        let warnings = pipeline::plan(&pipeline::inspect_decoded(&hdr, &[]), &settings(FormatId::Png, true));
        assert!(warnings.iter().any(|w| w.kind == "floatClamped" && w.message.contains("clipped")));
    }

    #[test]
    fn psd_composite_reads_with_alpha_and_profile() {
        let rgba = photo().to_rgba8();
        let icc = color::test_p3_icc();
        let psd = codecs::psd::build_test_psd(rgba.width(), rgba.height(), rgba.as_raw(), Some(&icc));
        let out = codecs::decode(&psd).unwrap();
        assert_eq!(out.info.format, FormatId::Psd);
        assert_eq!(out.image.to_rgba8().as_raw(), rgba.as_raw());
        assert!(out.info.alpha);
        assert_eq!(out.meta.icc.as_deref(), Some(&icc[..]));
    }

    #[test]
    fn svg_renders_at_300_dpi_without_touching_other_files() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="96" height="48">
            <rect width="48" height="48" fill="#ff0000"/>
            <image x="48" width="48" height="48" xlink:href="C:/Windows/win.ini"/>
        </svg>"##;
        let out = codecs::decode(svg).unwrap();
        assert_eq!((out.info.width, out.info.height), (300, 150));
        assert_eq!(out.info.rendered_dpi, Some(300));
        let rgba = out.image.to_rgba8();
        assert_eq!(rgba.get_pixel(10, 10), &Rgba([255, 0, 0, 255]));
        assert_eq!(rgba.get_pixel(250, 100)[3], 0, "external files are not loaded");
    }

    #[test]
    fn pdf_pages_render_at_300_dpi() {
        if !codecs::pdf::renderer_available() {
            eprintln!("PDFium not found; skipping");
            return;
        }
        let src = decoded(DynamicImage::ImageRgb8(photo().to_rgb8()));
        let pdf = pipeline::encode(&src, &settings(FormatId::Pdf, true)).unwrap();
        assert_eq!(codecs::pdf::page_count(&pdf.bytes).unwrap(), 1);
        let page = codecs::decode(&pdf.bytes).unwrap();
        // 256 px at 96 dpi = 2.667 in = 800 px at 300 dpi.
        assert_eq!((page.info.width, page.info.height), (800, 600));
        let back = image::imageops::resize(&page.image.to_rgb8(), 256, 192, image::imageops::FilterType::Triangle);
        // PDFium shows the page in sRGB: compare with the source converted the same way.
        let srgb =
            crate::viewer::to_display(&src.image, src.meta.icc.as_deref(), None, crate::viewer::DisplaySpace::Srgb);
        let (_, psnr) = pipeline::compare(&srgb.into(), &back.into(), 8);
        assert!(psnr.unwrap_or(99.0) > 25.0, "rendered page resembles the image: {psnr:?}");
    }

    #[test]
    fn page_paths_round_trip() {
        let p = std::path::Path::new("C:/docs/report.pdf");
        let page = codecs::page_path(p, 3);
        assert_eq!(page, std::path::Path::new("C:/docs/report.pdf#page=3"));
        assert_eq!(codecs::split_page(&page), (p.to_path_buf(), Some(3)));
        assert_eq!(codecs::split_page(p), (p.to_path_buf(), None));
    }

    /// Real camera files, when a folder of them is provided (not committed: they're large).
    #[test]
    fn camera_raws_develop_upright_with_camera_metadata() {
        let Ok(dir) = std::env::var("PICTOTOY_RAW") else { return };
        let mut checked = 0;
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            let (_, src) = codecs::open(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            assert_eq!(src.info.format, FormatId::Raw, "{}", path.display());
            assert_eq!(src.info.bit_depth, 16);
            let exif = src.meta.exif.as_deref().unwrap();
            let make = crate::metadata::exif::ifd0_tag_bytes(exif, 0x010F).unwrap();
            assert_eq!(crate::metadata::exif::orientation(exif), Some(1));
            eprintln!(
                "{}: {}×{} make={} icc={:?}",
                path.display(),
                src.info.width,
                src.info.height,
                String::from_utf8_lossy(&make),
                src.meta.icc.as_deref().and_then(color::icc_description)
            );
            let enc = pipeline::encode(&src, &settings(FormatId::Tiff, true)).unwrap();
            let out = codecs::decode(&enc.bytes).unwrap();
            assert_eq!(out.info.bit_depth, 16);
            checked += 1;
        }
        assert!(checked > 0);
    }

    /// A DNG 1.7 linear raw with JPEG XL tiles (iPhone 16 Pro ProRAW layout), built here: tiles
    /// encoded by libjxl, a ColorMatrix that makes camera RGB equal linear ProPhoto, and a
    /// rotation. Neutral camera values must come out neutral, at the sRGB-curve level, upright.
    #[cfg(feature = "libjxl")]
    #[test]
    fn jpeg_xl_linear_dngs_develop() {
        use image::{ImageBuffer, Rgb};

        let (w, h, tile) = (80u32, 48u32, 32u32);
        // Gray ramp across, with a saturated red block at the top left.
        let src: ImageBuffer<Rgb<u16>, Vec<u16>> = ImageBuffer::from_fn(w, h, |x, y| {
            if x < 16 && y < 16 {
                Rgb([40000, 4000, 4000])
            } else {
                let v = (u32::from(u16::MAX) * x / (w - 1)) as u16;
                Rgb([v, v, v])
            }
        });
        let (across, down) = (w.div_ceil(tile), h.div_ceil(tile));
        let mut tiles = Vec::new();
        for ty in 0..down {
            for tx in 0..across {
                let t = ImageBuffer::from_fn(tile, tile, |x, y| {
                    *src.get_pixel((tx * tile + x).min(w - 1), (ty * tile + y).min(h - 1))
                });
                let opts = codecs::jxl::JxlOptions { lossless: true, quality: 100 };
                tiles.push(codecs::jxl::encode(&DynamicImage::ImageRgb16(t), &Default::default(), &opts).unwrap());
            }
        }

        // XYZ (D50) → linear ProPhoto as the ColorMatrix, so camera RGB is linear ProPhoto.
        let cm = [1.3459433, -0.2556075, -0.0511118, -0.5445989, 1.5081673, 0.0205351, 0.0, 0.0, 1.2118128];
        let srational = |v: f64| {
            let mut b = ((v * 1e7).round() as i32).to_le_bytes().to_vec();
            b.extend(10_000_000i32.to_le_bytes());
            b
        };
        let n = tiles.len() as u32;
        let le32 = |v: &[u32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
        let mut fields: Vec<(u16, u16, u32, Vec<u8>)> = vec![
            (254, 4, 1, le32(&[0])),
            (256, 4, 1, le32(&[w])),
            (257, 4, 1, le32(&[h])),
            (258, 3, 3, [16u16, 16, 16].iter().flat_map(|v| v.to_le_bytes()).collect()),
            (259, 3, 1, 52546u16.to_le_bytes().to_vec()),
            (262, 3, 1, 34892u16.to_le_bytes().to_vec()),
            (271, 2, 6, b"Maker\0".to_vec()),
            (274, 3, 1, 6u16.to_le_bytes().to_vec()), // rotate 90° clockwise to view
            (277, 3, 1, 3u16.to_le_bytes().to_vec()),
            (322, 4, 1, le32(&[tile])),
            (323, 4, 1, le32(&[tile])),
            (324, 4, n, Vec::new()), // offsets, filled in below
            (325, 4, n, le32(&tiles.iter().map(|t| t.len() as u32).collect::<Vec<_>>())),
            (50706, 1, 4, vec![1, 7, 0, 0]),
            (50721, 10, 9, cm.iter().flat_map(|&v| srational(v)).collect()),
            (50728, 5, 3, [1u32, 1, 1, 1, 1, 1].iter().flat_map(|v| v.to_le_bytes()).collect()),
            (50778, 3, 1, 23u16.to_le_bytes().to_vec()), // D50
        ];
        let table_len = 2 + fields.len() * 12 + 4;
        let out_of_line: usize =
            fields.iter().map(|f| if f.0 == 324 { 4 * n as usize } else { f.3.len() }).filter(|&l| l > 4).sum();
        let mut tile_at = 8 + table_len + out_of_line;
        let offsets: Vec<u32> = tiles
            .iter()
            .map(|t| {
                let at = tile_at as u32;
                tile_at += t.len();
                at
            })
            .collect();
        fields.iter_mut().find(|f| f.0 == 324).unwrap().3 = le32(&offsets);

        let mut dng = b"II*\0".to_vec();
        dng.extend(8u32.to_le_bytes());
        dng.extend((fields.len() as u16).to_le_bytes());
        let mut data_at = 8 + table_len;
        let mut data: Vec<u8> = Vec::new();
        for (tag, ty, count, bytes) in &fields {
            dng.extend(tag.to_le_bytes());
            dng.extend(ty.to_le_bytes());
            dng.extend(count.to_le_bytes());
            if bytes.len() <= 4 {
                let mut inline = bytes.clone();
                inline.resize(4, 0);
                dng.extend(inline);
            } else {
                dng.extend((data_at as u32).to_le_bytes());
                data.extend(bytes);
                data_at += bytes.len();
            }
        }
        dng.extend(0u32.to_le_bytes());
        dng.extend(data);
        dng.resize(offsets[0] as usize, 0);
        tiles.iter().for_each(|t| dng.extend(t));

        assert!(codecs::dng::is_jxl_linear_dng(&dng));
        let out = codecs::decode(&dng).unwrap();
        assert_eq!(out.info.format, FormatId::Raw);
        assert_eq!((out.info.width, out.info.height), (h, w), "rotated upright");
        let img = out.image.to_rgb16();
        let srgb = |v: f64| if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
        // Rotated clockwise: source (x, y) lands at (h - 1 - y, x).
        for x in [20u32, 40, 60, 79] {
            let p = img.get_pixel(h - 1 - 30, x).0;
            let expected = srgb(f64::from(x) / f64::from(w - 1)) * 65535.0;
            for c in p {
                assert!((f64::from(c) - expected).abs() < 400.0, "x={x}: {p:?} vs {expected:.0}");
            }
        }
        let red = img.get_pixel(h - 1 - 4, 4).0;
        assert!(red[0] > 2 * red[1] && red[0] > 2 * red[2], "red stays red: {red:?}");
        let exif = out.meta.exif.as_deref().unwrap();
        assert_eq!(crate::metadata::exif::ifd0_tag_bytes(exif, 0x010F).unwrap(), b"Maker\0");
        assert_eq!(crate::metadata::exif::orientation(exif), Some(1));
    }

    /// Upscaling inside a whole conversion: output named and sized for the result, verified
    /// against the upscaled pixels, and the planner says what will happen (or why it can't).
    #[test]
    fn conversions_upscale_and_verify_the_result() {
        use crate::upscale::{Model, UpscaleSettings};

        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("small.png");
        photo().save(&src).unwrap();
        let (w, h) = (photo().width(), photo().height());
        let mut s = settings(FormatId::Png, true);
        s.upscale = Some(UpscaleSettings { factor: 2, model: Model::Lanczos, denoise: 100 });
        let o = pipeline::OutputSettings {
            dir: None,
            template: "{name}-{w}x{h}".into(),
            conflict: pipeline::Conflict::Rename,
        };
        let report = pipeline::convert(&src, &s, &o).unwrap();
        let out = report.output.unwrap();
        assert_eq!(out.file_name().unwrap().to_string_lossy(), format!("small-{}x{}.png", w * 2, h * 2));
        let v = report.verify.unwrap();
        assert_eq!((v.width, v.height), (w * 2, h * 2));
        assert!(v.pixels_identical, "lossless PNG of the upscaled pixels");
        assert!(report.warnings.iter().any(|w| w.kind == "upscaled"));

        // Float sources can't go through the 8-bit AI model; animations kept as animations
        // aren't upscaled. Lanczos takes floats.
        let hdr = decoded(DynamicImage::ImageRgb32F(image::ImageBuffer::from_pixel(4, 4, image::Rgb([2.0f32; 3]))));
        let mut info = pipeline::inspect_decoded(&hdr, b"");
        let ai = UpscaleSettings { factor: 4, model: Model::Photo, denoise: 50 };
        s.format = FormatId::Exr;
        s.upscale = Some(ai);
        let kinds: Vec<_> = pipeline::plan(&info, &s).iter().map(|w| w.kind).collect();
        assert!(kinds.contains(&"upscaleFloat") || kinds.contains(&"upscalerUnavailable"), "{kinds:?}");
        s.upscale = Some(UpscaleSettings { model: Model::Lanczos, ..ai });
        assert!(pipeline::plan(&info, &s).iter().all(|w| w.severity != Severity::Block));
        info.info.animated = true;
        s.format = FormatId::Gif;
        assert!(pipeline::plan(&info, &s).iter().any(|w| w.kind == "upscaleAnimation"));
    }

    /// A size limit shrinks before saving (after any upscaling), names the file for the new size,
    /// keeps smaller images as they are, and leaves animations kept as animations alone.
    #[test]
    fn conversions_fit_within_a_long_edge() {
        use crate::upscale::{Model, UpscaleSettings};

        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("wide.png");
        let wide = image::RgbImage::from_fn(400, 100, |x, y| image::Rgb([(x % 256) as u8, (y * 2) as u8, 90]));
        wide.save(&src).unwrap();
        let mut s = settings(FormatId::Png, true);
        s.max_edge = Some(200);
        let o = pipeline::OutputSettings { dir: None, template: "{name}-{w}x{h}".into(), conflict: pipeline::Conflict::Rename };
        let report = pipeline::convert(&src, &s, &o).unwrap();
        assert_eq!(report.output.unwrap().file_name().unwrap().to_string_lossy(), "wide-200x50.png");
        let v = report.verify.unwrap();
        assert_eq!((v.width, v.height), (200, 50));
        assert!(report.warnings.iter().any(|w| w.kind == "resized"));

        // Upscaled 2× to 800 × 200, then fit to 600 × 150.
        s.upscale = Some(UpscaleSettings { factor: 2, model: Model::Lanczos, denoise: 100 });
        s.max_edge = Some(600);
        let report = pipeline::convert(&src, &s, &o).unwrap();
        assert_eq!(report.output.unwrap().file_name().unwrap().to_string_lossy(), "wide-600x150.png");

        // Already within the limit: the size is kept and said so.
        s.upscale = None;
        s.max_edge = Some(1000);
        let report = pipeline::convert(&src, &s, &o).unwrap();
        assert_eq!(report.verify.unwrap().width, 400);
        assert!(report.warnings.iter().any(|w| w.kind == "resizeKept"));

        let mut info = pipeline::inspect_decoded(&decoded(DynamicImage::ImageRgb8(wide)), b"");
        info.info.animated = true;
        s.format = FormatId::Gif;
        s.max_edge = Some(100);
        assert!(pipeline::plan(&info, &s).iter().any(|w| w.kind == "resizeAnimation"));
    }

    #[test]
    fn ultra_hdr_gain_maps_are_detected() {
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE1, 0, 40];
        jpeg.extend_from_slice(b"http://ns.adobe.com/xap/1.0/\0 hdrgm:Version=\"1.0\"");
        assert!(codecs::generic::has_gain_map(&jpeg));
        assert!(!codecs::generic::has_gain_map(b"\xFF\xD8\xFF\xE0 plain"));
    }

    #[test]
    fn every_writable_format_encodes_every_layout() {
        for (name, image) in super::sources() {
            let src = decoded(image);
            for entry in crate::registry::all().into_iter().filter(|e| e.availability.write) {
                let format = entry.spec.id;
                let s = settings(format, entry.spec.default_lossless);
                let enc = pipeline::encode(&src, &s).unwrap_or_else(|e| panic!("{name}→{format}: {e}"));
                let report =
                    pipeline::verify(&enc, &src, format).unwrap_or_else(|e| panic!("{name}→{format} verify: {e}"));
                assert!(report.width > 0, "{name}→{format}");
            }
        }
        let _ = ImageBuffer::<Rgba<u8>, Vec<u8>>::new(1, 1);
    }
}

/// Timings of the interactive paths, for performance work:
/// PICTOTOY_PERF=photo cargo test perf_probe -- --ignored --nocapture
#[test]
#[ignore]
fn perf_probe() {
    use std::time::Instant;
    let path = std::path::PathBuf::from(std::env::var("PICTOTOY_PERF").expect("set PICTOTOY_PERF"));
    let t = Instant::now();
    let (bytes, decoded) = crate::codecs::open(&path).unwrap();
    println!("decode            {:>7.0} ms  ({}×{})", t.elapsed().as_secs_f64() * 1e3, decoded.info.width, decoded.info.height);
    let t = Instant::now();
    let _ = crate::pipeline::inspect_decoded(&decoded, &bytes);
    println!("inspect           {:>7.0} ms", t.elapsed().as_secs_f64() * 1e3);
    let t = Instant::now();
    let _ = crate::preview::render(&decoded, 160).unwrap();
    println!("thumbnail         {:>7.0} ms", t.elapsed().as_secs_f64() * 1e3);
    let views = crate::viewer::Views::default();
    let t = Instant::now();
    let _ = views.open(&path, crate::viewer::DisplaySpace::Srgb).unwrap();
    println!("open view         {:>7.0} ms  (decode included)", t.elapsed().as_secs_f64() * 1e3);
    let t = Instant::now();
    let _ = crate::looks::previews(&decoded, 280).unwrap();
    println!("look previews     {:>7.0} ms  (decode excluded)", t.elapsed().as_secs_f64() * 1e3);
    let look = crate::looks::LookSettings { id: crate::looks::LookId::Momiji, strength: 100, recipe: None };
    let t = Instant::now();
    let _ = crate::looks::apply(decoded.clone(), &look).unwrap();
    println!("look full image   {:>7.0} ms", t.elapsed().as_secs_f64() * 1e3);
    let t = Instant::now();
    let _ = crate::codecs::open_shared(&path).unwrap();
    println!("shared open, cold {:>7.0} ms", t.elapsed().as_secs_f64() * 1e3);
    let t = Instant::now();
    let _ = crate::codecs::open_shared(&path).unwrap();
    println!("shared open, warm {:>7.2} ms", t.elapsed().as_secs_f64() * 1e3);
    let base = views.open(&path, crate::viewer::DisplaySpace::Srgb).unwrap();
    let t = Instant::now();
    let graded = views.open_look(base.id, look, true, crate::viewer::DisplaySpace::Srgb).unwrap();
    println!("open look view    {:>7.2} ms", t.elapsed().as_secs_f64() * 1e3);
    let t = Instant::now();
    for i in 0..8 {
        let _ = views.tile(graded.id, 0, i % 4, i / 4).unwrap();
    }
    println!("graded tile (avg) {:>7.2} ms", t.elapsed().as_secs_f64() * 1e3 / 8.0);
}

/// The sample photo on the welcome screen: what the notices say it is, and no one in it.
#[test]
fn the_sample_photo_is_the_credited_landscape_with_no_people() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let bytes = std::fs::read(dir.join("samples/lake-khovsgol.jpg")).unwrap();
    let sample = codecs::decode(&bytes).unwrap();
    assert_eq!((sample.info.width, sample.info.height), (2400, 1470));
    assert!(bytes.len() < 1_200_000, "kept small for the installer");
    assert!(crate::faces::detect(&sample.image).unwrap().is_empty(), "no people in the sample");
    let notices = std::fs::read_to_string(dir.join("licenses/THIRD_PARTY_NOTICES.txt")).unwrap();
    assert!(notices.contains("Lake Khövsgöl, Mongolia, by Bernard Gagnon"));
    assert!(notices.contains("CC0-1.0"));
    let conf = std::fs::read_to_string(dir.join("tauri.conf.json")).unwrap();
    assert!(conf.contains("\"samples/lake-khovsgol.jpg\""), "bundled with the app");
}

/// One photo, several files: each version with its own format, size and shape, the same edits,
/// and names that say which is which.
#[test]
fn variants_save_more_versions_of_each_photo() {
    use crate::frame::Fill;
    use pipeline::{Conflict, OutputSettings, Variant};
    let dir = tempfile::tempdir().unwrap();
    let src_path = dir.path().join("lake.png");
    let img = image::RgbImage::from_fn(1200, 800, |x, y| image::Rgb([(x / 5) as u8, (y / 4) as u8, 120]));
    img.save(&src_path).unwrap();
    let variant = |suffix: &str, format, max_edge, aspect, fill| Variant { suffix: suffix.into(), format, lossless: false, quality: None, max_edge, aspect, fill };
    let s = ConvertSettings {
        variants: vec![
            variant("small", FormatId::Webp, Some(400), None, None),
            variant("square", FormatId::Jpeg, Some(500), Some([1, 1]), None),
            variant("story", FormatId::Png, None, Some([9, 16]), Some(Fill::Color { color: [0, 0, 0] })),
        ],
        ..settings(FormatId::Png, true)
    };
    let o = OutputSettings { dir: Some(dir.path().join("out")), template: "{name}".into(), conflict: Conflict::Rename };
    std::fs::create_dir_all(o.dir.as_ref().unwrap()).unwrap();
    let r = pipeline::convert(&src_path, &s, &o).unwrap();
    let out = |name: &str| dir.path().join("out").join(name);
    assert_eq!(r.output.as_deref(), Some(out("lake.png").as_path()));
    assert_eq!(r.variants.len(), 3);
    let size = |p: &std::path::Path| image::image_dimensions(p).unwrap();
    assert_eq!(size(&out("lake.png")), (1200, 800), "the main file is as it was");
    assert_eq!(r.variants[0].output.as_deref(), Some(out("lake-small.webp").as_path()));
    assert_eq!(size(&out("lake-small.webp")), (400, 267));
    assert_eq!(size(&out("lake-square.jpg")), (500, 500));
    // Filled, not cropped: 9:16 around the whole 1200 × 800, black above and below.
    let story = image::open(out("lake-story.png")).unwrap().to_rgb8();
    assert_eq!(story.dimensions(), (1200, 2133));
    assert_eq!(story.get_pixel(0, 0).0, [0, 0, 0]);
    assert_eq!(story.get_pixel(600, 1066).0, img.get_pixel(600, 1066 - 666).0);
    for v in &r.variants {
        assert!(v.bytes_out > 0 && v.verify.is_some(), "{v:?}");
    }

    // Again, skipping names that are taken: nothing new for the main file or the versions.
    let skip = OutputSettings { conflict: Conflict::Skip, ..o.clone() };
    let again = pipeline::convert(&src_path, &s, &skip).unwrap();
    assert!(again.output.is_none() && again.variants.iter().all(|v| v.output.is_none()));
    // With one version's file gone, just that one is made.
    std::fs::remove_file(out("lake-square.jpg")).unwrap();
    let one = pipeline::convert(&src_path, &s, &skip).unwrap();
    assert!(one.output.is_none());
    assert_eq!(one.variants.iter().filter_map(|v| v.output.as_deref()).collect::<Vec<_>>(), [out("lake-square.jpg").as_path()]);
    // Renaming: every version gets its own new name.
    let renamed = pipeline::convert(&src_path, &s, &o).unwrap();
    assert_eq!(renamed.variants[1].output.as_deref(), Some(out("lake-square (1).jpg").as_path()));
}

/// Explorer's "Convert with Pictotoy" is offered for every format Pictotoy reads (save a few
/// rare spellings), the same in both installers.
#[test]
fn explorer_menu_lists_every_photo_format() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("windows");
    let nsh = std::fs::read_to_string(dir.join("hooks.nsh")).unwrap();
    let wxs = std::fs::read_to_string(dir.join("explorer.wxs")).unwrap();
    // Too generic or too rare to claim in Explorer.
    let left_out = ["raw", "pic", "rgbe", "icb", "vda", "vst"];
    for id in registry::ALL {
        if !registry::availability(id).read {
            continue;
        }
        for ext in registry::spec(id).extensions.iter().filter(|e| !left_out.contains(e)) {
            let key = format!("SystemFileAssociations\\.{ext}\\shell\\Pictotoy.Convert");
            assert!(nsh.contains(&format!("PICTOTOY_VERB \"SystemFileAssociations\\.{ext}\"")), "hooks.nsh lacks .{ext}");
            assert!(nsh.contains(&format!("PICTOTOY_UNVERB \"SystemFileAssociations\\.{ext}\"")), "hooks.nsh doesn't remove .{ext}");
            assert!(wxs.contains(&key), "explorer.wxs lacks .{ext}");
        }
    }
    assert!(nsh.contains("PICTOTOY_VERB \"Directory\"") && wxs.contains("Classes\\Directory\\shell\\Pictotoy.Convert"));
    let conf = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tauri.windows.conf.json")).unwrap();
    assert!(conf.contains("./windows/hooks.nsh") && conf.contains("./windows/explorer.wxs") && conf.contains("\"ExplorerMenu\""));
}

/// What Explorer passes on the command line: the files and folders that exist, flags left out.
#[test]
fn opened_paths_come_from_the_command_line() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.jpg"), b"x").unwrap();
    let got = crate::commands::paths_in(
        ["--flag".to_string(), "a.jpg".into(), dir.path().join("missing.png").to_string_lossy().into(), dir.path().to_string_lossy().into()],
        dir.path(),
    );
    assert_eq!(got, [dir.path().join("a.jpg"), dir.path().to_path_buf()]);
}
