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
    outline: Option<(gpui::Hsla, f32)>,
) {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked_with_frame();
    let rect = bounds(cx, selector);
    let (scale, quads) = cx.update(|window, _| (window.scale_factor(), window.painted_quads()));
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
                && outline.is_none_or(|(ink, _)| q.border_color != ink)
        }),
        "{selector} unexpected field or button border"
    );
    if let Some((ink, width)) = outline {
        assert!(quads.iter().any(|q| {
            q.bounds == rect
                && q.border_color == ink
                && q.border_widths == gpui::Edges::all(gpui::ScaledPixels(width * scale))
        }));
    }
}

fn open(cx: &mut TestAppContext, path: &str) -> (gpui::Entity<Overlay>, VisualTestContext) {
    let (view, mut cx) = cx.add_window_view(|window, cx| {
        window.activate_window();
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
    view.update(&mut cx, |view, cx| view.copy_to(0, false, path, cx));
    cx.run_until_parked_with_frame();
    (view, cx)
}

#[gpui::test]
fn fix9_copy_to_geometry_follows_the_theme_ladder(cx: &mut TestAppContext) {
    let (view, mut cx) = open(cx, "/fx/v/work");
    for (base, width, button, title) in [
        (12., 473., 26., 14.),
        (14., 552., 30., 16.),
        (16., 630., 34., 18.),
    ] {
        cx.update(|window, cx| {
            window.set_rem_size(px(base));
            view.update(cx, |_, cx| cx.notify());
        });
        cx.run_until_parked_with_frame();
        let card = bounds(&mut cx, "op1-card");
        assert_eq!(card.size.width, px(width), "card width at {base}");
        assert_eq!(
            bounds(&mut cx, "op1-field").size.height,
            px(button),
            "field at {base}"
        );
        assert_eq!(
            bounds(&mut cx, "op1-button-0").size.height,
            px(button),
            "button at {base}"
        );
        let title_line = cx.update(|window, _| {
            px((title * 1.2_f32 * window.scale_factor()).ceil() / window.scale_factor())
        });
        assert_eq!(bounds(&mut cx, "op1-title").size.height, title_line);
        assert!((f32::from(card.center().y) - 350.).abs() <= 0.5);
    }
}

#[gpui::test]
fn fix9_copy_to_uses_accent_for_field_selection_and_default(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_global(Theme::from_text("background='#1c120d'\nforeground='#c6b395'\naccent='#d28a41'\ndark_background='#150d0a'")));
    let (view, mut cx) = open(cx, "/fx/v/work");
    let accent = Theme::from_text("accent='#d28a41'").accent;
    let quads = cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
        window.painted_quads()
    });
    let palette = view.read_with(&cx, |view, _| view.palette);
    assert_eq!(palette.accent, accent);
    assert_eq!(palette.accent_frame, accent);
    fill_is(
        &mut cx,
        "op1-field",
        palette.controls.field_focus,
        Some((palette.controls.focus, 2.)),
    );
    fill_is(
        &mut cx,
        "op1-button-1",
        palette.controls.primary_tint[0],
        None,
    );
    fill_is(&mut cx, "op1-selection", palette.controls.focus, None);
    assert!(
        quads
            .iter()
            .any(|q| q.background == gpui::Background::from(palette.controls.primary_tint[0])),
        "default wash"
    );
    view.update(&mut cx, |view, cx| {
        if let Some(super::model::Dialog::CopyTo { focus, .. }) = view.model.dialog.as_mut() {
            *focus = CopyFocus::Confirm;
        }
        cx.notify();
    });
    cx.run_until_parked();
    fill_is(&mut cx, "op1-button-1", palette.controls.focus, None);
    fill_is(&mut cx, "op1-field", palette.controls.field, None);
    cx.update(|_, cx| {
        cx.set_global(Theme::from_text("background='#eff1f5'\nforeground='#4c4f69'\naccent='#1e66f5'\ndark_background='#e6e9ef'"));
        view.update(cx, |view, cx| view.copy_to(0, false, "/fx/v/work", cx));
    });
    cx.run_until_parked_with_frame();
    let palette = view.read_with(&cx, |view, _| view.palette);
    fill_is(
        &mut cx,
        "op1-field",
        palette.controls.field_focus,
        Some((palette.controls.focus, 2.)),
    );
    fill_is(
        &mut cx,
        "op1-button-1",
        palette.controls.primary_tint[0],
        None,
    );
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
    let (view, mut cx) = open(cx, "");
    let palette = view.read_with(&cx, |view, _| view.palette);
    fill_is(
        &mut cx,
        "op1-field",
        palette.controls.field_focus,
        Some((palette.controls.focus, 2.)),
    );
    assert!(cx.debug_bounds("op1-selection").is_none());
    assert_eq!(bounds(&mut cx, "op1-caret").size.height, px(16.));
    let quads = cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
        window.painted_quads()
    });
    for fill in [palette.controls.primary_tint[0], palette.controls.focus] {
        assert!(!quads
            .iter()
            .any(|q| q.bounds.size.width.0 > crate::controls::EDGE * 2.
                && q.background == gpui::Background::from(fill)));
    }
}

#[gpui::test]
fn inactive_delete_hides_focus_and_restores_delete(cx: &mut TestAppContext) {
    use super::fix1_tests::{overlay, review};
    use super::model::Dialog;
    use flea::ui_logic_file_ops::{confirm::Source, trash};

    let (overlay, mut cx) = overlay(cx);
    overlay.update_in(&mut cx, |view, window, cx| {
        window.activate_window();
        view.confirm_delete(review("1"), trash::Scope::Items, Source::Menu(1), cx);
    });
    cx.run_until_parked();
    cx.platform_window()
        .simulate_frame_request(Default::default());
    cx.simulate_keystrokes("tab");
    let assert_delete = |cx: &mut gpui::VisualTestContext, focused| {
        overlay.read_with(cx, |view, _| {
            assert!(matches!(
                &view.model.dialog,
                Some(Dialog::Delete {
                    focus: trash::Button::Delete,
                    busy: false,
                    ..
                })
            ));
            assert!(view.model.outbox.is_empty());
        });
        let (scale, quads) = crate::presentation::frame_gate::capture(cx);
        let bounds = cx.debug_bounds("op1-button-1").unwrap().scale(scale);
        let palette = overlay.read_with(cx, |view, _| view.palette);
        let paint = crate::controls::button_paint(
            palette.controls,
            flea::ui_logic_file_ops::card::ButtonState {
                destructive: true,
                focused,
                ..Default::default()
            },
        );
        crate::presentation::frame_gate::assert_button(
            "Delete",
            &quads,
            bounds,
            scale,
            palette.radius,
            &paint,
        );
    };
    assert_delete(&mut cx, true);
    cx.deactivate_window();
    assert_delete(&mut cx, false);
    cx.update(|window, _| window.activate_window());
    assert_delete(&mut cx, true);
}

#[gpui::test]
fn inactive_operation_dialogs_restore_the_exact_stop(cx: &mut TestAppContext) {
    use super::{fix1_tests, model::Dialog};
    use crate::presentation::frame_gate;
    use flea::ui_logic_file_ops::{card::ButtonState, collide};

    let (overlay, mut cx) = fix1_tests::overlay(cx);
    cx.update(|window, _| window.activate_window());
    let paint_stop = |cx: &mut VisualTestContext, selector, primary, destructive| {
        let check = |cx: &mut VisualTestContext, focused| {
            let (scale, quads) = frame_gate::capture(cx);
            let rect = bounds(cx, selector).scale(scale);
            let palette = overlay.read_with(cx, |view, _| view.palette);
            if selector == "op1-field" {
                let (fill, ink, width) =
                    crate::controls::field_paint(palette.controls, focused, false);
                assert!(quads
                    .iter()
                    .any(|q| q.bounds == rect && q.background.as_solid() == Some(fill)));
                assert!(quads.iter().any(|q| q.bounds == rect
                    && q.border_color == ink
                    && q.border_widths == gpui::Edges::all(gpui::ScaledPixels(width * scale))));
            } else {
                let paint = crate::controls::button_paint(
                    palette.controls,
                    ButtonState {
                        primary,
                        destructive,
                        focused,
                        ..Default::default()
                    },
                );
                frame_gate::assert_button(selector, &quads, rect, scale, palette.radius, &paint);
            }
            rect
        };
        let active = check(cx, true);
        cx.deactivate_window();
        assert_eq!(check(cx, false), active);
        cx.update(|window, _| window.activate_window());
        assert_eq!(check(cx, true), active);
    };

    for new in [false, true] {
        overlay.update_in(&mut cx, |view, _, cx| {
            if new {
                view.new_file(1, "/fixture", cx);
            } else {
                view.copy_to(1, false, "/fixture", cx);
            }
        });
        frame_gate::capture(&mut cx);
        if new {
            cx.simulate_input("note.txt");
        }
        paint_stop(&mut cx, "op1-field", false, false);
        cx.simulate_keystrokes("tab");
        paint_stop(&mut cx, "op1-button-0", false, false);
        cx.simulate_keystrokes("tab");
        paint_stop(&mut cx, "op1-button-1", true, false);
        overlay.read_with(&cx, |view, _| {
            assert!(matches!(
                &view.model.dialog,
                Some(
                    Dialog::CopyTo {
                        focus: CopyFocus::Confirm,
                        ..
                    } | Dialog::NewFile {
                        focus: CopyFocus::Confirm,
                        ..
                    }
                )
            ));
        });
        cx.simulate_keystrokes("escape");
    }

    overlay.update_in(&mut cx, |view, _, cx| {
        let catalog = view.catalog.clone();
        assert!(view
            .model
            .ask(&catalog, &super::tests::request(), &[], false));
        assert!(view.line(fix1_tests::COLLIDED, cx));
    });
    paint_stop(&mut cx, "op1-button-3", true, false);
    cx.simulate_keystrokes("shift-tab");
    paint_stop(&mut cx, "op1-button-2", false, true);
    overlay.read_with(&cx, |view, _| {
        assert!(matches!(
            &view.model.dialog,
            Some(Dialog::Collide {
                focus: collide::Choice::Replace,
                ..
            })
        ));
    });
    cx.simulate_keystrokes("shift-tab shift-tab");
    paint_stop(&mut cx, "op1-button-0", false, false);
}
