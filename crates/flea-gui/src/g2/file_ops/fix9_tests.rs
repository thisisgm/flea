//! Owned Copy To geometry and focus colours, measured from the rendered card.
use super::{host::Overlay, model::CopyFocus, palette::CardPalette};
use crate::{list::Palette, palette::Theme};
use gpui::{px, size, Bounds, Pixels, TestAppContext, VisualTestContext};
use std::sync::Arc;

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector).expect(selector)
}

fn fill_is(
    cx: &mut VisualTestContext,
    selector: &'static str,
    ink: gpui::Hsla,
    outline: Option<gpui::Hsla>,
) {
    let rect = bounds(cx, selector);
    let (scale, quads) = cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        (window.scale_factor(), window.painted_quads())
    });
    let rect = rect.scale(scale);
    let borders = cx.read(|cx| {
        let theme = cx.global::<Theme>();
        [theme.background, theme.surface].map(|base| {
            let colors = crate::controls::Colors::for_theme(*theme, base, theme.foreground);
            colors.field_border(selector == "op1-field" && ink == colors.field_focus)
        })
    });
    assert!(
        quads
            .iter()
            .any(|q| { q.background.as_solid() == Some(ink) && q.bounds == rect }),
        "{selector} must paint its ground in {ink:?}"
    );
    assert!(
        !quads.iter().any(|q| {
            q.bounds == rect
                && q.border_color.a > 0.
                && q.border_widths.left.0 > 0.
                && !borders.contains(&q.border_color)
                && Some(q.border_color) != outline
        }),
        "{selector} unexpected field or button border"
    );
    if let Some(ink) = outline {
        assert!(quads.iter().any(|q| {
            q.bounds == rect
                && q.border_color == ink
                && q.border_widths.left.0 == crate::controls::EDGE * scale
                && q.border_widths.left == q.border_widths.right
        }));
    }
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    path: &str,
) -> (gpui::Entity<Overlay>, &'a mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        window.set_rem_size(px(14.));
        let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
        let palette = CardPalette::from_list(&Palette::inherited(&window.text_style(), theme), 8.);
        Overlay::new(
            Arc::new(crate::test_catalogs::english()),
            palette,
            "default",
        )
    });
    cx.simulate_resize(size(px(1100.), px(700.)));
    view.update(cx, |view, cx| view.copy_to(0, false, path, cx));
    cx.run_until_parked();
    (view, cx)
}

#[gpui::test]
fn fix9_copy_to_geometry_follows_the_theme_ladder(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "/fx/v/work");
    for (base, width, button, title) in [
        (12., 473., 26., 14.),
        (14., 552., 30., 16.),
        (16., 630., 35., 18.),
    ] {
        cx.update(|window, cx| {
            window.set_rem_size(px(base));
            view.update(cx, |_, cx| cx.notify());
        });
        cx.run_until_parked();
        let card = bounds(cx, "op1-card");
        assert_eq!(card.size.width, px(width), "card width at {base}");
        assert_eq!(
            bounds(cx, "op1-field").size.height,
            px(button),
            "field at {base}"
        );
        assert_eq!(
            bounds(cx, "op1-button-0").size.height,
            px(button),
            "button at {base}"
        );
        let title_line = cx.update(|window, _| {
            px((title * 1.2_f32 * window.scale_factor()).ceil() / window.scale_factor())
        });
        assert_eq!(bounds(cx, "op1-title").size.height, title_line);
        assert!((f32::from(card.center().y) - 350.).abs() <= 0.5);
    }
}

#[gpui::test]
fn fix9_copy_to_uses_accent_for_field_selection_and_default(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_global(Theme::from_text("background='#1c120d'\nforeground='#c6b395'\naccent='#d28a41'\ndark_background='#150d0a'")));
    let (view, cx) = open(cx, "/fx/v/work");
    let accent = Theme::from_text("accent='#d28a41'").accent;
    let quads = cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        window.painted_quads()
    });
    let palette = view.read_with(cx, |view, _| view.palette);
    assert_eq!(palette.accent, accent);
    assert_eq!(palette.accent_frame, accent);
    fill_is(cx, "op1-field", palette.controls.field_focus, None);
    fill_is(cx, "op1-button-1", palette.controls.primary[0], None);
    fill_is(cx, "op1-selection", palette.controls.focus, None);
    assert!(
        quads
            .iter()
            .any(|q| q.background == gpui::Background::from(palette.controls.primary[0])),
        "default wash"
    );
    view.update(cx, |view, cx| {
        if let Some(super::model::Dialog::CopyTo { focus, .. }) = view.model.dialog.as_mut() {
            *focus = CopyFocus::Confirm;
        }
        cx.notify();
    });
    cx.run_until_parked();
    fill_is(
        cx,
        "op1-button-1",
        palette.controls.focus,
        Some(palette.controls.on_accent),
    );
    fill_is(cx, "op1-field", palette.controls.field, None);
    cx.update(|_, cx| {
        cx.set_global(Theme::from_text("background='#eff1f5'\nforeground='#4c4f69'\naccent='#1e66f5'\ndark_background='#e6e9ef'"));
        view.update(cx, |view, cx| view.copy_to(0, false, "/fx/v/work", cx));
    });
    cx.run_until_parked();
    let palette = view.read_with(cx, |view, _| view.palette);
    fill_is(cx, "op1-field", palette.controls.field_focus, None);
    fill_is(cx, "op1-button-1", palette.controls.primary[0], None);
}

#[gpui::test]
fn fix9_empty_copy_to_keeps_the_focused_field_without_selection_or_default_wash(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        cx.set_global(Theme::from_text(
            "background='#1c120d'\nforeground='#c6b395'\naccent='#d28a41'",
        ))
    });
    let (view, cx) = open(cx, "");
    let palette = view.read_with(cx, |view, _| view.palette);
    fill_is(cx, "op1-field", palette.controls.field_focus, None);
    assert!(cx.debug_bounds("op1-selection").is_none());
    assert_eq!(bounds(cx, "op1-caret").size.height, px(16.));
    let quads = cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        window.painted_quads()
    });
    for fill in [palette.controls.primary[0], palette.controls.focus] {
        assert!(!quads
            .iter()
            .any(|q| q.bounds.size.width.0 > crate::controls::EDGE * 2.
                && q.background == gpui::Background::from(fill)));
    }
}
