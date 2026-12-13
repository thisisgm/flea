use super::{super::photo_tests::Root, *};
use flea::backend::imagesize;
use std::{borrow::Cow, io::BufWriter};

fn encode(path: &std::path::Path, colour: png::ColorType, bytes: &[u8], exif: Option<Vec<u8>>) {
    let file = BufWriter::new(File::create(path).unwrap());
    let mut info = png::Info::with_size(4, 2);
    info.color_type = colour;
    info.exif_metadata = exif.map(Cow::Owned);
    let mut writer = png::Encoder::with_info(file, info)
        .unwrap()
        .write_header()
        .unwrap();
    writer.write_image_data(bytes).unwrap();
    writer.finish().unwrap();
}

#[test]
fn native_png_swizzles_rgb_and_rgba_and_downscale_matches_simd() {
    let root = Root::new();
    let path = root.0.join("source.png");
    let rgb = [200, 10, 41, 52, 100, 0, 11, 8, 199, 128, 40, 72].repeat(2);
    let rgba = [
        200, 10, 41, 255, 52, 100, 0, 128, 11, 8, 199, 0, 128, 40, 72, 42,
    ]
    .repeat(2);
    for (colour, pixels, native, reduced) in [
        (
            png::ColorType::Rgb,
            &rgb,
            [
                41, 10, 200, 255, 0, 100, 52, 255, 199, 8, 11, 255, 72, 40, 128, 255,
            ]
            .repeat(2),
            super::super::resize::reduce::<3>(&rgb, (4, 2), (2, 1), [2, 1, 0, 3]),
        ),
        (
            png::ColorType::Rgba,
            &rgba,
            [
                41, 10, 200, 255, 0, 100, 52, 128, 199, 8, 11, 0, 72, 40, 128, 42,
            ]
            .repeat(2),
            super::super::resize::reduce_alpha(&rgba, (4, 2), (2, 1), [2, 1, 0, 3]),
        ),
    ] {
        encode(&path, colour, pixels, None);
        let read = |target| decode(File::open(&path).unwrap(), target, &|| true, false).unwrap();
        assert_eq!(read((4, 2)).as_bytes(0), Some(native.as_slice()));
        assert_eq!(read((2, 1)).as_bytes(0), Some(reduced.as_slice()));
    }
}

#[test]
fn png_exif_orientation_matches_the_header_and_both_decoders() {
    let root = Root::new();
    let path = root.0.join("rotated.png");
    let mut tiff = vec![73, 73, 42, 0, 0, 32, 0, 0];
    tiff.resize(8192, 0);
    tiff.extend_from_slice(&[1, 0, 18, 1, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0]);
    let stored = [
        10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255, 100, 110, 120, 255, 130, 140, 150, 255,
        160, 170, 180, 255, 190, 200, 210, 255, 220, 230, 240, 255,
    ];
    encode(&path, png::ColorType::Rgba, &stored, Some(tiff));
    assert_eq!(
        imagesize::header(&path),
        Some(imagesize::Header {
            width: 4,
            height: 2,
            orientation: 6
        })
    );
    let sharp = decode(File::open(&path).unwrap(), (2, 4), &|| true, false).unwrap();
    let first = super::super::photo_png_first::decode(File::open(&path).unwrap(), (2, 4), &|| true)
        .unwrap();
    for raster in [sharp, first] {
        assert_eq!((raster.size(0).width.0, raster.size(0).height.0), (2, 4));
        assert_eq!(
            &raster.as_bytes(0).unwrap()[..8],
            &[150, 140, 130, 255, 30, 20, 10, 255]
        );
    }
}

#[test]
fn wide_alpha_png_downscale_matches_an_independent_premultiplied_reference() {
    let root = Root::new();
    let path = root.0.join("wide-alpha.png");
    let source = image::RgbaImage::from_fn(33, 10, |x, y| {
        image::Rgba([
            32 + x as u8,
            190 - y as u8,
            71,
            ((13 * x + 17 * y) % 156 + 100) as u8,
        ])
    });
    source.save(&path).unwrap();
    let premultiplied = image::ImageBuffer::from_fn(source.width(), source.height(), |x, y| {
        let [r, g, b, a] = source.get_pixel(x, y).0.map(|v| f32::from(v) / 255.);
        image::Rgba([b * a, g * a, r * a, a])
    });
    let target = (17, 5);
    let reference = image::imageops::resize(
        &premultiplied,
        target.0,
        target.1,
        image::imageops::FilterType::CatmullRom,
    );
    let expected: Vec<_> = reference
        .pixels()
        .flat_map(|p| {
            let [b, g, r, a] = p.0;
            [b / a, g / a, r / a, a].map(|v| (v.clamp(0., 1.) * 255.).round() as u8)
        })
        .collect();
    let picture = decode(File::open(&path).unwrap(), target, &|| true, false).unwrap();
    let actual = picture.as_bytes(0).unwrap();
    assert_eq!(actual.len(), expected.len());
    assert!(actual
        .iter()
        .zip(&expected)
        .all(|(got, want)| got.abs_diff(*want) <= 1));
}

#[test]
fn png_prefetch_rejects_animation_control_in_a_png_named_file() {
    let root = Root::new();
    let path = root.0.join("animated.png");
    let mut png = png::Encoder::new(BufWriter::new(File::create(&path).unwrap()), 4, 2);
    png.set_color(png::ColorType::Rgba);
    png.set_animated(2, 0).unwrap();
    let mut writer = png.write_header().unwrap();
    writer.write_image_data(&[255; 32]).unwrap();
    writer.write_image_data(&[0; 32]).unwrap();
    writer.finish().unwrap();
    assert!(decode(File::open(&path).unwrap(), (4, 2), &|| true, true).is_err());
    assert!(decode(File::open(&path).unwrap(), (4, 2), &|| true, false).is_ok());
}
