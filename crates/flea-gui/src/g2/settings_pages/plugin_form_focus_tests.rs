use super::*;

#[gpui::test]
fn plugin_add_and_edit_tab_and_inactive_paint_keep_the_draft(cx: &mut TestAppContext) {
    use crate::g2::plugin_settings::{field_edit_tests::greeter, page::FormStop};
    use crate::g2::settings_pages::input::Host;
    use crate::presentation::frame_gate;

    use flea::ui_logic_file_ops::card::ButtonState;

    let wire = Rc::new(Recording::default());
    let (_, plugins, mut cx) = open_on(cx, wire.clone(), vec![greeter(true)]);
    cx.update(|window, _| window.activate_window());
    cx.simulate_keystrokes("enter");
    cx.simulate_input("https://example.invalid/plugin.git");
    for edit in [false, true] {
        if edit {
            walk_to(&mut cx, &plugins, "mtorvik.greeter");
            cx.simulate_keystrokes("enter");
            walk_to(&mut cx, &plugins, "mtorvik.greeter:greeting");
            cx.simulate_keystrokes("enter");
        }
        wire.0.borrow_mut().clear();
        let draft = plugins.read_with(&cx, |view, _| view.draft().unwrap().to_owned());
        for key in ["home shift-end", "end"] {
            cx.simulate_keystrokes(key);
            let selected = key != "end";
            for (step, expected) in [
                ("", FormStop::Field),
                ("tab", FormStop::Cancel),
                ("tab", FormStop::Action),
                ("tab", FormStop::Field),
                ("shift-tab", FormStop::Action),
                ("shift-tab", FormStop::Cancel),
                ("shift-tab", FormStop::Field),
            ] {
                if !step.is_empty() {
                    cx.simulate_keystrokes(step);
                }
                for active in [true, false, true] {
                    if active {
                        cx.update(|window, _| window.activate_window());
                    } else {
                        cx.deactivate_window();
                    }
                    let (scale, quads) = frame_gate::capture(&mut cx);
                    let field = cx.debug_bounds("plugins-card-field").unwrap().scale(scale);
                    let borders: Vec<_> =
                        frame_gate::button_borders(field, &quads, scale).collect();
                    assert!(borders.iter().any(|quad| quad.border_widths.top.0
                        == if active && expected == FormStop::Field {
                            2. * scale
                        } else {
                            scale
                        }));
                    plugins.read_with(&cx, |view, _| {
                        assert_eq!(view.page().form_stop, expected);
                        assert_eq!(view.draft(), Some(draft.as_str()));
                        let draw = view.editor().drawn.borrow();
                        let editing = active && expected == FormStop::Field;
                        assert_eq!(draw.selection.is_some(), editing && selected);
                        assert_eq!(draw.caret.is_some(), editing && !selected);
                    });
                    for (id, stop) in [
                        ("plugins-card-cancel", FormStop::Cancel),
                        ("plugins-card-action", FormStop::Action),
                    ] {
                        let bounds = cx.debug_bounds(id).unwrap().scale(scale);
                        let (colors, corner) =
                            plugins.read_with(&cx, |view, _| view.button_theme());
                        let paint = crate::controls::button_paint(
                            colors,
                            ButtonState {
                                primary: stop == FormStop::Action,
                                focused: active && expected == stop,
                                ..Default::default()
                            },
                        );
                        frame_gate::assert_button(id, &quads, bounds, scale, corner, &paint);
                    }
                }
            }
        }
        assert!(wire.0.borrow().is_empty());
        cx.simulate_keystrokes("tab enter");
        assert!(wire.0.borrow().is_empty());
    }
}

#[gpui::test]
fn compact_hit_floor_plugin_add_and_remove_cards(cx: &mut TestAppContext) {
    for body in [9, 10] {
        for remove in [false, true] {
            let (plugins, mut visual, wire) = if remove {
                remove_card(cx)
            } else {
                add_card_typed(cx)
            };
            visual.update(|window, cx| {
                let root = window.root::<SettingsView>().flatten().unwrap();
                root.update(cx, |view, cx| {
                    view.typeface = view.typeface.clone().at_base(body);
                    cx.notify();
                });
            });
            visual.run_until_parked_with_frame();
            let card = visual.debug_bounds("plugins-card").unwrap();
            let bounds = |visual: &mut gpui::VisualTestContext, id| {
                let rect = visual.debug_bounds(id).unwrap().intersect(&card);
                assert!(
                    rect.size.width >= px(24.) && rect.size.height >= px(24.),
                    "{body} {id} {rect:?}"
                );
                rect
            };
            let cancel = bounds(&mut visual, "plugins-card-cancel");
            let action = bounds(&mut visual, "plugins-card-action");
            assert_eq!(cancel.size.height, action.size.height);
            assert_eq!(cancel.top(), action.top());
            if !remove {
                let field = bounds(&mut visual, "plugins-card-field");
                visual.simulate_click(
                    point(field.center().x, field.bottom() - px(1.)),
                    gpui::Modifiers::none(),
                );
                assert!(wire.0.borrow().is_empty());
            }
            visual.simulate_click(
                point(action.center().x, action.bottom() - px(1.)),
                gpui::Modifiers::none(),
            );
            assert_eq!(wire.0.borrow().len(), 1);
            assert!(wire.0.borrow()[0].contains(if remove {
                r#""op":"remove""#
            } else {
                r#""op":"add""#
            }));
            visual.simulate_keystrokes("escape");
            assert!(plugins.read_with(&visual, |pane, _| matches!(
                pane.page().card(),
                crate::g2::plugin_settings::page::Card::None
            )));
        }
    }
}

#[gpui::test]
fn add_plugin_dialog_keeps_focus_on_its_editor(cx: &mut TestAppContext) {
    let (_settings, plugins, mut cx) = open(cx);
    cx.simulate_accessibility_activation();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    crate::g2::settings_pages::input_accessibility_tests::check_editor(&mut cx, true);
    cx.simulate_keystrokes("escape");
    cx.update(|window, cx| {
        assert!(plugins.read(cx).focus_handle().is_focused(window));
        assert!(matches!(
            plugins.read(cx).page().card(),
            crate::g2::plugin_settings::page::Card::None
        ));
    });
}
