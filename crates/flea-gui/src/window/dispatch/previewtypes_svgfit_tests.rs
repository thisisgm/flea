//! The live Columns preview fills its frame with a small vector and keeps a small raster at its own device pixels.
use super::previewtypes_kinds_tests::Root;
use super::previewtypes_tests::{file, local, meta, open, thumbed};
use crate::window::u07_tests::read;
use gpui::{TestAppContext, VisualTestContext};
use std::time::Duration;

/// Draw frames and advance the test clock for the background decode.
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..40 {
        cx.executor().advance_clock(Duration::from_millis(300));
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
    }
}

/// The drawn picture's size, the frame room it sits in and the window scale, for one 60 by 40 image file under the given row name.
fn drawn(
    cx: &mut TestAppContext,
    tag: &str,
    name: &str,
    icon: &str,
) -> ((f32, f32), (f32, f32), f32) {
    let root = Root::new(tag);
    let dir = root.0.to_string_lossy().into_owned();
    let picture = root.0.join("picture.png");
    image::RgbaImage::from_pixel(60, 40, image::Rgba([255; 4]))
        .save(&picture)
        .unwrap();
    let (shell, cx) = open(cx, &dir);
    super::test_shell::land(
        &shell,
        cx,
        &dir,
        vec![file(name, icon, "Image", 0o100644)],
        1,
    );
    let lines = local(&shell, cx, &dir);
    meta(&shell, cx, &lines, r#","w":60,"h":40"#);
    thumbed(&shell, cx, &lines, 0, &picture.to_string_lossy());
    settle(cx);
    assert_eq!(
        read(&shell, cx, "previewColumnState", &[]),
        "image",
        "{name}"
    );
    let image = cx
        .debug_bounds("column-preview-image")
        .expect("the picture is drawn");
    let room = cx
        .debug_bounds("column-preview-picture")
        .expect("the frame is drawn");
    (
        (f32::from(image.size.width), f32::from(image.size.height)),
        (f32::from(room.size.width), f32::from(room.size.height)),
        cx.update(|window, _| window.scale_factor()),
    )
}

#[gpui::test]
fn a_small_svg_fills_the_live_column_frame(cx: &mut TestAppContext) {
    let ((w, h), (room_w, room_h), _) = drawn(cx, "svgfit-svg", "logo.svg", "image-svg+xml");
    assert!(w > 60. && h > 40., "the vector is enlarged: {w}x{h}");
    assert!(
        (w - room_w).abs() <= 1. || (h - room_h).abs() <= 1.,
        "the vector fills the frame along its limiting axis: {w}x{h} in {room_w}x{room_h}"
    );
    assert!(((w / h) - 1.5).abs() < 0.05, "the aspect is kept: {w}x{h}");
}

#[gpui::test]
fn a_small_png_keeps_its_size_in_the_live_column_frame(cx: &mut TestAppContext) {
    let ((w, h), _, scale) = drawn(cx, "svgfit-png", "logo.png", "image-png");
    for (side, want) in [(w, 60.), (h, 40.)] {
        let pixels = side * scale;
        assert!(
            pixels <= want + 1e-3 && pixels > want - 0.01,
            "a raster is never enlarged past its own pixels: {pixels} for {want} at {scale}"
        );
    }
}

#[gpui::test]
fn selection_preview_fitted_paints_thin_originals_at_both_scales(cx: &mut TestAppContext) {
    use flea::ui_logic_preview_core::pixels::decode_size;
    use gpui::px;

    let root = Root::new("thin-originals");
    let dir = root.0.to_string_lossy();
    for (w, h) in [(4096, 1), (1, 4096)] {
        let name = format!("{w}x{h}.png");
        image::RgbaImage::from_pixel(w, h, image::Rgba([255; 4]))
            .save(root.0.join(&name))
            .expect("write thin original");
        for scale in [1_f32, 2.] {
            let (shell, cx) = open(cx, &dir);
            cx.simulate_scale_factor_change(scale);
            super::test_shell::land(
                &shell,
                cx,
                &dir,
                vec![file(&name, "image-png", "Image", 0o100644)],
                1,
            );
            let lines = local(&shell, cx, &dir);
            meta(&shell, cx, &lines, &format!(r#","w":{w},"h":{h}"#));
            thumbed(&shell, cx, &lines, 0, "");
            settle(cx);

            let image = cx
                .debug_bounds("column-preview-image")
                .expect("the original is drawn");
            let room = cx
                .debug_bounds("column-preview-picture")
                .expect("the column frame is drawn");
            let minimum = px(scale.recip());
            assert_eq!(image.size.width.min(image.size.height), minimum);
            let overlap = image.intersect(&room).size;
            assert!(overlap.width >= minimum && overlap.height >= minimum);
            let (decoded_w, decoded_h) = decode_size(
                f64::from(image.size.width),
                f64::from(image.size.height),
                f64::from(scale),
                f64::from(w),
                f64::from(h),
                false,
            );
            assert_eq!(decoded_w.min(decoded_h), 1);
            assert!(decoded_w.max(decoded_h) > 1);

            let raster = shell.read_with(cx, |shell, cx| {
                shell
                    .selection_preview(0)
                    .expect("the Columns preview is mounted")
                    .read(cx)
                    .drawn
                    .as_ref()
                    .and_then(|frame| frame.image.clone())
                    .expect("the original was decoded")
            });
            assert!(cx.update(|window, _| window.has_image_atlas_entry(&raster)));
            cx.update(|window, _| window.remove_window());
        }
    }
}
