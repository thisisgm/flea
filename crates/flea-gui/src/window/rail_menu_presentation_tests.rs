//! A network place's own menu hides its plate without discarding the rail's input state.
use super::*;
use crate::{list, palette::Theme, window::u07_tests::read};
use gpui::{MouseButton, MouseDownEvent, MouseUpEvent};

fn grounds(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<gpui::Hsla> {
    let rect = shell.read_with(cx, |shell, cx| {
        let producer = shell.rail.as_ref().unwrap().places.read(cx);
        let index = producer.cursor().unwrap();
        producer.laid.borrow().row(index).unwrap().rect
    });
    // Rail grounds stop short of the divider hair; the 2 px quad is the cursor's accent edge.
    let hairline = list::Metrics::for_typeface(&list::Typeface::omarchy_default()).hairline;
    cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| {
                let bounds = quad.bounds;
                (bounds.origin.x.0 / scale - rect.x).abs() < 0.1
                    && (bounds.origin.y.0 / scale - rect.y).abs() < 0.1
                    && (bounds.size.height.0 / scale - rect.height).abs() < 0.1
                    && ((bounds.size.width.0 / scale - (rect.width - hairline)).abs() < 0.1
                        || (bounds.size.width.0 / scale - 2.).abs() < 0.1)
            })
            .filter_map(|quad| quad.background.as_solid())
            .collect()
    })
}

fn own_menu(cx: &mut TestAppContext, pointer: bool) {
    let theme = Theme::default();
    cx.update(|cx| cx.set_global(theme));
    let recorder = Rc::new(Recorder::default());
    let (shell, mut cx) = open(r#"{"keys":"default","places":{}}"#, recorder.clone(), cx);
    recorder.answer(recorder.listings()[0], SHARE_OUTPUT);
    frame(&mut cx);
    shell.update(&mut cx, |shell, cx| {
        let mut row = shell.network().unwrap().rows[0].clone();
        row.path = "/fixture/nas".into();
        row.editable = Some(true);
        shell.panes[shell.focus_side].as_mut().unwrap().path = row.path.clone();
        shell.network_publish(Some(vec![row]), cx);
    });
    frame(&mut cx);
    let producer = shell.read_with(&cx, |shell, _| shell.rail.as_ref().unwrap().places.clone());
    let index = producer.read_with(&cx, |producer, _| {
        producer
            .entries()
            .iter()
            .position(|entry| entry.group == Group::Network)
            .unwrap()
    });
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.rail_focus(true, cx);
        producer.update(cx, |producer, cx| {
            producer.set_cursor(index, cx);
        });
        window.activate_window();
        window.focus(&shell.dual_focus.rail, cx);
    });
    frame(&mut cx);
    let accent = theme.foreground.opacity(crate::controls::CURSOR);
    assert!(
        grounds(&shell, &mut cx).contains(&accent),
        "real rail cursor paints"
    );
    if pointer {
        let at = producer.read_with(&cx, |producer, _| {
            let rect = producer.laid.borrow().row(index).unwrap().rect;
            point(px(rect.x + 50.), px(rect.y + rect.height / 2.))
        });
        cx.simulate_mouse_move(at, None, Modifiers::none());
        cx.simulate_event(MouseDownEvent {
            position: at,
            button: MouseButton::Right,
            modifiers: Modifiers::none(),
            click_count: 1,
            first_mouse: false,
        });
        cx.simulate_event(MouseUpEvent {
            position: at,
            button: MouseButton::Right,
            modifiers: Modifiers::none(),
            click_count: 1,
        });
    } else {
        cx.simulate_keystrokes("m");
    }
    frame(&mut cx);
    assert_eq!(read(&shell, &mut cx, "contextMenuVisible", &[]), "true");
    assert_eq!(read(&shell, &mut cx, "contextMenuCursor", &[]), "0");
    assert!(read(&shell, &mut cx, "contextMenuEntries", &[]).starts_with("Open|"));
    let state = producer.read_with(&cx, |producer, _| {
        let model = producer.model.borrow();
        assert_eq!(model.cursor, Some(index));
        assert_eq!(model.lit, Some(index));
        assert!(model.focused, "menu input does not reroute the rail focus");
        (
            model.cursor,
            model.lit,
            model.pointer_focus,
            model.mark_focused,
        )
    });
    assert!(
        !grounds(&shell, &mut cx).contains(&accent),
        "NAS loses the strong cursor wash while its menu is open"
    );
    let entries = read(&shell, &mut cx, "contextMenuEntries", &[]);
    let rename = entries
        .split('|')
        .position(|label| label == "Rename")
        .unwrap();
    for _ in 0..entries.split('|').count() {
        if read(&shell, &mut cx, "contextMenuCursor", &[]) == rename.to_string() {
            break;
        }
        cx.simulate_keystrokes("down");
        frame(&mut cx);
    }
    assert_eq!(
        read(&shell, &mut cx, "contextMenuCursor", &[]),
        rename.to_string()
    );
    assert!(
        !grounds(&shell, &mut cx).contains(&accent),
        "moving the menu cursor keeps the quiet place style"
    );
    cx.simulate_keystrokes("escape");
    frame(&mut cx);
    assert_eq!(read(&shell, &mut cx, "contextMenuVisible", &[]), "false");
    producer.read_with(&cx, |producer, _| {
        let model = producer.model.borrow();
        assert_eq!(
            (
                model.cursor,
                model.lit,
                model.pointer_focus,
                model.mark_focused
            ),
            state
        );
        assert!(model.focused);
    });
    cx.update(|window, cx| {
        assert!(shell.read(cx).dual_focus.rail.contains_focused(window, cx));
    });
    let restored = grounds(&shell, &mut cx);
    assert!(
        restored.contains(&if pointer {
            theme.foreground.opacity(crate::controls::ROW_FOCUS)
        } else {
            accent
        }),
        "dismissal restores the existing row presentation"
    );
    assert_eq!(
        recorder.listings().len(),
        1,
        "no network operation is repeated"
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn f5_keyboard_network_menu_has_no_strong_plate_and_escape_restores_cursor(
    cx: &mut TestAppContext,
) {
    own_menu(cx, false);
}

#[gpui::test]
fn f5_pointer_network_menu_has_no_strong_plate_and_escape_restores_place(cx: &mut TestAppContext) {
    own_menu(cx, true);
}
