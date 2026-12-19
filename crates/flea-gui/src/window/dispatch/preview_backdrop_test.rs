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
fn quick_look_backdrop_cycles_times_out_and_clears_its_pill_on_subject_change(
    cx: &mut TestAppContext,
) {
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
    let second = raster_other_than(cx, &view, None);
    assert_eq!(mode(cx), Dark);
    backdrop_key(cx);
    assert_eq!(mode(cx), Checker);
    assert!(cx.debug_bounds("pv1-backdrop-pill").is_some());

    cx.simulate_keystrokes("down");
    draw(cx);
    wait(cx, "the Markdown card", |cx| {
        matches!(body(&shell, cx), Some(Body::Doc(_))).then_some(())
    });
    backdrop_key(cx);
    assert_eq!(mode(cx), Checker);
    assert!(cx.debug_bounds("pv1-backdrop-pill").is_none());

    cx.simulate_keystrokes("up");
    draw(cx);
    let meta = wait(cx, "the cached picture's meta ask", |_| {
        Some(sent(&mut requests, "meta")).filter(|asks| !asks.is_empty())
    });
    answer(&shell, cx, meta_reply(2, 800, 600, token(&meta[0])));
    assert_eq!(raster_other_than(cx, &view, None).id, second.id);
    assert_eq!(mode(cx), Checker);
    assert!(cx.debug_bounds("pv1-backdrop-pill").is_none());

    close(&shell, cx);
}

#[gpui::test]
fn quick_look_backdrop_refusal_leaves_the_next_picture_in_auto(cx: &mut TestAppContext) {
    let _watchdog = watchdog(300);
    cx.executor().allow_parking();
    let root = root();
    let (shell, cx, mut requests) = opened_at(cx, &root.0);
    std::fs::write(root.0.join("broken.png"), b"unreadable image").unwrap();
    png(&root.0.join("valid.png"), 120, 120);
    let listing = vec![
        file("broken.png", "image-png"),
        file("valid.png", "image-png"),
    ];
    land(&shell, cx, &root.0.to_string_lossy(), listing, 1);
    open_picture(&shell, cx, &mut requests, 0, 120, 120);
    let view = look(&shell, cx);
    let mode = |cx: &mut VisualTestContext| view.read_with(cx, |look, _| look.backdrop_mode());
    wait(cx, "the raster refusal", |cx| {
        view.read_with(cx, |look, _| look.svg_refused())
            .then_some(())
    });
    backdrop_key(cx);
    assert_eq!(mode(cx), BackdropMode::Auto);

    cx.simulate_keystrokes("down");
    draw(cx);
    let meta = wait(cx, "the valid picture's meta ask", |_| {
        Some(sent(&mut requests, "meta")).filter(|asks| !asks.is_empty())
    });
    answer(&shell, cx, meta_reply(1, 120, 120, token(&meta[0])));
    raster_other_than(cx, &view, None);
    assert_eq!(mode(cx), BackdropMode::Auto);
    assert!(cx.debug_bounds("pv1-backdrop-pill").is_none());
    close(&shell, cx);
}

#[gpui::test]
fn quick_look_backdrop_keeps_its_matte_during_normal_and_interrupted_closes(
    cx: &mut TestAppContext,
) {
    use flea::ui_logic_status_feedback::{CLOSE_MS, OPEN_MS};
    let _watchdog = watchdog(300);
    cx.executor().allow_parking();
    let root = root();
    let (shell, cx, mut requests) = opened_at(cx, &root.0);
    cx.update(|_, app| app.set_reduce_motion(false));
    png(&root.0.join("photo.png"), 120, 120);
    let listing = vec![file("photo.png", "image-png")];
    land(&shell, cx, &root.0.to_string_lossy(), listing, 1);

    for interrupt in [false, true] {
        open_picture(&shell, cx, &mut requests, 0, 120, 120);
        let view = look(&shell, cx);
        raster_other_than(cx, &view, None);
        cx.executor().advance_clock(Duration::from_millis(OPEN_MS));
        draw(cx);
        for _ in 0..3 {
            backdrop_key(cx);
        }
        assert!(cx.debug_bounds("pv1-backdrop-pill").is_some());

        cx.simulate_keystrokes("escape");
        draw(cx);
        cx.executor()
            .advance_clock(Duration::from_millis(CLOSE_MS / 2));
        draw(cx);
        view.read_with(cx, |look, _| {
            assert!(look.closing.is_some());
            assert_eq!(look.backdrop_mode(), BackdropMode::Dark);
            let opacity = look.motion.drawn().opacity;
            assert!(opacity > 0. && opacity < 1.);
        });
        assert!(cx.debug_bounds("pv1-backdrop").is_some());
        assert!(cx.debug_bounds("pv1-backdrop-pill").is_none());

        if interrupt {
            open_picture(&shell, cx, &mut requests, 0, 120, 120);
        }
        cx.executor().advance_clock(Duration::from_millis(CLOSE_MS));
        draw(cx);
        view.read_with(cx, |look, _| {
            assert!(look.closing.is_none());
            assert_eq!(look.backdrop_mode(), BackdropMode::Auto);
            assert_eq!(look.subject().is_some(), interrupt);
        });
        assert!(cx.debug_bounds("pv1-backdrop").is_none());
        assert!(cx.debug_bounds("pv1-backdrop-pill").is_none());
    }
    close(&shell, cx);
}
