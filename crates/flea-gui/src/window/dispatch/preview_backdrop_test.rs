use crate::g2::quick_look_overlay::{look::Look, BackdropMode, ResolvedBackdrop};

fn backdrop_key(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("b");
    draw(cx);
}

#[gpui::test]
fn quick_look_backdrop_auto_adapts_without_a_pill(cx: &mut TestAppContext) {
    let _watchdog = watchdog(300);
    cx.executor().allow_parking();
    let root = root();
    let (shell, cx, mut requests) = opened_at(cx, &root.0);
    let pictures = [
        ("opaque.png", ResolvedBackdrop::Theme, 0x121212),
        ("black.png", ResolvedBackdrop::Light, 0x121212),
        ("white.png", ResolvedBackdrop::Dark, 0xfafafa),
        ("mixed.png", ResolvedBackdrop::Checker, 0x121212),
    ];
    let mut files = Vec::new();
    for (index, (name, _, _)) in pictures.iter().enumerate() {
        let image = image::RgbaImage::from_fn(120, 120, |x, y| {
            let ink = if index == 2 || index == 3 && x >= 60 {
                255
            } else {
                0
            };
            let alpha = if index == 0 || (22..98).contains(&x) && (22..98).contains(&y) {
                255
            } else {
                0
            };
            image::Rgba([ink, ink, ink, alpha])
        });
        image.save(root.0.join(name)).unwrap();
        files.push(file(name, "image-png"));
    }
    land(&shell, cx, &root.0.to_string_lossy(), files, 1);
    for (index, (_, expected, color)) in pictures.into_iter().enumerate() {
        open_picture(&shell, cx, &mut requests, index, 120, 120);
        let view = look(&shell, cx);
        raster_other_than(cx, &view, None);
        let mut theme = Look::of_text(
            &gpui::TextStyle::default(),
            crate::palette::Theme::default(),
        );
        theme.background = gpui::rgb(color).into();
        view.update(cx, |look, cx| look.set_look(theme, cx));
        draw(cx);
        view.read_with(cx, |look, _| {
            assert_eq!(look.backdrop_mode(), BackdropMode::Auto);
            assert_eq!(look.resolved_backdrop_for_test(&theme), expected);
        });
        let backdrop = (expected != ResolvedBackdrop::Theme).then(|| picture_rect(cx));
        assert_eq!(cx.debug_bounds("pv1-backdrop"), backdrop);
        assert!(cx.debug_bounds("pv1-backdrop-pill").is_none());
        cx.simulate_keystrokes("escape");
        draw(cx);
    }
    close(&shell, cx);
}

#[gpui::test]
fn quick_look_backdrop_cycles_times_out_and_resets_on_close(cx: &mut TestAppContext) {
    use BackdropMode::*;
    let _watchdog = watchdog(300);
    cx.executor().allow_parking();
    let root = root();
    let (shell, cx, mut requests) = opened_at(cx, &root.0);
    let mut listing = image_listing(&root.0);
    std::fs::write(root.0.join("note.md"), "# Note\n").unwrap();
    listing.push(file("note.md", "text-markdown"));
    land(&shell, cx, &root.0.to_string_lossy(), listing, 1);
    open_picture(&shell, cx, &mut requests, 1, 400, 300);
    let view = look(&shell, cx);
    let image = raster_other_than(cx, &view, None);
    let mode = |cx: &mut VisualTestContext| view.read_with(cx, |look, _| look.backdrop_mode());
    assert_eq!(mode(cx), Auto);
    assert!(cx.debug_bounds("pv1-backdrop-pill").is_none());
    for expected in [Theme, Light, Dark, Checker, Auto] {
        backdrop_key(cx);
        assert_eq!(mode(cx), expected);
        assert_eq!(read(&shell, cx, "previewOpen", &[]), "true");
        assert!(cx.debug_bounds("pv1-backdrop-pill").is_some());
        if expected == Checker {
            assert_eq!(cx.debug_bounds("pv1-backdrop"), Some(picture_rect(cx)));
        }
    }

    cx.executor().advance_clock(Duration::from_millis(1399));
    draw(cx);
    assert!(cx.debug_bounds("pv1-backdrop-pill").is_some());
    backdrop_key(cx);
    cx.executor().advance_clock(Duration::from_millis(1));
    draw(cx);
    assert!(cx.debug_bounds("pv1-backdrop-pill").is_some());
    cx.executor().advance_clock(Duration::from_millis(1399));
    draw(cx);
    assert!(cx.debug_bounds("pv1-backdrop-pill").is_none());

    backdrop_key(cx);
    backdrop_key(cx);
    backdrop_key(cx);
    view.update(cx, |look, cx| {
        look.action("zoomIn", cx);
        look.scroll.x += 10.;
        look.scroll.y += 20.;
    });
    draw(cx);
    assert_eq!(cx.debug_bounds("pv1-backdrop"), Some(picture_rect(cx)));
    let pill = cx.debug_bounds("pv1-backdrop-pill").unwrap();
    let caption = cx.debug_bounds("pv1-caption").unwrap();
    assert!((caption.top() - pill.bottom() - px(12.)).abs() < px(1.));
    raster_other_than(cx, &view, Some(image.id.0));
    assert_eq!(cx.debug_bounds("pv1-backdrop"), Some(picture_rect(cx)));

    backdrop_key(cx);
    backdrop_key(cx);
    backdrop_key(cx);
    backdrop_key(cx);
    assert_eq!(mode(cx), Dark);
    cx.simulate_keystrokes("down");
    draw(cx);
    let meta = wait(cx, "the next picture's meta ask", |_| {
        Some(sent(&mut requests, "meta")).filter(|asks| !asks.is_empty())
    });
    answer(&shell, cx, meta_reply(2, 800, 600, token(&meta[0])));
    raster_other_than(cx, &view, None);
    assert_eq!(mode(cx), Dark);

    cx.simulate_keystrokes("down");
    draw(cx);
    wait(cx, "the Markdown card", |cx| {
        matches!(body(&shell, cx), Some(Body::Doc(_))).then_some(())
    });
    backdrop_key(cx);
    assert_eq!(mode(cx), Dark);
    assert!(cx.debug_bounds("pv1-backdrop-pill").is_none());
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert_eq!(mode(cx), Auto);
    open_picture(&shell, cx, &mut requests, 1, 400, 300);
    assert_eq!(mode(cx), Auto);
    assert!(cx.debug_bounds("pv1-backdrop-pill").is_none());
    close(&shell, cx);
}
