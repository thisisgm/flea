use super::super::slot_decode_tests::Sandbox;
use super::*;
use gpui::{AppContext, TestAppContext};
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
                load_file_with(&file, Some(16), cx, move || calls.set(calls.get() + 1)).await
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
