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
        },
        image,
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
    }
}

fn writable() -> Vec<FormatId> {
    [FormatId::Jpeg, FormatId::Png, FormatId::Webp, FormatId::Tiff, FormatId::Avif]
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
            let (bytes, prepared, written) =
                pipeline::encode(&src, &s).unwrap_or_else(|e| panic!("{name}→{format}: {e}"));
            let out = codecs::decode(&bytes).unwrap_or_else(|e| panic!("{name}→{format} decode: {e}"));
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
            // Profile byte-identical to what was written.
            assert_eq!(out.meta.icc, written.icc, "{name}→{format}: ICC");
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
            let (bytes, prepared, _) = pipeline::encode(&src, &s).unwrap();
            let out = codecs::decode(&bytes).unwrap();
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
        let (bytes, _, written) = pipeline::encode(&src, &s).unwrap();
        let out = codecs::decode(&bytes).unwrap();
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
        let (bytes, _, _) = pipeline::encode(&src, &s).unwrap();
        let out = codecs::decode(&bytes).unwrap();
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
        let (bytes, _, _) = pipeline::encode(&src, &s).unwrap();
        let out = codecs::decode(&bytes).unwrap();
        assert!(out.meta.exif.is_none() && out.meta.xmp.is_none(), "{format}");
        assert_eq!(out.meta.icc, src.meta.icc, "{format}: the profile must never be stripped");
    }
}

#[test]
fn gray_profile_is_converted_for_rgb_only_targets() {
    let src = decoded(DynamicImage::ImageLuma8(DynamicImage::ImageRgba16(rgba16()).to_luma8()));
    let s = settings(FormatId::Webp, true);
    let (bytes, _, _) = pipeline::encode(&src, &s).unwrap();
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
    let (bytes, _, _) = pipeline::encode(&src, &s).unwrap();
    let out = codecs::decode(&bytes).unwrap().image.to_rgb8();
    let p = out.get_pixel(W / 2, H / 2);
    assert!(p[0] > 240 && p[1] < 15 && p[2] < 15, "{p:?}");
}

#[test]
fn cicp_only_sources_get_an_equivalent_icc_profile() {
    let mut src = decoded(sources().remove(0).1);
    src.meta.icc = None;
    src.info.cicp = Some(color::Cicp { primaries: 12, transfer: 13, matrix: 6, full_range: true });
    let (bytes, _, _) = pipeline::encode(&src, &settings(FormatId::Png, true)).unwrap();
    let out = codecs::decode(&bytes).unwrap();
    assert_eq!(out.meta.summary().icc_description.as_deref(), Some("Display P3 (sRGB)"));
}

#[test]
fn orientation_is_applied_and_reset() {
    // A real JPEG carrying EXIF orientation 6 (rotate 90° clockwise to display).
    let mut src = decoded(DynamicImage::ImageRgb8(DynamicImage::ImageRgba16(rgba16()).to_rgb8()));
    src.meta.exif = Some(metadata::exif::build_test_exif(6, None));
    let (jpeg, _, _) = pipeline::encode(&src, &settings(FormatId::Jpeg, false)).unwrap();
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

#[test]
fn convert_writes_atomically_and_never_overwrites_the_source() {
    let dir = tempfile::tempdir().unwrap();
    let src_path = dir.path().join("photo.png");
    let src = decoded(DynamicImage::ImageRgb8(DynamicImage::ImageRgba16(rgba16()).to_rgb8()));
    let (png, _, _) = pipeline::encode(&src, &settings(FormatId::Png, true)).unwrap();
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
        let bytes = std::fs::read(&path).unwrap();
        let src = codecs::decode(&bytes).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let (png, _, _) = pipeline::encode(&src, &settings(FormatId::Png, true)).unwrap();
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
