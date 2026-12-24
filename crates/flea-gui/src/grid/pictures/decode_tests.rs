use super::super::slot_decode_tests::Sandbox;
use super::*;
use flea::rawthumb::{exclusive_pak_temp, pack_bgra_and_png, publish_raw, take_raw, unpack_pak};
use gpui::{AppContext, TestAppContext};
use std::fs::{self, DirBuilder};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::{cell::Cell, rc::Rc};

#[gpui::test]
fn only_non_png_files_start_the_fallback_loader(cx: &mut TestAppContext) {
    let dir = Sandbox::new("lazy-fallback");
    let png = dir.0.join("valid.png");
    image::RgbaImage::from_pixel(48, 24, image::Rgba([200, 100, 40, 255]))
        .save(&png)
        .unwrap();
    let corrupt = dir.0.join("corrupt.png");
    std::fs::write(&corrupt, PNG_MAGIC).unwrap();
    let jpeg = dir.0.join("valid.jpg");
    image::RgbImage::from_pixel(48, 24, image::Rgb([200, 100, 40]))
        .save(&jpeg)
        .unwrap();

    let owner = cx.new(|_| ());
    let calls = Rc::new(Cell::new(0));
    for (file, expected_calls, expect_image) in [
        (png.to_str().unwrap(), 0, true),
        (corrupt.to_str().unwrap(), 0, false),
        (jpeg.to_str().unwrap(), 1, true),
    ] {
        let task = owner.update(cx, |_, cx| {
            let calls = Rc::clone(&calls);
            let file = file.to_owned();
            cx.spawn(async move |_, cx| {
                let lease = cx.update(crate::heap_trim::begin_decode);
                load_file_with(&file, Some(16), cx, lease, move || {
                    calls.set(calls.get() + 1)
                })
                .await
            })
        });
        cx.run_until_parked();
        let decoded = futures_lite::future::block_on(futures_lite::future::poll_once(task))
            .expect("decode completed");
        assert_eq!(calls.get(), expected_calls);
        assert_eq!(decoded.is_some(), expect_image);
        if let Some(decoded) = decoded {
            let size = decoded.image.size(0);
            assert_eq!((size.width.0, size.height.0), (16, 8));
            assert_eq!(decoded.capped, Some(16));
        }
    }
}

fn handoff_runtime(test: &str) -> Option<PathBuf> {
    const CHILD: &str = "FLEA_TEST_DECODE_HANDOFF_CHILD";
    if std::env::var_os(CHILD).as_deref() != Some(test.as_ref()) {
        let dir = Sandbox::new("decode-handoff");
        let runtime = dir.0.join("runtime");
        DirBuilder::new().mode(0o700).create(&runtime).unwrap();
        let exact = format!("{}::{test}", module_path!().split_once("::").unwrap().1);
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &exact, "--nocapture"])
            .env(CHILD, test)
            .env("XDG_RUNTIME_DIR", runtime)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "{stdout}\n{stderr}"
        );
        return None;
    }

    let runtime = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap());
    assert!(runtime.is_absolute());
    assert!(runtime
        .parent()
        .is_some_and(|p| p.join(".flea-test-sandbox").is_file()));
    fs::remove_file(exclusive_pak_temp().unwrap()).unwrap();
    Some(runtime)
}

fn bgra_sidecars(runtime: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    fs::read_dir(runtime.join("flea-raw"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "bgra"))
}

#[test]
fn raw_handoff_matches_rgb_and_rgba_png_decode() {
    let Some(runtime) = handoff_runtime("raw_handoff_matches_rgb_and_rgba_png_decode") else {
        return;
    };
    let path = runtime.join("0123456789abcdef0123456789abcdef.png");
    let (width, height) = (9, 5);
    for (channels, color) in [(3, image::ColorType::Rgb8), (4, image::ColorType::Rgba8)] {
        let pixels: Vec<_> = (0..width * height)
            .flat_map(|n| {
                let px = [
                    (n * 11) as u8,
                    (n * 19) as u8,
                    (n * 31) as u8,
                    (n * 53) as u8,
                ];
                px.into_iter().take(channels)
            })
            .collect();
        image::save_buffer(&path, &pixels, width, height, color).unwrap();
        let png = fs::read(&path).unwrap();
        let packed = pack_bgra_and_png(&pixels, width, height, channels, &png).unwrap();
        let (w, h, bgra, _) = unpack_pak(&packed).unwrap();
        for (edge, cap) in [
            (None, None),
            (Some(12), None),
            (Some(4), Some(4)),
            (Some(0), Some(1)),
        ] {
            let expected = decode_png(&path, edge).unwrap();
            publish_raw(&path, &fs::metadata(&path).unwrap(), w, h, bgra);
            assert_eq!(bgra_sidecars(&runtime).count(), 1);
            let actual = decode_png(&path, edge).unwrap();
            assert_eq!(bgra_sidecars(&runtime).count(), 0);
            assert!(take_raw(&path).is_none());
            assert_eq!(actual.capped, cap);
            assert_eq!(actual.capped, expected.capped);
            assert_eq!(actual.image.size(0), expected.image.size(0));
            assert_eq!(actual.image.as_bytes(0), expected.image.as_bytes(0));
        }
    }
}

#[test]
fn decode_png_file_consumes_bgra_before_reading_png_pixels() {
    let Some(runtime) = handoff_runtime("decode_png_file_consumes_bgra_before_reading_png_pixels")
    else {
        return;
    };
    let path = runtime.join("0123456789abcdef0123456789abcdef.png");
    let disk_rgba = [10, 20, 30, 255];
    let sentinel_bgra = [53, 41, 29, 255];
    image::save_buffer(&path, &disk_rgba, 1, 1, image::ColorType::Rgba8).unwrap();
    publish_raw(&path, &fs::metadata(&path).unwrap(), 1, 1, &sentinel_bgra);
    let handoff = bgra_sidecars(&runtime).next().unwrap();

    let PngOutcome::Decoded(first) = decode_png_file(&path, None) else {
        panic!("expected BGRA handoff");
    };
    assert_eq!(first.image.as_bytes(0), Some(sentinel_bgra.as_slice()));
    assert!(!handoff.exists());

    let PngOutcome::Decoded(second) = decode_png_file(&path, None) else {
        panic!("expected PNG fallback");
    };
    assert_eq!(second.image.as_bytes(0), Some([30, 20, 10, 255].as_slice()));
}

#[test]
fn a_transparent_icon_keeps_its_edge_color_at_every_thumbnail_size() {
    let root = Sandbox::new("icon-edges");
    let path = root.0.join("icon.png");
    // Black hides under the transparent corner, which a straight reduction would pull into the edge.
    image::RgbaImage::from_fn(64, 64, |x, y| {
        let alpha = (255 - (x + y).min(63) as u8 * 4).saturating_sub(3);
        let ink = if alpha == 0 { [0; 3] } else { [240, 200, 160] };
        image::Rgba([ink[0], ink[1], ink[2], alpha])
    })
    .save(&path)
    .unwrap();
    for edge in [48, 20, 9] {
        let decoded = decode_png(&path, Some(edge)).unwrap();
        let again = shrink_image(&decoded.image, edge / 2).unwrap();
        for image in [&decoded.image, &again.image] {
            for px in image.as_bytes(0).unwrap().as_chunks::<4>().0 {
                let near = |at: usize, want: u8| px[at].abs_diff(want) <= 1;
                let kept = near(0, 160) && near(1, 200) && near(2, 240);
                assert!(px[3] == 0 || kept, "{edge}: {px:?} left the icon's color");
            }
        }
    }
}
