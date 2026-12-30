//! The shipped empty folder: a still spiral over EMPTY FOLDER, whole on its first frame and never scheduled again.
use super::hero::{EmptyHero, EmptyLook};
use super::hero_tests::{bounds, english, focus, frame, read, run};
use super::test_root::{fallback, root};
use flea::i18n::I18n;
use gpui::{px, size, Bounds, Pixels, TestAppContext, VisualTestContext, WindowHandle};

const PARTS: [&str; 2] = ["fb1-hero-mark", "fb1-hero-caption"];

/// A fresh profile's hero: no EmptyLook is set, so the shipped defaults decide.
fn shipped(
    cx: &mut TestAppContext,
    catalog: &I18n,
    base: f32,
    pane: [f32; 2],
    mirrored: bool,
) -> WindowHandle<EmptyHero> {
    let handle = cx.add_window(|window, cx| {
        window.set_layout_mirrored(mirrored);
        window.set_rem_size(px(base));
        EmptyHero::new(catalog, cx)
    });
    cx.platform()
        .window(handle.into())
        .unwrap()
        .simulate_resize(size(px(pane[0]), px(pane[1])));
    focus(cx, handle);
    handle
        .update(cx, |hero, _, cx| hero.show(true, cx))
        .unwrap();
    cx.run_until_parked_with_frame();
    handle
}

fn caption(cx: &mut TestAppContext, handle: WindowHandle<EmptyHero>) -> (String, Bounds<Pixels>) {
    let text = read(cx, handle, |hero| hero.painted.get("caption").unwrap());
    (text.text.to_string(), text.bounds)
}

/// The mark's quads in device pixels from its ink's corner, with that corner.
fn quads(cx: &mut TestAppContext, handle: WindowHandle<EmptyHero>) -> ([f32; 2], Vec<[f32; 4]>) {
    let slot = bounds(cx, handle, &PARTS)[0];
    handle
        .update(cx, |hero, window, _| {
            let ink = hero.painted_ink.unwrap().muted_frame;
            let slot = slot.scale(window.scale_factor());
            let quads: Vec<[f32; 4]> = window
                .painted_quads()
                .iter()
                .filter(|quad| quad.background == ink.into())
                .map(|quad| {
                    let bounds = quad.bounds;
                    assert!(bounds.is_contained_within(&slot), "ink left its slot");
                    let (at, size) = (bounds.origin, bounds.size);
                    [at.x.0, at.y.0, size.width.0, size.height.0]
                })
                .collect();
            let low = |axis: usize| quads.iter().map(|quad| quad[axis]).fold(f32::MAX, f32::min);
            let corner = [low(0), low(1)];
            let quads = quads
                .iter()
                .map(|[x, y, w, h]| [x - corner[0], y - corner[1], *w, *h])
                .collect();
            (corner, quads)
        })
        .unwrap()
}

#[gpui::test]
fn the_first_frame_is_whole_and_the_next_minute_is_silent(cx: &mut TestAppContext) {
    let handle = shipped(cx, &english(), 14., [908., 619.], false);
    assert_eq!(caption(cx, handle).0, "EMPTY FOLDER");
    let first = quads(cx, handle);
    let state = |hero: &EmptyHero| {
        (
            hero.counters.renders.get(),
            hero.counters.timers.get(),
            hero.omi.counters.requests.get(),
            hero.omi.counters.writes.get(),
            hero.rotation().beats(),
        )
    };
    let before = read(cx, handle, state);
    assert_eq!((before.1, before.2, before.3, before.4), (0, 0, 0, 0));
    assert_eq!(run(cx, handle, 60_000), 0, "a frame was requested");
    assert_eq!(read(cx, handle, state), before);
    assert!(read(cx, handle, |hero| hero.mark_settled()));
    assert_eq!(quads(cx, handle), first);
}

#[gpui::test]
fn the_still_mark_is_nine_whole_pixel_bands_at_every_scale(cx: &mut TestAppContext) {
    for (base, side) in [(12., 48.), (14., 60.), (20., 84.)] {
        let handle = shipped(cx, &english(), base, [901., 613.], false);
        for scale in [1., 1.25, 1.5, 1.75, 2.] {
            cx.platform()
                .window(handle.into())
                .unwrap()
                .simulate_scale_factor_change(scale);
            frame(cx, handle);
            let slot = bounds(cx, handle, &PARTS)[0];
            assert!((f32::from(slot.size.width) - side).abs() <= 1. / scale);
            let band = (side * scale / 12.).round();
            let (corner, quads) = quads(cx, handle);
            let whole = |value: &f32| (value - value.round()).abs() < 0.01;
            assert!(corner.iter().all(whole), "{base} at {scale}: {corner:?}");
            for quad in &quads {
                assert!(
                    quad.iter().all(|edge| whole(&(edge / band))),
                    "{base} at {scale}: {quad:?} is not whole {band} px bands"
                );
            }
            let area: f32 = quads.iter().map(|quad| quad[2] * quad[3]).sum();
            assert!((area / (band * band) - 49.).abs() < 0.01, "area {area}");
            let far = quads.iter().map(|q| q[0] + q[2]).fold(0., f32::max);
            assert!((far - 9. * band).abs() < 0.01, "nine bands across, {far}");
        }
    }
}

#[gpui::test]
fn a_mirrored_window_keeps_the_marks_hand(cx: &mut TestAppContext) {
    let plain = shipped(cx, &english(), 14., [908., 619.], false);
    let plain = quads(cx, plain).1;
    let mirrored = shipped(cx, &english(), 14., [908., 619.], true);
    assert_eq!(quads(cx, mirrored).1, plain);
}

#[gpui::test]
fn the_still_column_sits_a_little_above_centre(cx: &mut TestAppContext) {
    for (base, gap) in [(12., 6.), (14., 7.), (20., 10.)] {
        let handle = shipped(cx, &english(), base, [908., 619.], false);
        let parts = bounds(cx, handle, &PARTS);
        let (mark, words) = (parts[0], parts[1]);
        let above = f32::from(mark.top());
        let below = 619. - f32::from(words.bottom());
        assert!(
            (above / (above + below) - 0.47).abs() < 0.003,
            "{above} above and {below} below"
        );
        assert!((f32::from(words.top() - mark.bottom()) - gap).abs() <= 1.);
        assert!((f32::from(mark.center().x) - 454.).abs() <= 1.);
        assert!((f32::from(words.center().x) - 454.).abs() <= 1.);
    }
}

#[gpui::test]
fn a_narrow_or_short_pane_keeps_the_words_inside(cx: &mut TestAppContext) {
    let root = root();
    std::fs::create_dir_all(root.join("catalog/fil")).unwrap();
    std::fs::write(
        root.join("catalog/fil/flea.json"),
        r#"{"pane.empty.fixed":"WALANG LAMAN ANG FOLDER"}"#,
    )
    .unwrap();
    let long = fallback(&root, "fil");
    for base in [12., 14., 20.] {
        let handle = shipped(cx, &long, base, [220., 400.], false);
        let (_, words) = caption(cx, handle);
        assert!(
            words.left() >= px(11.) && words.right() <= px(209.),
            "{base}: {words:?} leaves the 12 px margins"
        );
        bounds(cx, handle, &PARTS);
    }
    let handle = shipped(cx, &english(), 14., [220., 400.], false);
    handle
        .update(cx, |hero, _, cx| hero.set_hint("Ctrl+N".into(), cx))
        .unwrap();
    frame(cx, handle);
    let drawn = |cx: &mut TestAppContext, part| {
        VisualTestContext::from_window(handle.into(), cx)
            .debug_bounds(part)
            .is_some()
    };
    for (tall, mark, hint) in [(400., true, true), (118., true, false), (60., false, false)] {
        cx.platform()
            .window(handle.into())
            .unwrap()
            .simulate_resize(size(px(220.), px(tall)));
        frame(cx, handle);
        assert_eq!(drawn(cx, "fb1-hero-mark"), mark, "mark at {tall}");
        assert_eq!(drawn(cx, "fb1-empty-key-hint"), hint, "hint at {tall}");
        let (text, words) = caption(cx, handle);
        assert_eq!(text, "EMPTY FOLDER");
        assert!(words.top() >= px(0.) && words.bottom() <= px(tall));
    }
}

#[gpui::test]
fn only_a_cased_language_raises_the_words(cx: &mut TestAppContext) {
    let root = root();
    for (code, stored, drawn) in [
        ("tr", "Dizin boş", "DİZİN BOŞ"),
        ("ja", "Flea は空", "Flea は空"),
    ] {
        std::fs::create_dir_all(root.join("catalog").join(code)).unwrap();
        std::fs::write(
            root.join("catalog").join(code).join("flea.json"),
            format!(r#"{{"pane.empty.fixed":"{stored}"}}"#),
        )
        .unwrap();
        let handle = shipped(cx, &fallback(&root, code), 14., [908., 619.], false);
        assert_eq!(caption(cx, handle).0, drawn, "{code}");
    }
}

#[gpui::test]
fn a_rotating_folder_alone_stops_waking_once_its_window_loses_focus(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(EmptyLook {
            omi: false,
            rotate: true,
        })
    });
    let handle = shipped(cx, &english(), 14., [908., 619.], false);
    assert!(read(cx, handle, |hero| hero.rotation().next_deadline()).is_some());
    VisualTestContext::from_window(handle.into(), cx).deactivate_window();
    frame(cx, handle);
    let timers = read(cx, handle, |hero| hero.counters.timers.get());
    assert_eq!(run(cx, handle, 60_000), 0);
    assert_eq!(read(cx, handle, |hero| hero.counters.timers.get()), timers);
}
