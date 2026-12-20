// Regression tests ensuring DCT-scaled JPEGs fit original header dimensions, not rounded DCT output.
use super::tests::{inject_exif_orientation, png_dims};
use super::*;
use crate::backend::testdir::TestDir;
use std::process::Command;

fn available_jpeg_codecs() -> Vec<(&'static str, JpegCodec)> {
    let (turbo, jpeg62, _) = jpeg_codecs_for_tests();
    let mut out = Vec::new();
    if let Some(lib) = turbo {
        out.push(("libturbojpeg", JpegCodec::Turbo(lib)));
    }
    if let Some(lib) = jpeg62 {
        out.push(("libjpeg62", JpegCodec::Jpeg62(lib)));
    }
    out
}

fn decode_jpeg(codec: JpegCodec, bytes: &[u8], size: u32) -> Option<DecodedImage> {
    match codec {
        JpegCodec::Turbo(lib) => lib.decode(bytes, size).ok(),
        JpegCodec::Jpeg62(lib) => lib.decode(bytes, size),
    }
}

fn encode_solid_png(png: pngio::PngLib, w: u32, h: u32) -> Vec<u8> {
    let px = [64u8, 140, 210].repeat((w as usize) * (h as usize));
    png.encode(&px, w, h, 3).expect("encode fixture png")
}

fn encode_jpeg(dir: &TestDir, stem: &str, png_bytes: &[u8]) -> Vec<u8> {
    let png_path = dir.join(&format!("{stem}.png"));
    let jpg_path = dir.join(&format!("{stem}.jpg"));
    std::fs::write(&png_path, png_bytes).unwrap();
    assert!(Command::new("magick")
        .arg(&png_path)
        .args(["-quality", "92"])
        .arg(&jpg_path)
        .status()
        .unwrap()
        .success());
    std::fs::read(&jpg_path).unwrap()
}

#[test]
fn dct_scaled_1000x498_reproduces_old_fit_drift_and_fits_source_dims() {
    let factors = [
        (1, 8),
        (1, 4),
        (3, 8),
        (1, 2),
        (5, 8),
        (3, 4),
        (7, 8),
        (1, 1),
    ];
    assert_eq!(scale::fit_box(1000, 498, 256), (256, 127));
    assert_eq!(scale::fit_box(498, 1000, 256), (127, 256));
    assert_eq!(turbo::pick_scaling(1000, 498, 256, 127, &factors), (3, 8));
    let (dw, dh) = (turbo::tj_scaled(1000, 3, 8), turbo::tj_scaled(498, 3, 8));
    assert_eq!((dw, dh), (375, 187));
    // Re-fitting the 3/8 DCT buffer drifted to 256x128 instead of 256x127.
    assert_eq!(scale::fit_box(dw, dh, 256), (256, 128));

    // At 1/4 DCT scale, 1024x509 decodes to 256x128 while original fit_box is 256x127.
    assert_eq!(scale::fit_box(1024, 509, 256), (256, 127));
    assert_eq!(turbo::pick_scaling(1024, 509, 256, 127, &factors), (1, 4));
    assert_eq!(
        (turbo::tj_scaled(1024, 1, 4), turbo::tj_scaled(509, 1, 4)),
        (256, 128)
    );
}

#[test]
fn jpeg_1000x498_preserves_256x127_and_exif_swapped_127x256() {
    let png = pngio::PngLib::load(pngio::SONAME).expect("libpng16.so.16");
    let png_bytes = encode_solid_png(png, 1000, 498);

    // Non-DCT full-resolution PNG path establishes the exact target dimensions.
    let base_codecs = Codecs {
        png,
        jpeg: None,
        webp: None,
        freetype: None,
    };
    let png_thumb = process_bytes(&base_codecs, &png_bytes, 256, ImageFormat::Png).unwrap();
    assert_eq!(png_dims(&png_thumb), (256, 127));

    let jpegs = available_jpeg_codecs();
    if jpegs.is_empty() {
        eprintln!(
            "SKIP jpeg_1000x498_preserves_256x127_and_exif_swapped_127x256: no libturbojpeg.so.0 or libjpeg.so.62"
        );
        return;
    }
    if Command::new("magick").arg("--version").output().is_err() {
        eprintln!("SKIP jpeg_1000x498_preserves_256x127_and_exif_swapped_127x256: magick absent");
        return;
    }
    let dir = TestDir::new("imgthumb-aspect-1000x498");
    let jpg_bytes = encode_jpeg(&dir, "rect", &png_bytes);

    for (name, jpeg) in jpegs {
        let dec = decode_jpeg(jpeg, &jpg_bytes, 256).expect("decode 1000x498 jpeg");
        assert_eq!(
            (dec.source_width, dec.source_height),
            (1000, 498),
            "{name} source dims"
        );
        assert_eq!((dec.width, dec.height), (375, 187), "{name} 3/8 DCT dims");

        let codecs = Codecs {
            png,
            jpeg: Some(jpeg),
            webp: None,
            freetype: None,
        };
        let thumb = process_bytes(&codecs, &jpg_bytes, 256, ImageFormat::Jpeg).unwrap();
        assert_eq!(png_dims(&thumb), (256, 127), "{name} upright dims");

        for orient in [6u8, 8u8] {
            let tagged = inject_exif_orientation(&jpg_bytes, orient, true);
            assert_eq!(exif::jpeg_metadata(&tagged), Some(orient));
            let rot = process_bytes(&codecs, &tagged, 256, ImageFormat::Jpeg).unwrap();
            assert_eq!(
                png_dims(&rot),
                (127, 256),
                "{name} orient {orient} swapped dims"
            );
        }
    }
}

#[test]
fn jpeg_1024x509_and_small_no_upscale_preserve_exact_target_dims() {
    let jpegs = available_jpeg_codecs();
    if jpegs.is_empty() {
        eprintln!(
            "SKIP jpeg_1024x509_and_small_no_upscale_preserve_exact_target_dims: no libturbojpeg.so.0 or libjpeg.so.62"
        );
        return;
    }
    if Command::new("magick").arg("--version").output().is_err() {
        eprintln!(
            "SKIP jpeg_1024x509_and_small_no_upscale_preserve_exact_target_dims: magick absent"
        );
        return;
    }
    let png = pngio::PngLib::load(pngio::SONAME).expect("libpng16.so.16");
    let dir = TestDir::new("imgthumb-aspect-edges");
    let exact_w_jpg = encode_jpeg(&dir, "edge", &encode_solid_png(png, 1024, 509));
    let small_jpg = encode_jpeg(&dir, "small", &encode_solid_png(png, 120, 80));

    for (name, jpeg) in jpegs {
        let codecs = Codecs {
            png,
            jpeg: Some(jpeg),
            webp: None,
            freetype: None,
        };
        let dec_edge = decode_jpeg(jpeg, &exact_w_jpg, 256).expect("decode 1024x509");
        assert_eq!((dec_edge.source_width, dec_edge.source_height), (1024, 509));
        assert_eq!((dec_edge.width, dec_edge.height), (256, 128));
        let edge_thumb = process_bytes(&codecs, &exact_w_jpg, 256, ImageFormat::Jpeg).unwrap();
        assert_eq!(png_dims(&edge_thumb), (256, 127), "{name} 1024x509 dims");

        let dec_small = decode_jpeg(jpeg, &small_jpg, 256).expect("decode 120x80");
        assert_eq!((dec_small.source_width, dec_small.source_height), (120, 80));
        assert_eq!((dec_small.width, dec_small.height), (120, 80));
        let small_thumb = process_bytes(&codecs, &small_jpg, 256, ImageFormat::Jpeg).unwrap();
        assert_eq!(png_dims(&small_thumb), (120, 80), "{name} small upright");

        let small_rot = inject_exif_orientation(&small_jpg, 6, true);
        let small_rot_thumb = process_bytes(&codecs, &small_rot, 256, ImageFormat::Jpeg).unwrap();
        assert_eq!(png_dims(&small_rot_thumb), (80, 120), "{name} small rot");
    }
}
