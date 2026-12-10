// Color-management fallback (JPEG APP2 ICC, PNG iCCP/eXIf, WebP ICCP/EXIF), TIFF count check, and explicit Turbo/Jpeg62 decode tests.
use super::*;
use crate::backend::testdir::TestDir;
use std::process::Command;

fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                0xEDB8_8320 ^ (crc >> 1)
            } else {
                crc >> 1
            };
        }
    }
    crc ^ 0xFFFF_FFFF
}

fn inject_jpeg_segment(jpeg: &[u8], marker: u8, payload: &[u8]) -> Vec<u8> {
    assert!(jpeg.starts_with(&exif::JPEG_SOI));
    let seg_len = u16::try_from(payload.len() + 2).expect("segment fits u16");
    let mut out = Vec::with_capacity(jpeg.len() + 4 + payload.len());
    out.extend_from_slice(&jpeg[..2]);
    out.extend_from_slice(&[0xFF, marker]);
    out.extend_from_slice(&seg_len.to_be_bytes());
    out.extend_from_slice(payload);
    out.extend_from_slice(&jpeg[2..]);
    out
}

fn inject_png_chunk(png: &[u8], chunk_type: &[u8; 4], data: &[u8], after_idat: bool) -> Vec<u8> {
    assert!(png.starts_with(&pngio::PNG_SIG));
    // Standard PNG layout: 8-byte signature + 25-byte IHDR chunk at start, 12-byte IEND chunk at end.
    let insert_at = if after_idat { png.len() - 12 } else { 33 };
    let mut typed = Vec::with_capacity(4 + data.len());
    typed.extend_from_slice(chunk_type);
    typed.extend_from_slice(data);
    let crc = crc32_ieee(&typed);
    let mut out = Vec::with_capacity(png.len() + 12 + data.len());
    out.extend_from_slice(&png[..insert_at]);
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(&typed);
    out.extend_from_slice(&crc.to_be_bytes());
    out.extend_from_slice(&png[insert_at..]);
    out
}

fn append_riff_chunk(webp: &[u8], tag: &[u8; 4], data: &[u8]) -> Vec<u8> {
    assert!(webp.len() >= 12 && &webp[0..4] == b"RIFF" && &webp[8..12] == b"WEBP");
    let mut out = webp.to_vec();
    if out.len() % 2 == 1 {
        out.push(0);
    }
    out.extend_from_slice(tag);
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
    let riff_size = (out.len() - 8) as u32;
    out[4..8].copy_from_slice(&riff_size.to_le_bytes());
    out
}

fn build_quad_jpeg(codecs: &Codecs, dir: &TestDir, stem: &str) -> Option<(Vec<u8>, Vec<u8>)> {
    if Command::new("magick").arg("--version").output().is_err() {
        return None;
    }
    let png_path = dir.join(&format!("{stem}.png"));
    let jpg_path = dir.join(&format!("{stem}.jpg"));
    let cmyk_path = dir.join(&format!("{stem}-cmyk.jpg"));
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
    std::fs::write(&png_path, codecs.png.encode(&px, 400, 200, 3).unwrap()).unwrap();
    assert!(Command::new("magick")
        .arg(&png_path)
        .args(["-quality", "98"])
        .arg(&jpg_path)
        .status()
        .unwrap()
        .success());
    assert!(Command::new("magick")
        .args(["-size", "64x64", "xc:cyan", "-colorspace", "CMYK"])
        .arg(&cmyk_path)
        .status()
        .unwrap()
        .success());
    Some((
        std::fs::read(&jpg_path).unwrap(),
        std::fs::read(&cmyk_path).unwrap(),
    ))
}

fn assert_quad_colors(img: &DecodedImage) {
    assert_eq!(img.channels, 3);
    let mx = img.width / 4;
    let my = img.height / 4;
    let sample = |x: u32, y: u32| -> [u8; 3] {
        let at = ((y as usize) * (img.width as usize) + (x as usize)) * img.channels;
        [img.pixels[at], img.pixels[at + 1], img.pixels[at + 2]]
    };
    let close = |got: [u8; 3], want: [u8; 3]| -> bool {
        (0..3).all(|i| (i32::from(got[i]) - i32::from(want[i])).abs() <= 25)
    };
    assert!(close(sample(mx, my), [240, 20, 20]), "TL red");
    assert!(
        close(sample(img.width - 1 - mx, my), [20, 220, 20]),
        "TR green"
    );
    assert!(
        close(sample(mx, img.height - 1 - my), [20, 30, 240]),
        "BL blue"
    );
    assert!(
        close(
            sample(img.width - 1 - mx, img.height - 1 - my),
            [240, 230, 20]
        ),
        "BR yellow"
    );
}

#[test]
fn jpeg_app2_icc_profile_returns_fallback() {
    let codecs = Codecs::load().expect("codecs");
    let dir = TestDir::new("imgthumb-jpeg-icc");
    let Some((plain_jpg, _)) = build_quad_jpeg(&codecs, &dir, "icc") else {
        eprintln!("SKIP jpeg_app2_icc_profile_returns_fallback: magick absent");
        return;
    };
    assert_eq!(exif::jpeg_metadata(&plain_jpg), Some(1));
    assert!(process_bytes(&codecs, &plain_jpg, 256, ImageFormat::Jpeg).is_some());

    let icc_payload = b"ICC_PROFILE\0\x01\x01display-p3-stub";
    let with_icc = inject_jpeg_segment(&plain_jpg, 0xE2, icc_payload);
    assert_eq!(exif::jpeg_metadata(&with_icc), None);
    assert!(process_bytes(&codecs, &with_icc, 256, ImageFormat::Jpeg).is_none());

    // APP1 EXIF before APP2 ICC_PROFILE must still scan through to APP2 and trigger fallback.
    let mut exif_payload = b"Exif\0\0II".to_vec();
    exif_payload.extend_from_slice(&42u16.to_le_bytes());
    exif_payload.extend_from_slice(&8u32.to_le_bytes());
    exif_payload.extend_from_slice(&1u16.to_le_bytes());
    exif_payload.extend_from_slice(&0x0112u16.to_le_bytes());
    exif_payload.extend_from_slice(&3u16.to_le_bytes());
    exif_payload.extend_from_slice(&1u32.to_le_bytes());
    exif_payload.extend_from_slice(&6u16.to_le_bytes());
    exif_payload.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    let exif_then_icc = inject_jpeg_segment(&with_icc, 0xE1, &exif_payload);
    assert_eq!(exif::jpeg_metadata(&exif_then_icc), None);
    assert!(process_bytes(&codecs, &exif_then_icc, 256, ImageFormat::Jpeg).is_none());
}

#[test]
fn png_iccp_and_exif_chunks_return_fallback() {
    let codecs = Codecs::load().expect("codecs");
    let pixels = vec![100u8; 64 * 40 * 3];
    let plain = codecs
        .png
        .encode(&pixels, 64, 40, 3)
        .expect("encode plain png");
    assert!(!exif::png_needs_fallback(&plain));
    assert!(process_bytes(&codecs, &plain, 256, ImageFormat::Png).is_some());

    let with_iccp = inject_png_chunk(
        &plain,
        b"iCCP",
        b"Display P3\0\0\x78\x9c\x03\x00\x00\x00\x00\x01",
        false,
    );
    assert!(exif::png_needs_fallback(&with_iccp));
    assert!(process_bytes(&codecs, &with_iccp, 256, ImageFormat::Png).is_none());

    let with_exif_pre = inject_png_chunk(&plain, b"eXIf", b"II*\0\x08\0\0\0", false);
    assert!(exif::png_needs_fallback(&with_exif_pre));
    assert!(process_bytes(&codecs, &with_exif_pre, 256, ImageFormat::Png).is_none());

    let with_exif_post = inject_png_chunk(&plain, b"eXIf", b"II*\0\x08\0\0\0", true);
    assert!(exif::png_needs_fallback(&with_exif_post));
    assert!(process_bytes(&codecs, &with_exif_post, 256, ImageFormat::Png).is_none());
}

#[test]
fn webp_iccp_and_exif_chunks_return_fallback() {
    let mut base_riff = Vec::new();
    base_riff.extend_from_slice(b"RIFF");
    base_riff.extend_from_slice(&16u32.to_le_bytes());
    base_riff.extend_from_slice(b"WEBP");
    base_riff.extend_from_slice(b"VP8 ");
    base_riff.extend_from_slice(&4u32.to_le_bytes());
    base_riff.extend_from_slice(&[0, 0, 0, 0]);
    assert!(!exif::webp_needs_fallback(&base_riff));
    assert!(exif::webp_needs_fallback(&append_riff_chunk(
        &base_riff, b"ICCP", b"profile"
    )));
    assert!(exif::webp_needs_fallback(&append_riff_chunk(
        &base_riff, b"EXIF", b"II*\0"
    )));
    assert!(exif::webp_needs_fallback(&append_riff_chunk(
        &base_riff,
        b"VP8X",
        &[0x20, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    )));
    assert!(exif::webp_needs_fallback(&append_riff_chunk(
        &base_riff,
        b"VP8X",
        &[0x08, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    )));

    let codecs = Codecs::load().expect("codecs");
    if codecs.webp.is_none() || Command::new("magick").arg("--version").output().is_err() {
        return;
    }
    let dir = TestDir::new("imgthumb-webp-icc");
    let src = dir.join("plain.webp");
    assert!(Command::new("magick")
        .args(["-size", "128x64", "xc:#3060c0"])
        .arg(&src)
        .status()
        .unwrap()
        .success());
    let plain = std::fs::read(&src).unwrap();
    assert!(process_bytes(&codecs, &plain, 256, ImageFormat::Webp).is_some());
    let with_iccp = append_riff_chunk(&plain, b"ICCP", b"display-p3-stub");
    assert!(process_bytes(&codecs, &with_iccp, 256, ImageFormat::Webp).is_none());
    let with_exif = append_riff_chunk(&plain, b"EXIF", b"II*\0\x08\0\0\0");
    assert!(process_bytes(&codecs, &with_exif, 256, ImageFormat::Webp).is_none());
}

#[test]
fn tiff_orientation_rejects_non_unit_count_short() {
    let build = |count: u32, orient: u16| -> Vec<u8> {
        let mut tiff = b"II".to_vec();
        tiff.extend_from_slice(&42u16.to_le_bytes());
        tiff.extend_from_slice(&8u32.to_le_bytes());
        tiff.extend_from_slice(&1u16.to_le_bytes());
        tiff.extend_from_slice(&0x0112u16.to_le_bytes());
        tiff.extend_from_slice(&3u16.to_le_bytes());
        tiff.extend_from_slice(&count.to_le_bytes());
        tiff.extend_from_slice(&orient.to_le_bytes());
        tiff.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        tiff
    };
    assert_eq!(exif::tiff_orientation(&build(1, 6)), Some(6));
    assert_eq!(exif::tiff_orientation(&build(0, 6)), None);
    assert_eq!(exif::tiff_orientation(&build(2, 6)), None);
    assert_eq!(exif::tiff_orientation(&build(4, 6)), None);
}

#[test]
fn turbo_jpeg_decoder_decodes_and_scales_directly() {
    let Some(lib) = turbo::TurboLib::load(turbo::SONAME) else {
        eprintln!("SKIP turbo_jpeg_decoder_decodes_and_scales_directly: libturbojpeg.so.0 absent");
        assert!(
            jpeglib::JpegLib::load(jpeglib::SONAME).is_some(),
            "at least one JPEG library must be present on builder"
        );
        return;
    };
    let png = pngio::PngLib::load(pngio::SONAME).expect("libpng16.so.16");
    let codecs = Codecs {
        png,
        jpeg: Some(JpegCodec::Turbo(lib)),
        webp: None,
    };
    let dir = TestDir::new("imgthumb-turbo-direct");
    let Some((jpg, cmyk)) = build_quad_jpeg(&codecs, &dir, "turbo") else {
        eprintln!("SKIP turbo_jpeg_decoder_decodes_and_scales_directly: magick absent");
        return;
    };
    let dec = lib.decode(&jpg, 256).expect("libturbojpeg direct decode");
    assert!(dec.width >= 256 && dec.height >= 128);
    assert_quad_colors(&dec);
    let thumb = process_bytes(&codecs, &jpg, 256, ImageFormat::Jpeg).expect("turbo process_bytes");
    let out = png.decode(&thumb).expect("decode turbo thumbnail");
    assert_eq!((out.width, out.height), (256, 128));
    assert_quad_colors(&out);
    assert!(lib.decode(b"not-a-jpeg", 256).is_none());
    assert!(lib.decode(&cmyk, 256).is_none());
}

#[test]
fn jpeg62_decoder_decodes_and_scales_directly() {
    let Some(lib) = jpeglib::JpegLib::load(jpeglib::SONAME) else {
        eprintln!("SKIP jpeg62_decoder_decodes_and_scales_directly: libjpeg.so.62 absent");
        assert!(
            turbo::TurboLib::load(turbo::SONAME).is_some(),
            "at least one JPEG library must be present on builder"
        );
        return;
    };
    let png = pngio::PngLib::load(pngio::SONAME).expect("libpng16.so.16");
    let codecs = Codecs {
        png,
        jpeg: Some(JpegCodec::Jpeg62(lib)),
        webp: None,
    };
    let dir = TestDir::new("imgthumb-jpeg62-direct");
    let Some((jpg, cmyk)) = build_quad_jpeg(&codecs, &dir, "jpeg62") else {
        eprintln!("SKIP jpeg62_decoder_decodes_and_scales_directly: magick absent");
        return;
    };
    let dec = lib.decode(&jpg, 256).expect("libjpeg62 direct decode");
    assert!(dec.width >= 256 && dec.height >= 128);
    assert_quad_colors(&dec);
    let thumb = process_bytes(&codecs, &jpg, 256, ImageFormat::Jpeg).expect("jpeg62 process_bytes");
    let out = png.decode(&thumb).expect("decode jpeg62 thumbnail");
    assert_eq!((out.width, out.height), (256, 128));
    assert_quad_colors(&out);
    assert!(lib.decode(b"not-a-jpeg", 256).is_none());
    assert!(lib.decode(&cmyk, 256).is_none());
}
