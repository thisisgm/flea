fn gh505_assert_scale_two_zoom(
    cx: &mut TestAppContext,
    zoom_in: impl FnOnce(&mut VisualTestContext, gpui::Point<Pixels>),
) {
    use flea::ui_logic_preview_core::pixels::{bounded_raster, MAX_RASTER_EDGE, MAX_RASTER_PIXELS};
    let _watchdog = watchdog(300);
    cx.scheduler().allow_parking();
    cx.update(|cx| cx.set_reduce_motion(true));
    let root = root();
    std::fs::write(
        root.0.join("square.svg"),
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="820" height="820"><rect width="820" height="820" fill="navy"/></svg>"#,
    )
    .unwrap();
    let (shell, mut cx, mut requests) = opened_at(cx, &root.0);
    cx.simulate_resize(size(px(1600.), px(1000.)));
    cx.simulate_scale_factor_change(2.);
    land(
        &shell,
        &mut cx,
        &root.0.to_string_lossy(),
        vec![file("square.svg", "image-svg+xml")],
        1,
    );
    open_picture(&shell, &mut cx, &mut requests, 0, 820, 820);
    let look = look(&shell, &mut cx);
    let first = raster_other_than(&mut cx, &look, None);
    let card = cx.debug_bounds("pv1-card").expect("the square SVG card");
    assert_eq!(card.size, size(px(1312.), px(820.)));
    let initial = picture_rect(&mut cx);
    assert_eq!(initial.size, size(px(820.), px(820.)));
    assert_eq!(initial.origin - card.origin, gpui::point(px(246.), px(0.)));
    let at = card.origin + gpui::point(px(861.), px(615.));

    zoom_in(&mut cx, at);
    draw(&mut cx);
    let raster = raster_other_than(&mut cx, &look, Some(first.id.0));
    let rect = picture_rect(&mut cx);
    assert_eq!(rect.size, size(px(3280.), px(3280.)));
    let view = look.read_with(&cx, |look, _| {
        assert_eq!(look.observations.borrow().picture, Some(rect));
        look.scroll.view.expect("the zoomed view")
    });
    assert_eq!((view.content_w, view.content_h), (3280., 3280.));
    assert!(rect.contains(&at), "the pointer stays inside the picture");
    assert_eq!((at.x - rect.origin.x) / rect.size.width, 0.75);
    assert_eq!((at.y - rect.origin.y) / rect.size.height, 0.75);

    let (wanted_w, wanted_h) = physical(rect, 2.);
    assert!(wanted_w as u64 * wanted_h as u64 > MAX_RASTER_PIXELS);
    let cap = bounded_raster(wanted_w as u32, wanted_h as u32);
    let actual = raster.size(0);
    assert_eq!((actual.width.0 as u32, actual.height.0 as u32), cap);
    assert_eq!(u64::from(cap.0) * u64::from(cap.1), MAX_RASTER_PIXELS);
    assert!(cap.0.max(cap.1) <= MAX_RASTER_EDGE);
    close(&shell, &mut cx);
}

#[gpui::test]
fn gh505_pinch_anchors_above_the_raster_cap_at_scale_two(cx: &mut TestAppContext) {
    use gpui::TouchPhase::{Ended, Moved, Started};
    gh505_assert_scale_two_zoom(cx, |cx, at| {
        cx.simulate_event(gh505_pinch_event(at, Started, 0.));
        cx.simulate_event(gh505_pinch_event(at, Moved, 3.));
        cx.simulate_event(gh505_pinch_event(at, Ended, 0.));
    });
}

#[gpui::test]
fn gh505_ctrl_wheel_anchors_above_the_raster_cap_at_scale_two(cx: &mut TestAppContext) {
    gh505_assert_scale_two_zoom(cx, |cx, at| {
        cx.simulate_event(gh505_wheel_event(at, 7., true));
    });
}
