use super::*;
use crate::{palette::Theme, window::glass};
use gpui::WindowBackgroundAppearance::{Opaque, Transparent};

#[test]
fn icon_variants_follow_the_painted_layers_and_reuse_identical_rows() {
    let theme = Theme::default();
    let hover = Some(theme.foreground.opacity(list::HOVER));
    let drop = Some(theme.accent.opacity(list::CURSOR_WASH));
    for plane in [
        theme.background,
        theme.background.opacity(0.94),
        theme.background.opacity(0.1),
    ] {
        let mut icons = RowIcons::new(plane, theme.surface);
        for (wash, overlay) in [(None, None), (hover, None), (hover, drop)] {
            for ink in [theme.muted_frame, theme.muted_frame.opacity(list::CUT_DIM)] {
                let icon = icons.on(ink, wash, overlay);
                for backdrop in BACKDROP_LIMITS {
                    let mut ground = if plane.a < 0.2 {
                        assert_eq!(icon.a, 1., "extreme glass keeps a solid glyph");
                        color(theme.background).quantized()
                    } else {
                        color(plane).over(backdrop).quantized()
                    };
                    for layer in [wash, overlay].into_iter().flatten() {
                        ground = color(layer).over(ground).quantized();
                    }
                    assert!(ratio(color(icon).over(ground).quantized(), ground) >= 3.);
                }
                assert_eq!(icon, icons.on(ink, wash, overlay));
            }
        }
    }
}

#[test]
fn icon_variants_past_cache_capacity_resolve_without_growing() {
    let theme = Theme::default();
    let mut icons = RowIcons::new(theme.background, theme.surface);
    for step in 0..80u8 {
        let ink = theme.muted_frame.opacity(0.5 + f32::from(step) * 0.005);
        let wash = Some(theme.foreground.opacity(0.05 + f32::from(step) * 0.01));
        let got = icons.on(ink, wash, None);
        let expected = icons.resolve(IconKey {
            ink,
            wash,
            overlay: None,
        });
        assert_eq!(got, expected);
    }
    assert_eq!(
        ROW_ICONS.with_borrow(|cache| cache.entries.iter().flatten().count()),
        64
    );
}

#[gpui::test]
fn selected_text_clears_the_painted_plate_and_search_hit_on_every_stock_theme(
    cx: &mut gpui::TestAppContext,
) {
    let stock = flea::jsondoc::parse(include_str!(
        "../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    let themes = stock.get("palettes").unwrap().as_object().unwrap();
    assert!(themes.len() >= 23);
    let mut window = cx.add_empty_window();
    window.update(|window, cx| {
        let mut below_before = 0;
        for (name, text) in themes {
            let text = text.as_str().unwrap();
            let theme = Theme::from_text(text);
            let plain = Selection::new(theme.foreground, theme.accent);
            let plate = color(plain.fill).over(color(theme.background)).quantized();
            if ratio(color(plain.ink), plate) < NAME_CONTRAST {
                below_before += 1;
            }
            let plain = plain.themed(&theme, theme.foreground);
            for (appearance, user) in [
                (Opaque, ""),
                (Transparent, ""),
                (Transparent, "[flea]\nbackground-alpha = 0.4\n"),
            ] {
                cx.set_global(Theme {
                    glass: glass::Inputs::resolve(text, "", user, false, true),
                    ..theme
                });
                glass::mount(window, appearance, cx);
                let selected = plain.for_window(theme.background, window, cx);
                let plane =
                    producers::color(producers::Producer::Listing, theme.background, window, cx);
                if !user.is_empty() {
                    assert!((plane.a - 0.4).abs() < 0.001);
                }
                assert_eq!(selected.ink.a, 1.);
                let ink = color(selected.ink).quantized();
                for (wash, edge) in [
                    (theme.accent.opacity(list::CURSOR_WASH), theme.accent_frame),
                    (
                        theme.foreground.opacity(list::GREY_CURSOR),
                        theme.accent_frame,
                    ),
                    (selected.fill, theme.accent_frame),
                    (selected.fill, theme.muted_frame),
                ] {
                    let (resolved, frame) = Selection::stroke(plane, wash, edge);
                    if wash == selected.fill {
                        assert_eq!(resolved, wash, "focus must preserve the selection plate");
                    }
                    for backdrop in BACKDROP_LIMITS {
                        let base = color(plane).over(backdrop).quantized();
                        let painted = color(resolved).over(base).quantized();
                        let contrast = ratio(color(frame).over(painted).quantized(), painted);
                        assert!(
                            contrast >= 3.,
                            "{name} {appearance:?} {user} focus {contrast}"
                        );
                    }
                }
                let [black, white] = BACKDROP_LIMITS;
                for backdrop in [black, black.mix(white, 0.75), white] {
                    let base = color(plane).over(backdrop);
                    let wash = color(selected.fill);
                    for ground in [wash.over(base), wash.over(base.quantized()).quantized()] {
                        for icon in [selected.icon, selected.cut_icon] {
                            let contrast = ratio(color(icon).over(ground).quantized(), ground);
                            assert!(
                                contrast >= 3.,
                                "{name} {appearance:?} {user} icon {contrast}"
                            );
                        }
                        let hit = color(selected.matched).over(ground);
                        for painted in [ground, hit, hit.quantized()] {
                            let contrast = ratio(ink, painted);
                            assert!(
                                contrast >= NAME_CONTRAST,
                                "{name} {appearance:?} {user} {ink:?} on {painted:?} = {contrast}"
                            );
                        }
                    }
                }
            }
        }
        assert!(
            below_before > 0,
            "the fixture must expose the original failure"
        );
    });
}

#[gpui::test]
fn high_contrast_selection_separates_the_plate_and_its_text(cx: &mut gpui::TestAppContext) {
    let stock = flea::jsondoc::parse(include_str!(
        "../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    let mut window = cx.add_empty_window();
    window.update(|window, cx| {
        for (name, text) in stock.get("palettes").unwrap().as_object().unwrap() {
            let text = text.as_str().unwrap();
            let theme = Theme {
                high_contrast: true,
                glass: glass::Inputs::resolve(text, "", "", false, true),
                ..Theme::from_text(text)
            };
            cx.set_global(theme);
            for appearance in [Opaque, Transparent] {
                glass::mount(window, appearance, cx);
                let plane =
                    producers::color(producers::Producer::Listing, theme.background, window, cx);
                let selected = Selection::new(theme.foreground, theme.accent)
                    .themed(&theme, theme.foreground)
                    .for_window(theme.background, window, cx);
                for backdrop in BACKDROP_LIMITS {
                    let base = color(plane).over(backdrop).quantized();
                    let plate = color(selected.fill).over(base).quantized();
                    let contrast = ratio(plate, base);
                    assert!(contrast >= 3., "{name} {appearance:?} plate {contrast}");
                    let hit = color(selected.matched).over(plate).quantized();
                    for ground in [plate, hit] {
                        let contrast = ratio(color(selected.ink).quantized(), ground);
                        assert!(
                            contrast >= NAME_CONTRAST,
                            "{name} {appearance:?} text {contrast}"
                        );
                    }
                }
            }
        }
    });
}

#[test]
fn repeated_paints_reuse_both_grounds_and_multiple_edges() {
    let theme = Theme::default();
    let (plane, surface, ink) = (
        theme.background.opacity(0.75),
        theme.surface,
        theme.foreground,
    );
    let paint = || {
        for ground in [plane, surface] {
            for wash in [ink.opacity(0.15), ink.opacity(0.25)] {
                RowIcons::new(ground, surface).on(ink, Some(wash), None);
                Selection::stroke(ground, wash, ink);
            }
        }
    };
    ROW_ICONS.with_borrow_mut(|cache| *cache = PaintCache::new());
    STROKE.with_borrow_mut(|cache| *cache = PaintCache::new());
    paint();
    let icon_next = ROW_ICONS.with_borrow(|cache| cache.next);
    let stroke_next = STROKE.with_borrow(|cache| cache.next);
    assert_eq!(icon_next, 4);
    assert_eq!(stroke_next, 4);
    paint();
    assert_eq!(ROW_ICONS.with_borrow(|cache| cache.next), icon_next);
    assert_eq!(STROKE.with_borrow(|cache| cache.next), stroke_next);
}
