//! Driven focus cues and pointer bounds for the Save picker.
use super::*;

#[gpui::test]
fn picker_new_folder_activation_keeps_draft_and_masks_visible_focus(cx: &mut TestAppContext) {
    use crate::g2::file_ops::palette::CardPalette;
    use crate::presentation::frame_gate;
    use flea::ui_logic_file_ops::card::ButtonState;

    let mut f = seeded(cx);
    open_card(&mut f);
    f.cx.simulate_input("Invoices");
    f.cx.simulate_mouse_move(
        gpui::point(gpui::px(1.), gpui::px(1.)),
        None,
        Modifiers::none(),
    );
    for (step, stop) in [("", "field"), ("tab", "cancel"), ("tab", "create")] {
        if !step.is_empty() {
            f.cx.simulate_keystrokes(step);
        }
        for active in [true, false, true] {
            if active {
                f.cx.update(|window, _| window.activate_window());
            } else {
                f.cx.deactivate_window();
            }
            let picker = f.picker.clone();
            let (palette, retained) = f.cx.update(|window, cx| {
                let theme = cx
                    .try_global::<crate::palette::Theme>()
                    .copied()
                    .unwrap_or_default();
                let picker = picker.read(cx);
                let retained = match stop {
                    "field" => picker
                        .chrome
                        .folder
                        .as_ref()
                        .unwrap()
                        .read(cx)
                        .focus
                        .is_focused(window),
                    "cancel" => picker.chrome.folder_cancel.is_focused(window),
                    _ => picker.chrome.folder_create.is_focused(window),
                };
                let palette = CardPalette::from_theme(
                    &window.text_style(),
                    theme,
                    crate::compositor::corner(cx),
                );
                (palette, retained)
            });
            assert!(retained, "{stop}");
            assert_eq!(card_field(&mut f).unwrap().0, "Invoices");
            let (scale, quads) = frame_gate::capture(&mut f.cx);
            let field = f.cx.debug_bounds("pk1-folder-name").unwrap().scale(scale);
            let editing = stop == "field" && active;
            assert!(frame_gate::button_borders(field, &quads, scale).any(|q| q
                .border_widths
                .top
                .0
                == if editing { 2. * scale } else { scale }));
            assert_eq!(
                quads.iter().any(|q| {
                    q.bounds.size.width.0 == scale
                        && q.bounds.size.height.0 == 16. * scale
                        && field.intersect(&q.bounds) == q.bounds
                }),
                editing,
                "{stop} active={active} caret"
            );
            for (id, button_stop, primary) in [
                ("op1-button-0", "cancel", false),
                ("op1-button-1", "create", true),
            ] {
                let bounds = f.cx.debug_bounds(id).unwrap().scale(scale);
                let paint = crate::controls::button_paint(
                    palette.controls,
                    ButtonState {
                        primary,
                        focused: active && stop == button_stop,
                        ..Default::default()
                    },
                );
                frame_gate::assert_button(id, &quads, bounds, scale, palette.radius, &paint);
            }
        }
    }
    assert!(mkdirs(&f).is_empty());
    assert!(!f.read(|picker| picker.answered()));
}

#[gpui::test]
fn compact_save_picker_accepts_both_edge_rows(cx: &mut TestAppContext) {
    use gpui::{point, px, size};

    for oem in [12, 14] {
        for body in [9, 10, 12, 14] {
            for bottom in [false, true] {
                for id in [
                    "picker-cancel",
                    "picker-answer",
                    "picker-file-type",
                    "picker-new-folder",
                    "pk1-filename",
                ] {
                    let mut f = fixture(
                        cx,
                        r#"{"mode":"save","folder":"/d","name":"a.txt","filters":[{"label":"Text","globs":["*.txt"]}]}"#,
                        None,
                    );
                    f.cx.simulate_resize(size(px(1100.), px(700.)));
                    f.cx.update(|window, cx| {
                        let mut fonts =
                            crate::presentation::Fonts::from_sources("", "", "monospace".into());
                        fonts.base = oem;
                        cx.set_global(fonts);
                        cx.set_global(crate::list::Typeface::omarchy_default().at_base(body));
                        window.refresh();
                    });
                    f.listing
                        .say(Line::Reply(r#"{"t":"listed","n":0,"path":"/d"}"#.into()));
                    f.cx.run_until_parked_with_frame();
                    f.checks.say(Line::Reply(
                        r#"{"t":"picker","id":1,"op":"save","ok":true,"review":1,"path":"/d/a.txt","collision":false}"#.into(),
                    ));
                    f.cx.run_until_parked_with_frame();
                    if id == "pk1-filename" {
                        let picker = f.picker.clone();
                        f.cx.update(|window, cx| {
                            let cancel = picker.read(cx).chrome.cancel.clone();
                            window.focus(&cancel, cx);
                        });
                        assert!(cancel_focused(&mut f));
                        assert!(!save_focused(&mut f));
                    }
                    let band = f.cx.debug_bounds("picker-answers-band").unwrap();
                    let target = f.cx.debug_bounds(id).unwrap();
                    assert_eq!(target.intersect(&band), target, "{oem} {body} {id}");
                    assert!(
                        target.size.width >= px(24.) && target.size.height >= px(24.),
                        "{oem} {body} {id} {target:?}"
                    );
                    let y = if bottom {
                        target.bottom() - px(1.)
                    } else {
                        target.top()
                    };
                    f.cx.simulate_click(point(target.center().x, y), Modifiers::none());
                    f.cx.run_until_parked();
                    match id {
                        "picker-new-folder" => assert!(card_focused(&mut f)),
                        "picker-file-type" => {
                            assert!(f.read(|picker| picker.chrome.menu_view.is_some()))
                        }
                        "pk1-filename" => assert!(save_focused(&mut f)),
                        "picker-answer" => assert!(
                            f.read(|picker| picker.accept_state().submitting()),
                            "{oem} {body} {bottom} {id}: {:?}",
                            f.checks.sent()
                        ),
                        _ => assert!(
                            f.read(|picker| picker.answered()),
                            "{oem} {body} {bottom} {id}"
                        ),
                    }
                }
            }
        }
    }
}
