use super::*;
use crate::dirwake::tests::scratch;
use flea::bytename::path_text;
use image::ImageEncoder;
use std::{
    ffi::OsStr,
    fs::{self, File},
    io::Seek,
    os::unix::ffi::OsStrExt,
    process::Command,
};

fn rgba_png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgba);
    let mut writer = encoder.write_header().unwrap();
    writer
        .write_image_data(&[17, 34, 51, 68].repeat((width * height) as usize))
        .unwrap();
    writer.finish().unwrap();
    bytes
}

#[test]
fn font_snippets_preserve_indentation_and_trim_each_right_edge() {
    let mut pixels = image::RgbaImage::new(10, 26);
    for (y, x) in [(0, 2), (2, 0), (4, 5), (6, 0), (8, 8)] {
        pixels.put_pixel(x, y, image::Rgba([1, 2, 3, 255]));
    }
    let image = Arc::new(RenderImage::new([image::Frame::new(pixels)]));
    let (image, _) = snippets((image, (10, 26))).unwrap();
    for (frame, (w, h)) in [(3, 2), (6, 6), (9, 18)].into_iter().enumerate() {
        let size = image.size(frame);
        assert_eq!((size.width.0, size.height.0), (w, h));
    }
    assert_eq!(&image.as_bytes(1).unwrap()[17 * 4..18 * 4], &[1, 2, 3, 255]);
    let malformed = read_line(&rgba_png(8, 11)[..], &mut 1024).unwrap();
    assert!(snippets(malformed).is_none());
}

#[test]
fn reads_the_exact_path_and_keeps_bgra_and_alpha() {
    let dir = scratch("font-sample-exact");
    let path = dir.path().join(OsStr::from_bytes(b"ink-\xff.png"));
    fs::write(&path, rgba_png(2, 1)).unwrap();
    let mut left = 2;
    let (image, size) = line(&path_text(&path), &mut left).unwrap();
    assert_eq!(size, (2, 1));
    assert_eq!(image.as_bytes(0).unwrap(), [51, 34, 17, 68].repeat(2));
    assert_eq!(left, 0);
}

#[test]
fn keeps_legacy_palette_transparency() {
    let dir = scratch("font-sample-indexed");
    let path = dir.path().join("palette.png");
    let mut encoder = png::Encoder::new(File::create(&path).unwrap(), 2, 1);
    encoder.set_color(png::ColorType::Indexed);
    encoder.set_depth(png::BitDepth::One);
    encoder.set_palette(vec![10, 20, 30, 40, 50, 60]);
    encoder.set_trns(vec![0, 200]);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[0b0100_0000]).unwrap();
    writer.finish().unwrap();
    let mut left = MAX_PIXELS;
    let (image, _) = line(&path_text(&path), &mut left).unwrap();
    assert_eq!(image.as_bytes(0).unwrap(), [30, 20, 10, 0, 60, 50, 40, 200]);
}

#[test]
fn rejects_wrong_types_and_incomplete_or_corrupt_pngs() {
    let dir = scratch("font-sample-corrupt");
    let path = dir.path().join("sample.png");
    let mut left = MAX_PIXELS;
    assert!(line(&path_text(dir.path()), &mut left).is_none());
    assert!(line(&path_text(&path), &mut left).is_none());
    assert!(Command::new("mkfifo")
        .arg(&path)
        .status()
        .unwrap()
        .success());
    assert!(line(&path_text(&path), &mut left).is_none());
    fs::remove_file(&path).unwrap();

    let mut png = rgba_png(1, 1);
    let len = png.len();
    image::codecs::qoi::QoiEncoder::new(File::create(&path).unwrap())
        .write_image(&[17, 34, 51, 68], 1, 1, image::ExtendedColorType::Rgba8)
        .unwrap();
    assert!(line(&path_text(&path), &mut left).is_none());
    fs::write(&path, &png[..len - 1]).unwrap();
    assert!(line(&path_text(&path), &mut left).is_none());
    png[len - 1] ^= 1;
    fs::write(&path, &png).unwrap();
    assert!(line(&path_text(&path), &mut left).is_none());
    png[len - 1] ^= 1;
    png.push(0);
    fs::write(&path, png).unwrap();
    assert!(line(&path_text(&path), &mut left).is_none());
    assert_eq!(left, MAX_PIXELS);
}

#[test]
fn rejects_animated_samples() {
    let dir = scratch("font-sample-animated");
    let path = dir.path().join("animated.png");
    let mut encoder = png::Encoder::new(File::create(&path).unwrap(), 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_animated(1, 0).unwrap();
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[17, 34, 51, 68]).unwrap();
    writer.finish().unwrap();

    let mut left = MAX_PIXELS;
    assert!(line(&path_text(&path), &mut left).is_none());
    assert_eq!(left, MAX_PIXELS);
}

#[test]
fn bounds_dimensions_and_the_shared_sheet_budget() {
    let dir = scratch("font-sample-pixels");
    let path = dir.path().join("sample.png");
    let mut left = MAX_PIXELS;
    for (width, height) in [(MAX_WIDTH + 1, 1), (1, MAX_HEIGHT + 1)] {
        fs::write(&path, rgba_png(width, height)).unwrap();
        assert!(line(&path_text(&path), &mut left).is_none());
    }
    assert_eq!(left, MAX_PIXELS);

    fs::write(&path, rgba_png(2, 1)).unwrap();
    let mut left = 3;
    assert!(line(&path_text(&path), &mut left).is_some());
    assert!(line(&path_text(&path), &mut left).is_none());
    assert_eq!(left, 1);
}

#[test]
fn rejects_oversized_input_even_if_it_grows_after_open() {
    let dir = scratch("font-sample-growth");
    let path = dir.path().join("sample.png");
    let png = rgba_png(1, 1);
    fs::write(&path, &png).unwrap();

    let mut file = crate::g2::doc_preview::open_bounded(&path_text(&path), MAX_BYTES).unwrap();
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(MAX_BYTES + 2)
        .unwrap();

    let mut left = MAX_PIXELS;
    assert!(line(&path_text(&path), &mut left).is_none());
    assert!(read_line(&mut file, &mut left).is_none());
    assert_eq!(file.stream_position().unwrap(), MAX_BYTES + 1);
    assert_eq!(left, MAX_PIXELS);
}
