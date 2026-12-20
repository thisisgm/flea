use super::*;
use crate::backend::thumbspec::Spec;
use std::process::Command;

fn spec(exec: &str) -> Spec {
    Spec {
        exec: exec.split(' ').map(str::to_string).collect(),
    }
}

pub(super) fn png_dims(png: &[u8]) -> (u32, u32) {
    assert!(png.len() >= 24 && &png[0..8] == b"\x89PNG\r\n\x1a\n");
    assert_eq!(&png[12..16], b"IHDR");
    let w = u32::from_be_bytes([png[16], png[17], png[18], png[19]]);
    let h = u32::from_be_bytes([png[20], png[21], png[22], png[23]]);
    (w, h)
}

pub(super) fn inject_exif_orientation(jpeg: &[u8], orient: u8, little_endian: bool) -> Vec<u8> {
    assert!(jpeg.len() >= 2 && jpeg[0] == 0xFF && jpeg[1] == 0xD8);
    let mut tiff = Vec::new();
    if little_endian {
        tiff.extend_from_slice(b"II");
        tiff.extend_from_slice(&42u16.to_le_bytes());
        tiff.extend_from_slice(&8u32.to_le_bytes());
        tiff.extend_from_slice(&1u16.to_le_bytes());
        tiff.extend_from_slice(&0x0112u16.to_le_bytes());
        tiff.extend_from_slice(&3u16.to_le_bytes());
        tiff.extend_from_slice(&1u32.to_le_bytes());
        tiff.extend_from_slice(&u16::from(orient).to_le_bytes());
        tiff.extend_from_slice(&[0, 0]);
        tiff.extend_from_slice(&0u32.to_le_bytes());
    } else {
        tiff.extend_from_slice(b"MM");
        tiff.extend_from_slice(&42u16.to_be_bytes());
        tiff.extend_from_slice(&8u32.to_be_bytes());
        tiff.extend_from_slice(&1u16.to_be_bytes());
        tiff.extend_from_slice(&0x0112u16.to_be_bytes());
        tiff.extend_from_slice(&3u16.to_be_bytes());
        tiff.extend_from_slice(&1u32.to_be_bytes());
        tiff.extend_from_slice(&u16::from(orient).to_be_bytes());
        tiff.extend_from_slice(&[0, 0]);
        tiff.extend_from_slice(&0u32.to_be_bytes());
    }
    let seg_len = (2 + 6 + tiff.len()) as u16;
    let mut out = Vec::with_capacity(jpeg.len() + 4 + 6 + tiff.len());
    out.extend_from_slice(&jpeg[..2]);
    out.extend_from_slice(&[0xFF, 0xE1]);
    out.extend_from_slice(&seg_len.to_be_bytes());
    out.extend_from_slice(b"Exif\0\0");
    out.extend_from_slice(&tiff);
    out.extend_from_slice(&jpeg[2..]);
    out
}

fn pixel_at(img: &DecodedImage, x: u32, y: u32) -> [u8; 3] {
    let at = ((y as usize) * (img.width as usize) + (x as usize)) * img.channels;
    [img.pixels[at], img.pixels[at + 1], img.pixels[at + 2]]
}

fn close_rgb(got: [u8; 3], want: [u8; 3], tol: i32) -> bool {
    (0..3).all(|i| (i32::from(got[i]) - i32::from(want[i])).abs() <= tol)
}

#[test]
fn fit_box_preserves_aspect_ratio_and_never_upscales() {
    assert_eq!(scale::fit_box(4000, 3000, 256), (256, 192));
    assert_eq!(scale::fit_box(3000, 4000, 256), (192, 256));
    assert_eq!(scale::fit_box(2560, 1440, 256), (256, 144));
    assert_eq!(scale::fit_box(120, 80, 256), (120, 80));
    assert_eq!(scale::fit_box(256, 256, 256), (256, 256));
    assert_eq!(scale::fit_box(10000, 1, 256), (256, 1));
    assert_eq!(scale::fit_box(0, 100, 256), (0, 0));
}

#[test]
fn pick_scaling_chooses_smallest_covering_dct_factor() {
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
    assert_eq!(turbo::pick_scaling(6000, 4000, 256, 171, &factors), (1, 8));
    assert_eq!(turbo::pick_scaling(4000, 3000, 256, 192, &factors), (1, 8));
    assert_eq!(turbo::pick_scaling(1000, 1000, 256, 256, &factors), (3, 8));
    assert_eq!(turbo::pick_scaling(200, 150, 200, 150, &factors), (1, 1));
}

#[test]
fn image_worker_shape_matches_standard_specs_and_rejects_others() {
    assert_eq!(
        link::image_worker_shape(
            &spec("/usr/bin/glycin-thumbnailer --input %u --output %o --size %s"),
            "image/jpeg"
        ),
        Some(ImageFormat::Jpeg)
    );
    assert_eq!(
        link::image_worker_shape(&spec("glycin-thumbnailer -i %i -o %o -s %s"), "image/png"),
        Some(ImageFormat::Png)
    );
    assert_eq!(
        link::image_worker_shape(
            &spec("/usr/bin/gdk-pixbuf-thumbnailer -s %s %u %o"),
            "image/webp"
        ),
        Some(ImageFormat::Webp)
    );
    for (exec, mime) in [
        (
            "/usr/bin/glycin-thumbnailer --input %u --output %o --size %s",
            "image/gif",
        ),
        (
            "/usr/bin/glycin-thumbnailer --input %u --output %o --size %s --extra",
            "image/jpeg",
        ),
        ("/usr/bin/ffmpegthumbnailer -i %i -o %o -s %s", "image/jpeg"),
        ("/usr/bin/false %i %o %s", "image/jpeg"),
        ("/usr/bin/sleep 600", "image/jpeg"),
    ] {
        assert_eq!(
            link::image_worker_shape(&spec(exec), mime),
            None,
            "{exec} {mime}"
        );
    }
}

#[test]
fn missing_libraries_return_none_cleanly() {
    assert!(pngio::PngLib::load(c"libflea-nonexistent-png.so.99").is_none());
    assert!(turbo::TurboLib::load(c"libflea-nonexistent-turbo.so.99").is_none());
    assert!(jpeglib::JpegLib::load(c"libflea-nonexistent-jpeg.so.99").is_none());
    assert!(webp::WebpLib::load(c"libflea-nonexistent-webp.so.99").is_none());
}

#[test]
fn jpeg_returns_fallback_without_a_jpeg_codec() {
    let (_, _, codecs) = jpeg_codecs_for_tests();
    let no_jpeg = Codecs {
        jpeg: None,
        ..codecs
    };
    let jpeg = include_bytes!("../../../crates/flea-gui/tests/fixtures/ey545-image-jpg.jpg");
    assert_eq!(exif::jpeg_metadata(jpeg), Some(1));
    if codecs.jpeg.is_some() {
        assert!(process_bytes(&codecs, jpeg, 256, ImageFormat::Jpeg).is_ok());
    }
    assert!(matches!(
        process_bytes(&no_jpeg, jpeg, 256, ImageFormat::Jpeg),
        Err(DecodeError::Machine)
    ));
}

#[test]
fn png_roundtrip_downscale_non_upscale_and_alpha_preservation() {
    let codecs = Codecs::load().expect("libpng16.so.16 must be present on builder");
    // 1) Small 64x40 RGBA image with left half opaque red and right half transparent: must not upscale and must keep alpha.
    let mut small = vec![0u8; 64 * 40 * 4];
    for y in 0..40 {
        for x in 0..64 {
            let at = (y * 64 + x) * 4;
            if x < 32 {
                small[at..at + 4].copy_from_slice(&[220, 40, 30, 255]);
            } else {
                small[at..at + 4].copy_from_slice(&[0, 0, 0, 0]);
            }
        }
    }
    let src_small = codecs.png.encode(&small, 64, 40, 4).expect("encode small");
    let thumb_small =
        process_bytes(&codecs, &src_small, 256, ImageFormat::Png).expect("thumb small");
    assert_eq!(png_dims(&thumb_small), (64, 40));
    let dec_small = codecs.png.decode(&thumb_small).expect("decode small");
    assert_eq!(dec_small.channels, 4);
    assert_eq!(&dec_small.pixels[0..4], &[220, 40, 30, 255]);
    let right_at = (20 * 64 + 48) * 4;
    assert_eq!(dec_small.pixels[right_at + 3], 0);

    // 2) Large 640x360 RGBA with semi-transparent right half: scales to 256x144 with alpha preserved and no dark fringe.
    let mut big = vec![0u8; 640 * 360 * 4];
    for y in 0..360 {
        for x in 0..640 {
            let at = (y * 640 + x) * 4;
            if x < 320 {
                big[at..at + 4].copy_from_slice(&[250, 10, 10, 128]);
            } else {
                big[at..at + 4].copy_from_slice(&[10, 200, 30, 255]);
            }
        }
    }
    let src_big = codecs.png.encode(&big, 640, 360, 4).expect("encode big");
    let thumb_big = process_bytes(&codecs, &src_big, 256, ImageFormat::Png).expect("thumb big");
    assert_eq!(png_dims(&thumb_big), (256, 144));
    let dec_big = codecs.png.decode(&thumb_big).expect("decode big");
    assert_eq!(dec_big.channels, 4);
    let left_px = (72 * 256 + 32) * 4;
    assert!(close_rgb(
        [
            dec_big.pixels[left_px],
            dec_big.pixels[left_px + 1],
            dec_big.pixels[left_px + 2]
        ],
        [250, 10, 10],
        2
    ));
    assert!((i32::from(dec_big.pixels[left_px + 3]) - 128).abs() <= 2);
}

#[test]
fn png_grayscale_and_palette_inputs_decode_and_thumbnail() {
    if Command::new("magick").arg("--version").output().is_err() {
        eprintln!("SKIP png_grayscale_and_palette_inputs_decode_and_thumbnail: magick absent");
        return;
    }
    let codecs = Codecs::load().expect("libpng16.so.16");
    let dir = crate::backend::testdir::TestDir::new("imgthumb-png-variants");
    let gray = dir.join("gray.png");
    let pal = dir.join("pal.png");
    assert!(Command::new("magick")
        .args(["-size", "400x200", "xc:gray50", "-type", "Grayscale"])
        .arg(&gray)
        .status()
        .unwrap()
        .success());
    assert!(Command::new("magick")
        .args([
            "-size",
            "400x200",
            "xc:#2080e0",
            "PNG8:{}".replace("{}", pal.to_str().unwrap()).as_str()
        ])
        .status()
        .unwrap()
        .success());
    for path in [&gray, &pal] {
        let bytes = std::fs::read(path).unwrap();
        let out = process_bytes(&codecs, &bytes, 256, ImageFormat::Png).expect("png variant");
        assert_eq!(png_dims(&out), (256, 128));
    }
}

#[test]
fn jpeg_all_eight_exif_orientations_match_exact_corner_colors() {
    let (_, _, codecs) = jpeg_codecs_for_tests();
    if codecs.jpeg.is_none() {
        eprintln!("SKIP jpeg_all_eight_exif_orientations: no libturbojpeg.so.0 or libjpeg.so.62");
        return;
    }
    if Command::new("magick").arg("--version").output().is_err() {
        eprintln!("SKIP jpeg_all_eight_exif_orientations: magick absent");
        return;
    }
    let dir = crate::backend::testdir::TestDir::new("imgthumb-exif-8");
    let base_png = dir.join("quad.png");
    let base_jpg = dir.join("quad.jpg");
    // Asymmetric 400x200 image: TL=Red, TR=Green, BL=Blue, BR=Yellow.
    let mut px = vec![0u8; 400 * 200 * 3];
    let (red, green, blue, yellow) = ([240, 20, 20], [20, 220, 20], [20, 30, 240], [240, 230, 20]);
    for y in 0..200 {
        for x in 0..400 {
            let color = match (x < 200, y < 100) {
                (true, true) => red,
                (false, true) => green,
                (true, false) => blue,
                (false, false) => yellow,
            };
            let at = (y * 400 + x) * 3;
            px[at..at + 3].copy_from_slice(&color);
        }
    }
    std::fs::write(&base_png, codecs.png.encode(&px, 400, 200, 3).unwrap()).unwrap();
    assert!(Command::new("magick")
        .arg(&base_png)
        .args(["-quality", "98"])
        .arg(&base_jpg)
        .status()
        .unwrap()
        .success());
    let plain_jpg = std::fs::read(&base_jpg).unwrap();

    // Expected (width, height, TL, TR, BL, BR) for each EXIF orientation 1..=8.
    let cases = [
        (1u8, 256u32, 128u32, red, green, blue, yellow),
        (2, 256, 128, green, red, yellow, blue),
        (3, 256, 128, yellow, blue, green, red),
        (4, 256, 128, blue, yellow, red, green),
        (5, 128, 256, red, blue, green, yellow),
        (6, 128, 256, blue, red, yellow, green),
        (7, 128, 256, yellow, green, blue, red),
        (8, 128, 256, green, yellow, red, blue),
    ];
    for &(orient, ew, eh, tl, tr, bl, br) in &cases {
        for little in [true, false] {
            let tagged = inject_exif_orientation(&plain_jpg, orient, little);
            assert_eq!(exif::jpeg_metadata(&tagged), Some(orient));
            let out = process_bytes(&codecs, &tagged, 256, ImageFormat::Jpeg)
                .unwrap_or_else(|_| panic!("orient {orient} little={little} failed"));
            let dec = codecs.png.decode(&out).unwrap();
            assert_eq!((dec.width, dec.height), (ew, eh), "orient {orient} dims");
            let mx = ew / 4;
            let my = eh / 4;
            assert!(
                close_rgb(pixel_at(&dec, mx, my), tl, 25),
                "orient {orient} TL"
            );
            assert!(
                close_rgb(pixel_at(&dec, ew - 1 - mx, my), tr, 25),
                "orient {orient} TR"
            );
            assert!(
                close_rgb(pixel_at(&dec, mx, eh - 1 - my), bl, 25),
                "orient {orient} BL"
            );
            assert!(
                close_rgb(pixel_at(&dec, ew - 1 - mx, eh - 1 - my), br, 25),
                "orient {orient} BR"
            );
        }
    }
}

#[test]
fn webp_static_alpha_and_animated_rejection() {
    if Command::new("magick").arg("--version").output().is_err() {
        eprintln!("SKIP webp_static_alpha_and_animated_rejection: magick absent");
        return;
    }
    let codecs = Codecs::load().expect("codecs");
    if codecs.webp.is_none() {
        eprintln!("SKIP webp test: libwebp.so.7 absent");
        return;
    }
    let dir = crate::backend::testdir::TestDir::new("imgthumb-webp");
    let opaque = dir.join("opaque.webp");
    let alpha = dir.join("alpha.webp");
    let anim = dir.join("anim.webp");
    assert!(Command::new("magick")
        .args(["-size", "640x320", "xc:#3060c0"])
        .arg(&opaque)
        .status()
        .unwrap()
        .success());
    assert!(Command::new("magick")
        .args(["-size", "400x400", "xc:rgba(200,50,50,0.5)"])
        .arg(&alpha)
        .status()
        .unwrap()
        .success());
    assert!(Command::new("magick")
        .args(["-delay", "10", "-size", "64x64", "xc:red", "xc:blue"])
        .arg(&anim)
        .status()
        .unwrap()
        .success());
    let out_opaque = process_bytes(
        &codecs,
        &std::fs::read(&opaque).unwrap(),
        256,
        ImageFormat::Webp,
    )
    .expect("static webp");
    assert_eq!(png_dims(&out_opaque), (256, 128));
    let out_alpha = process_bytes(
        &codecs,
        &std::fs::read(&alpha).unwrap(),
        256,
        ImageFormat::Webp,
    )
    .expect("alpha webp");
    let dec_alpha = codecs.png.decode(&out_alpha).unwrap();
    assert_eq!(
        (dec_alpha.width, dec_alpha.height, dec_alpha.channels),
        (256, 256, 4)
    );
    assert!(dec_alpha.pixels[3] < 200 && dec_alpha.pixels[3] > 60);
    assert!(
        process_bytes(
            &codecs,
            &std::fs::read(&anim).unwrap(),
            256,
            ImageFormat::Webp
        )
        .is_err(),
        "animated WebP must be rejected"
    );
}
