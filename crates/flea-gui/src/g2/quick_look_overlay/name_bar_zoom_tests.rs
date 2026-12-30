//! GPUI render tests for zoomed small and wide raster pictures under preview.nameBar (#523 B3).
use super::{Body, QuickLook, Subject};
use flea::{
    jsondoc,
    ui_logic_preview_core::{kinds::State, rect::Shape},
};
use gpui::{px, size, TestAppContext};
use std::sync::Arc;

#[gpui::test]
fn name_bar_zoomed_small_and_wide_rasters_stay_visible_below_bar(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (look, mut cx) =
        cx.add_window_view(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
    cx.simulate_resize(size(px(1280.), px(800.)));
    let on = jsondoc::parse(r#"{"preview":{"nameBar":true}}"#).unwrap();

    for (label, name, w, h) in [
        ("small 32x32", "icon.png", 32., 32.),
        ("wide 4000x100", "banner.png", 4000., 100.),
    ] {
        look.update(&mut cx, |ql, cx| {
            ql.manual_raster = true;
            ql.apply_preview_settings(&on, cx);
            ql.open(
                Subject {
                    name: name.into(),
                    hidden: false,
                    icon: "image-x-generic".into(),
                    mode: 0o100644,
                    state: State::Image,
                    shape: Shape {
                        kind: State::Image,
                        known: true,
                        w,
                        h,
                        orient: 1,
                    },
                    body: Body::Image {
                        path: format!("/name-bar-zoom-test/{name}").into(),
                        w,
                        h,
                    },
                },
                true,
                cx,
            );
        });
        cx.update(|window, _| window.refresh());
        cx.run_until_parked_with_frame();
        look.update(&mut cx, |ql, cx| {
            let image = crate::image_frame::still(image::RgbaImage::new(4, 4));
            let profile = super::backdrop::analyze(&image);
            ql.land_raster(Arc::new(image), profile, true, None, cx);
        });
        cx.update(|window, _| window.refresh());
        cx.run_until_parked_with_frame();

        let initial_card = cx.debug_bounds("pv1-card").expect("tight card draws");
        let initial_bar = cx.debug_bounds("pv1-bar").expect("name bar draws");
        let initial_pic = cx
            .debug_bounds("pv1-picture")
            .expect("fitted picture draws");
        assert!(
            initial_pic.top() >= initial_bar.bottom(),
            "{label} unzoomed picture sits cleanly below nameBar"
        );

        // Zoom in to 200% (four 25% steps).
        look.update(&mut cx, |ql, cx| {
            for _ in 0..4 {
                ql.action("zoomIn", cx);
            }
        });
        cx.update(|window, _| window.refresh());
        cx.run_until_parked_with_frame();

        let bar = cx.debug_bounds("pv1-bar").expect("zoomed name bar draws");
        let surface = cx
            .debug_bounds("pv1-surface")
            .expect("zoomed viewport draws");
        let caption = cx.debug_bounds("pv1-caption").expect("zoom strip draws");
        let picture = cx
            .debug_bounds("pv1-picture")
            .expect("zoomed picture draws");
        let scroll_view = look.read_with(&cx, |ql, _| ql.scroll.view.expect("scroll viewport"));

        assert_eq!(
            scroll_view.bounds, surface,
            "{label} scroll view matches painted viewport"
        );
        assert!(
            surface.size.height > px(200.),
            "{label} zoomed viewport has real room below nameBar: {surface:?}"
        );
        assert_eq!(
            surface.top(),
            bar.bottom(),
            "{label} viewport starts flush below nameBar"
        );
        assert_eq!(
            surface.bottom(),
            caption.top(),
            "{label} viewport ends flush above zoom strip"
        );
        assert!(
            picture.top() >= bar.bottom(),
            "{label} zoomed picture never slides under nameBar ({picture:?} vs {bar:?})"
        );
        assert!(
            picture.bottom() <= caption.top(),
            "{label} zoomed picture stays above zoom strip ({picture:?} vs {caption:?})"
        );
        assert!(
            picture.size.height >= initial_pic.size.height * 1.9,
            "{label} zoomed picture height scales visibly ({picture:?} vs {initial_pic:?})"
        );

        // Resetting zoom restores the exact tight card and fitted picture bounds.
        look.update(&mut cx, |ql, cx| {
            ql.action("zoomFit", cx);
        });
        cx.update(|window, _| window.refresh());
        cx.run_until_parked_with_frame();
        assert_eq!(cx.debug_bounds("pv1-card"), Some(initial_card));
        assert_eq!(cx.debug_bounds("pv1-picture"), Some(initial_pic));
    }

    cx.update(|window, _| window.remove_window());
}
