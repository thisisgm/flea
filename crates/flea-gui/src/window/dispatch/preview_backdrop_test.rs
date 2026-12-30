use crate::g2::quick_look_overlay::{look::Look, BackdropMode, ResolvedBackdrop};

fn backdrop_key(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("b");
    draw(cx);
}

#[gpui::test]
fn quick_look_backdrop_auto_adapts_without_a_pill(cx: &mut TestAppContext) {
    let _watchdog = watchdog(300);
    cx.scheduler().allow_parking();
    let root = root();
    let (shell, mut cx, mut requests) = opened_at(cx, &root.0);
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
    land(&shell, &mut cx, &root.0.to_string_lossy(), files, 1);
    for (index, (_, expected, color)) in pictures.into_iter().enumerate() {
        open_picture(&shell, &mut cx, &mut requests, index, 120, 120);
        let view = look(&shell, &mut cx);
        raster_other_than(&mut cx, &view, None);
        let mut theme = Look::of_text(
            &gpui::TextStyle::default(),
            crate::palette::Theme::default(),
        );
        theme.background = gpui::rgb(color).into();
        view.update(&mut cx, |look, cx| look.set_look(theme, cx));
        draw(&mut cx);
        view.read_with(&cx, |look, _| {
            assert_eq!(look.backdrop_mode(), BackdropMode::Auto);
            assert_eq!(look.resolved_backdrop_for_test(&theme), expected);
        });
        let backdrop = (expected != ResolvedBackdrop::Theme).then(|| picture_rect(&mut cx));
        assert_eq!(cx.debug_bounds("pv1-backdrop"), backdrop);
        assert!(cx.debug_bounds("pv1-backdrop-pill").is_none());
        cx.simulate_keystrokes("escape");
        draw(&mut cx);
    }
    close(&shell, &mut cx);
}

#[gpui::test]
fn quick_look_backdrop_cycles_times_out_and_clears_its_pill_on_subject_change(
    cx: &mut TestAppContext,
) {
    use BackdropMode::*;
    let _watchdog = watchdog(300);
    cx.scheduler().allow_parking();
    let root = root();
    let (shell, mut cx, mut requests) = opened_at(cx, &root.0);
    let mut listing = image_listing(&root.0);
    std::fs::write(root.0.join("note.md"), "# Note\n").unwrap();
    listing.push(file("note.md", "text-markdown"));
    land(&shell, &mut cx, &root.0.to_string_lossy(), listing, 1);
    open_picture(&shell, &mut cx, &mut requests, 1, 400, 300);
    let view = look(&shell, &mut cx);
    let image = raster_other_than(&mut cx, &view, None);
    let mode = |cx: &mut VisualTestContext| view.read_with(cx, |look, _| look.backdrop_mode());
    assert_eq!(mode(&mut cx), Auto);
    assert!(cx.debug_bounds("pv1-backdrop-pill").is_none());
    for expected in [Theme, Light, Dark, Checker, Auto] {
        backdrop_key(&mut cx);
        assert_eq!(mode(&mut cx), expected);
        assert_eq!(read(&shell, &mut cx, "previewOpen", &[]), "true");
        assert!(cx.debug_bounds("pv1-backdrop-pill").is_some());
        if expected == Checker {
            assert_eq!(cx.debug_bounds("pv1-backdrop"), Some(picture_rect(&mut cx)));
        }
    }

    cx.advance_clock(Duration::from_millis(1399));
    draw(&mut cx);
    assert!(cx.debug_bounds("pv1-backdrop-pill").is_some());
    backdrop_key(&mut cx);
    cx.advance_clock(Duration::from_millis(1));
    draw(&mut cx);
    assert!(cx.debug_bounds("pv1-backdrop-pill").is_some());
    cx.advance_clock(Duration::from_millis(1399));
    draw(&mut cx);
    assert!(cx.debug_bounds("pv1-backdrop-pill").is_none());

    backdrop_key(&mut cx);
    backdrop_key(&mut cx);
    backdrop_key(&mut cx);
    view.update(&mut cx, |look, cx| {
        look.action("zoomIn", cx);
        look.scroll.x += 10.;
        look.scroll.y += 20.;
    });
    draw(&mut cx);
    assert_eq!(cx.debug_bounds("pv1-backdrop"), Some(picture_rect(&mut cx)));
    let pill = cx.debug_bounds("pv1-backdrop-pill").unwrap();
    let caption = cx.debug_bounds("pv1-caption").unwrap();
    assert!((caption.top() - pill.bottom() - px(12.)).abs() < px(1.));
    raster_other_than(&mut cx, &view, Some(image.id.0));
    assert_eq!(cx.debug_bounds("pv1-backdrop"), Some(picture_rect(&mut cx)));

    backdrop_key(&mut cx);
    backdrop_key(&mut cx);
    backdrop_key(&mut cx);
    backdrop_key(&mut cx);
    assert_eq!(mode(&mut cx), Dark);
    cx.simulate_keystrokes("down");
    draw(&mut cx);
    let meta = wait(&mut cx, "the next picture's meta ask", |_| {
        Some(sent(&mut requests, "meta")).filter(|asks| !asks.is_empty())
    });
    answer(&shell, &mut cx, meta_reply(2, 800, 600, token(&meta[0])));
    let second = raster_other_than(&mut cx, &view, None);
    assert_eq!(mode(&mut cx), Dark);
    backdrop_key(&mut cx);
    assert_eq!(mode(&mut cx), Checker);
    assert!(cx.debug_bounds("pv1-backdrop-pill").is_some());

    cx.simulate_keystrokes("down");
    draw(&mut cx);
    wait(&mut cx, "the Markdown card", |cx| {
        matches!(body(&shell, cx), Some(Body::Doc(_))).then_some(())
    });
    backdrop_key(&mut cx);
    assert_eq!(mode(&mut cx), Checker);
    assert!(cx.debug_bounds("pv1-backdrop-pill").is_none());

    cx.simulate_keystrokes("up");
    draw(&mut cx);
    let meta = wait(&mut cx, "the cached picture's meta ask", |_| {
        Some(sent(&mut requests, "meta")).filter(|asks| !asks.is_empty())
    });
    answer(&shell, &mut cx, meta_reply(2, 800, 600, token(&meta[0])));
    assert_eq!(raster_other_than(&mut cx, &view, None).id, second.id);
    assert_eq!(mode(&mut cx), Checker);
    assert!(cx.debug_bounds("pv1-backdrop-pill").is_none());

    close(&shell, &mut cx);
}

#[gpui::test]
fn quick_look_backdrop_refusal_leaves_the_next_picture_in_auto(cx: &mut TestAppContext) {
    let _watchdog = watchdog(300);
    cx.scheduler().allow_parking();
    let root = root();
    let (shell, mut cx, mut requests) = opened_at(cx, &root.0);
    std::fs::write(root.0.join("broken.png"), b"unreadable image").unwrap();
    png(&root.0.join("valid.png"), 120, 120);
    let listing = vec![
        file("broken.png", "image-png"),
        file("valid.png", "image-png"),
    ];
    land(&shell, &mut cx, &root.0.to_string_lossy(), listing, 1);
    open_picture(&shell, &mut cx, &mut requests, 0, 120, 120);
    let view = look(&shell, &mut cx);
    let mode = |cx: &mut VisualTestContext| view.read_with(cx, |look, _| look.backdrop_mode());
    wait(&mut cx, "the raster refusal", |cx| {
        view.read_with(cx, |look, _| look.svg_refused())
            .then_some(())
    });
    backdrop_key(&mut cx);
    assert_eq!(mode(&mut cx), BackdropMode::Auto);

    cx.simulate_keystrokes("down");
    draw(&mut cx);
    let meta = wait(&mut cx, "the valid picture's meta ask", |_| {
        Some(sent(&mut requests, "meta")).filter(|asks| !asks.is_empty())
    });
    answer(&shell, &mut cx, meta_reply(1, 120, 120, token(&meta[0])));
    raster_other_than(&mut cx, &view, None);
    assert_eq!(mode(&mut cx), BackdropMode::Auto);
    assert!(cx.debug_bounds("pv1-backdrop-pill").is_none());
    close(&shell, &mut cx);
}

#[gpui::test]
fn quick_look_backdrop_clears_on_close_and_stays_clear_on_reopen(cx: &mut TestAppContext) {
    let _watchdog = watchdog(300);
    cx.scheduler().allow_parking();
    let root = root();
    let (shell, mut cx, mut requests) = opened_at(cx, &root.0);
    cx.update(|_, app| app.set_reduce_motion(false));
    png(&root.0.join("photo.png"), 120, 120);
    let listing = vec![file("photo.png", "image-png")];
    land(&shell, &mut cx, &root.0.to_string_lossy(), listing, 1);

    for interrupt in [false, true] {
        open_picture(&shell, &mut cx, &mut requests, 0, 120, 120);
        let view = look(&shell, &mut cx);
        raster_other_than(&mut cx, &view, None);
        draw(&mut cx);
        for _ in 0..3 {
            backdrop_key(&mut cx);
        }
        assert!(cx.debug_bounds("pv1-backdrop-pill").is_some());

        cx.simulate_keystrokes("escape");
        draw(&mut cx);
        assert!(cx.debug_bounds("pv1-backdrop").is_none());
        assert!(cx.debug_bounds("pv1-backdrop-pill").is_none());
        view.read_with(&cx, |look, _| {
            assert!(!look.motion.drawn().visible);
            assert_eq!(look.backdrop_mode(), BackdropMode::Auto);
        });
        if interrupt {
            open_picture(&shell, &mut cx, &mut requests, 0, 120, 120);
        }
        draw(&mut cx);
        view.read_with(&cx, |look, _| {
            assert_eq!(look.backdrop_mode(), BackdropMode::Auto);
            assert_eq!(look.subject().is_some(), interrupt);
        });
        assert!(cx.debug_bounds("pv1-backdrop").is_none());
        assert!(cx.debug_bounds("pv1-backdrop-pill").is_none());
    }
    close(&shell, &mut cx);
}
