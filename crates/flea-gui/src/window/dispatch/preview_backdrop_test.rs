fn backdrop_key(cx: &mut VisualTestContext) {
    // b binds only in the preview context, so binding_rows, which lists listing keys, cannot name it.
    cx.simulate_keystrokes("b");
    draw(cx);
}

#[gpui::test]
fn preview_backdrop_cycles_on_the_picture_rect_and_stays_across_pictures(cx: &mut TestAppContext) {
    let _watchdog = watchdog(300);
    cx.executor().allow_parking();
    let root = root();
    let (shell, cx, mut requests) = opened_at(cx, &root.0);
    let mut listing = image_listing(&root.0);
    std::fs::write(root.0.join("note.md"), "# Note\n").unwrap();
    listing.push(file("note.md", "text-markdown"));
    land(&shell, cx, &root.0.to_string_lossy(), listing, 1);
    open_picture(&shell, cx, &mut requests, 1, 400, 300);
    let look = look(&shell, cx);
    raster_other_than(cx, &look, None);
    let backdrop = |cx: &mut VisualTestContext| look.read_with(cx, |look, _| look.backdrop());
    assert_eq!(backdrop(cx), 0, "a picture opens on the theme");
    assert!(cx.debug_bounds("pv1-backdrop").is_none(), "the theme draws no checker");
    for want in [1, 2, 3, 0] {
        backdrop_key(cx);
        assert_eq!(backdrop(cx), want, "b steps theme, white, black, checker, theme");
        assert_eq!(read(&shell, cx, "previewOpen", &[]), "true", "b keeps the card open");
        if want == 3 {
            assert_eq!(
                cx.debug_bounds("pv1-backdrop"),
                Some(picture_rect(cx)),
                "the checker covers the picture's rect, not the card"
            );
        }
    }
    backdrop_key(cx);
    backdrop_key(cx);
    cx.simulate_keystrokes("down");
    draw(cx);
    let meta = wait(cx, "the next picture's meta ask", |_| {
        Some(sent(&mut requests, "meta")).filter(|a| !a.is_empty())
    });
    answer(&shell, cx, meta_reply(2, 800, 600, token(&meta[0])));
    assert!(matches!(body(&shell, cx), Some(Body::Image { .. })), "the next row is a picture");
    assert_eq!(backdrop(cx), 2, "the next picture keeps black");
    cx.simulate_keystrokes("down");
    draw(cx);
    wait(cx, "the Markdown card", |cx| matches!(body(&shell, cx), Some(Body::Doc(_))).then_some(()));
    backdrop_key(cx);
    assert_eq!(backdrop(cx), 2, "b leaves a document's card alone");
    close(&shell, cx);
}
