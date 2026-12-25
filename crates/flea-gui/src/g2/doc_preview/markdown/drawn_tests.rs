use super::*;
use crate::tiff_preview_fixtures as fixtures;
use std::io::Write;

fn tiff(bytes: &[u8]) -> Result<DynamicImage, String> {
    decode_picture(bytes, TIFF_MAX_PIXELS, TIFF_MAX_DECODED)
}

fn svg() -> SvgRenderer {
    SvgRenderer::new(Arc::new(()))
}

fn size(drawn: &Drawn) -> (i32, i32) {
    let size = drawn.0.size(0);
    (size.width.into(), size.height.into())
}

fn encoded(width: u32, height: u32, format: image::ImageFormat) -> Vec<u8> {
    let mut out = Vec::new();
    image::RgbImage::from_fn(width, height, |x, y| image::Rgb([x as u8, y as u8, 7]))
        .write_to(&mut Cursor::new(&mut out), format)
        .unwrap();
    out
}

#[test]
fn inline_tiffs_obey_the_shared_and_in_process_budgets() {
    use image::ImageEncoder;

    for bytes in fixtures::oversized() {
        assert_eq!(tiff(&bytes).unwrap_err(), "TIFF exceeds the decode budget");
    }
    let (width, height) = (4096, 4097);
    let mut over_pixels = Vec::new();
    image::codecs::tiff::TiffEncoder::new(std::io::Cursor::new(&mut over_pixels))
        .write_image(
            &vec![0; (width * height) as usize],
            width,
            height,
            image::ExtendedColorType::L8,
        )
        .unwrap();
    let svg = SvgRenderer::new(Arc::new(()));
    assert!(draw(&over_pixels, 2., STILL_PIXELS, &svg).is_none());
    let over_bytes = fixtures::directory(true, (4_000, 4_000), 3, 32, 1);
    for bytes in [over_pixels, over_bytes] {
        assert!(tiff(&bytes)
            .unwrap_err()
            .contains("outside the decode bound"));
    }
}

#[test]
fn small_inline_tiffs_keep_their_natural_size() {
    let svg = SvgRenderer::new(Arc::new(()));
    for big in [false, true] {
        for (orientation, expected) in [(1, (2., 1.)), (6, (1., 2.))] {
            let (_, natural) =
                draw(&fixtures::small(big, orientation), 2., STILL_PIXELS, &svg).unwrap();
            assert_eq!(natural, expected);
        }
    }
}

// Run-length pixels make a real bomb of sixty bytes: with no cap this file decodes to every pixel its header names.
#[test]
fn a_raster_bomb_is_refused_by_its_header() {
    // Sample: "BM", the file size, 0, the pixel offset 58, then a 40-byte header naming width, height, 1 plane, 8 bits, RLE8 and 1 colour; that colour; the end-of-bitmap mark.
    let bmp = |width: u32, height: u32| {
        let mut out = b"BM".to_vec();
        let size = [60, 0, 58, 40, width, height];
        let shape = [1 | 8 << 16, 1, 2, 0, 0, 1, 0, 7];
        for word in size.into_iter().chain(shape) {
            out.extend_from_slice(&u32::to_le_bytes(word));
        }
        out.extend_from_slice(&[0, 1]);
        out
    };
    let small = draw(&bmp(16, 8), 1., STILL_PIXELS, &svg()).unwrap();
    assert_eq!(small.1, (16., 8.), "the same bytes at an honest size draw");
    assert!(draw(&bmp(8_193, 8_192), 1., STILL_PIXELS, &svg()).is_none());
    assert!(draw(&bmp(60_000, 60_000), 1., STILL_PIXELS, &svg()).is_none());
}

#[test]
fn a_still_past_its_cap_is_reduced_and_keeps_its_natural_size() {
    let png = encoded(400, 100, image::ImageFormat::Png);
    let whole = draw(&png, 1., STILL_PIXELS, &svg()).unwrap();
    assert_eq!((size(&whole), whole.1), ((400, 100), (400., 100.)));
    assert_eq!(
        &whole.0.as_bytes(0).unwrap()[4..8],
        [7, 0, 1, 255],
        "BGRA rows"
    );
    let small = draw(&png, 1., 10_000, &svg()).unwrap();
    assert_eq!((size(&small), small.1), ((200, 50), (400., 100.)));
    let (w, h) = inside((40_000, 10), STILL_PIXELS);
    assert_eq!((w, h), (MAX_EDGE, 4), "no side passes the edge cap");
}

fn gif(side: u16, frames: usize) -> Vec<u8> {
    // Valid GIF89a with a side x side logical screen and 1x1 sub-frames; decoding still materializes full side x side RGBA frames.
    let mut out = Vec::with_capacity(20 + frames * 23);
    out.extend_from_slice(b"GIF89a");
    out.extend_from_slice(&side.to_le_bytes());
    out.extend_from_slice(&side.to_le_bytes());
    out.extend_from_slice(&[0x80, 0x00, 0x00, 9, 9, 9, 0, 0, 0]);
    for _ in 0..frames {
        out.extend_from_slice(&[0x21, 0xF9, 0x04, 0x00, 0x0A, 0x00, 0x00, 0x00]);
        out.extend_from_slice(&[0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0]);
        out.extend_from_slice(&[0x02, 0x02, 0x44, 0x01, 0x00]);
    }
    out.push(0x3B);
    out
}

#[test]
fn an_animation_plays_inside_the_held_cap_and_stands_still_past_it() {
    let playing = draw(&gif(20, 3), 1., STILL_PIXELS, &svg()).unwrap();
    assert_eq!((playing.0.frame_count(), playing.1), (3, (20., 20.)));
    // 2000 by 2000 is 16 MB a frame, so the seventeenth passes 256 MiB.
    let past = draw(&gif(2000, 18), 1., STILL_PIXELS, &svg()).unwrap();
    assert_eq!((past.0.frame_count(), past.1), (1, (2000., 2000.)));
}

// The wire refuses an answer of more frames than its cap, so one frame past it must not cost the picture.
#[test]
fn an_animation_past_the_wires_frame_cap_stands_on_its_first_frame() {
    use crate::g2::quick_look_overlay::jail::wire;
    for (frames, drawn) in [(MAX_FRAMES, MAX_FRAMES), (MAX_FRAMES + 1, 1)] {
        let picture = draw(&gif(1, frames), 1., STILL_PIXELS, &svg()).unwrap();
        assert_eq!((picture.0.frame_count(), picture.1), (drawn, (1., 1.)));
        let sent = wire::layout(&wire::views(&picture.0).unwrap());
        assert!(sent.is_some(), "{frames} frames cross the wire");
    }
}

#[test]
fn an_svg_is_held_inside_the_raster_cap_and_reads_no_file() {
    let of = |width: u32, height: u32| {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}"><rect width="9" height="9"/></svg>"#
        )
    };
    let small = draw(of(30, 18).as_bytes(), 2., STILL_PIXELS, &svg()).unwrap();
    assert_eq!((size(&small), small.1), ((120, 72), (30., 18.)));
    let huge = draw(of(100_000, 50_000).as_bytes(), 2., STILL_PIXELS, &svg()).unwrap();
    let ((w, h), natural) = (size(&huge), huge.1);
    assert!(w as u64 * h as u64 <= MAX_RASTER_PIXELS, "{w}x{h}");
    assert!((natural.0 - 100_000.).abs() < 50. && (natural.1 - 50_000.).abs() < 50.);
    let mut long = of(9, 9).into_bytes();
    long.resize(4 * 1024 * 1024 + 1, b' ');
    assert!(
        draw(&long, 1., STILL_PIXELS, &svg()).is_none(),
        "past the SVG byte cap"
    );

    let dir = crate::dirwake::tests::scratch("md-svg");
    let secret = dir.path().join("secret.png");
    let mut file = std::fs::File::create(&secret).unwrap();
    file.write_all(&encoded(8, 8, image::ImageFormat::Png))
        .unwrap();
    let linking = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><image href="{}" width="8" height="8"/></svg>"#,
        secret.display()
    );
    let drawn = draw(linking.as_bytes(), 1., STILL_PIXELS, &svg()).unwrap();
    let blank = drawn.0.as_bytes(0).unwrap().iter().all(|byte| *byte == 0);
    assert!(blank, "an SVG pulls in no file of the user's");
}
