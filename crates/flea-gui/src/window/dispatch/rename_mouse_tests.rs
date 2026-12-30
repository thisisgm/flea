//! Pointer selection must edit only the dragged part of an inline filename.
#[path = "rename_mouse_more_tests.rs"]
mod more;
use super::{close, draw, editing, ready, ready_root, receive, sent};
use crate::{backend::Event as BackendEvent, state::Shell, window::startup::View};
use gpui::{Entity, EntityInputHandler, Modifiers, MouseButton, TestAppContext, VisualTestContext};
use std::time::Duration;

/// Finds two byte offsets through the field's shaped UTF-16 platform geometry.
fn points(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    from: usize,
    to: usize,
) -> (gpui::Point<gpui::Pixels>, gpui::Point<gpui::Pixels>) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let edit = shell.rename.edit.as_ref().unwrap();
            let frame = edit.line.frame.unwrap();
            let (from, to) = (
                edit.entry.offset_to_utf16(from),
                edit.entry.offset_to_utf16(to),
            );
            let mut at = |offset| {
                shell
                    .bounds_for_range(offset..offset, frame, window, cx)
                    .unwrap()
                    .center()
            };
            (at(from), at(to))
        })
    })
}

/// Delivers a complete selection gesture and verifies mouse-up releases its anchor.
fn drag(shell: &Entity<Shell>, cx: &mut VisualTestContext, from: usize, to: usize) {
    let (start, end) = points(shell, cx, from, to);
    cx.simulate_mouse_move(start, None, Modifiers::default());
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    draw(cx);
    cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::default());
    draw(cx);
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    draw(cx);
    let selected = editing(shell, cx).unwrap().2;
    // A later gesture must not inherit the field's old selection anchor.
    cx.simulate_mouse_move(start, Some(MouseButton::Left), Modifiers::default());
    draw(cx);
    assert_eq!(editing(shell, cx).unwrap().2, selected);
}

#[gpui::test]
fn rename_field_paints_only_the_selected_range(cx: &mut TestAppContext) {
    let (shell, mut cx, _) = ready(cx, "default");
    cx.simulate_keystrokes("f2");
    draw(&mut cx);
    for range in [0..5, 1..4, 3..7] {
        if range.start != 0 {
            drag(&shell, &mut cx, range.start, range.end);
        }
        let (start, end) = points(&shell, &mut cx, range.start, range.end);
        cx.update(|window, cx| {
            let edit = shell.read(cx).rename.edit.as_ref().unwrap();
            assert_eq!(edit.entry.selected, range);
            let frame = edit.line.frame.unwrap();
            let theme = cx
                .try_global::<crate::palette::Theme>()
                .copied()
                .unwrap_or_default();
            let colors = crate::list::Palette::inherited(&window.text_style(), theme).controls;
            let scale = window.scale_factor();
            let selected = window
                .painted_quads()
                .into_iter()
                .filter(|quad| {
                    quad.background == gpui::Background::from(colors.focus)
                        && (quad.bounds.top().0 / scale - f32::from(frame.top()) - 1.).abs() < 0.6
                        && quad.bounds.size.width.0 / scale > crate::controls::EDGE
                })
                .map(|quad| (quad.bounds.left().0 / scale, quad.bounds.right().0 / scale))
                .collect::<Vec<_>>();
            assert_eq!(selected.len(), 1, "{range:?}: {selected:?}");
            assert!((selected[0].0 - f32::from(start.x)).abs() <= 1.);
            assert!((selected[0].1 - f32::from(end.x)).abs() <= 1.);
        });
    }
    close(&shell, &mut cx);
}

/// Backspace removes only the dragged range without submitting a rename.
#[gpui::test]
fn dragging_in_the_rename_field_selects_only_that_text(cx: &mut TestAppContext) {
    let (shell, mut cx, mut lines) = ready(cx, "default");
    cx.simulate_keystrokes("f2");
    draw(&mut cx);
    drag(&shell, &mut cx, 1, 4);
    assert_eq!(editing(&shell, &mut cx).unwrap().2, "ote");
    cx.simulate_keystrokes("backspace");
    assert_eq!(editing(&shell, &mut cx).unwrap().1, "ns.txt");
    assert!(
        sent(&mut lines).is_empty(),
        "selecting text must not rename the file"
    );
    close(&shell, &mut cx);
}

/// Each listing layout keeps the same selection anchor in either drag direction.
#[gpui::test]
fn rename_mouse_selection_works_in_both_directions_in_every_view(cx: &mut TestAppContext) {
    for view in [View::List, View::Columns, View::Grid, View::Dual] {
        for (from, to) in [(1, 4), (4, 1)] {
            let (shell, mut cx, _) = ready(cx, "default");
            cx.update(|window, cx| shell.update(cx, |shell, cx| shell.set_view(view, window, cx)));
            for _ in 0..4 {
                cx.advance_clock(Duration::from_millis(400));
                draw(&mut cx);
            }
            cx.simulate_keystrokes("f2");
            draw(&mut cx);
            drag(&shell, &mut cx, from, to);
            assert_eq!(
                editing(&shell, &mut cx).unwrap().2,
                "ote",
                "{view:?}, {from} → {to}"
            );
            cx.simulate_keystrokes("backspace");
            assert_eq!(editing(&shell, &mut cx).unwrap().1, "ns.txt");
            close(&shell, &mut cx);
        }
    }
}

/// Pointer offsets preserve UTF-8 filenames when the selected word is replaced.
#[gpui::test]
fn rename_mouse_selection_preserves_unicode_and_replaces_the_selected_word(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx, _) = ready(cx, "default");
    cx.simulate_keystrokes("f2");
    cx.simulate_input("моя деталь");
    draw(&mut cx);
    drag(&shell, &mut cx, "моя ".len(), "моя деталь".len());
    assert_eq!(editing(&shell, &mut cx).unwrap().2, "деталь");
    cx.simulate_input("модель");
    assert_eq!(editing(&shell, &mut cx).unwrap().1, "моя модель.txt");
    close(&shell, &mut cx);
}

/// A context menu must freeze the selection even if the original left button stays down.
#[gpui::test]
fn rename_menu_retires_a_held_filename_selection(cx: &mut TestAppContext) {
    let (shell, mut cx, mut lines) = ready_root(cx, "default");
    cx.simulate_keystrokes("f2");
    draw(&mut cx);
    let (start, end) = points(&shell, &mut cx, 1, 4);
    cx.simulate_mouse_move(start, None, Modifiers::default());
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    draw(&mut cx);
    cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::default());
    draw(&mut cx);
    assert_eq!(editing(&shell, &mut cx).unwrap().2, "ote");
    cx.simulate_mouse_down(end, MouseButton::Right, Modifiers::default());
    draw(&mut cx);
    assert!(shell.read_with(&cx, |shell, _| shell.menu.text.is_some()));
    cx.simulate_mouse_move(start, Some(MouseButton::Left), Modifiers::default());
    draw(&mut cx);
    assert_eq!(
        editing(&shell, &mut cx).unwrap().2,
        "ote",
        "the menu freezes its Cut/Copy selection"
    );
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.retire_menu(window, cx)));
    draw(&mut cx);
    cx.simulate_mouse_move(start, Some(MouseButton::Left), Modifiers::default());
    draw(&mut cx);
    assert_eq!(
        editing(&shell, &mut cx).unwrap().2,
        "ote",
        "closing the menu must not revive the gesture"
    );
    cx.simulate_mouse_up(start, MouseButton::Left, Modifiers::default());
    assert!(sent(&mut lines).is_empty());
    close(&shell, &mut cx);
}

/// Opening the menu ends the gesture even if no move is delivered while the menu is open.
#[gpui::test]
fn rename_menu_escape_without_motion_ends_selection(cx: &mut TestAppContext) {
    for release_left_in_menu in [false, true] {
        let (shell, mut cx, mut lines) = ready_root(cx, "default");
        cx.simulate_keystrokes("f2");
        draw(&mut cx);
        let (start, end) = points(&shell, &mut cx, 1, 4);
        cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
        draw(&mut cx);
        cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::default());
        draw(&mut cx);
        assert_eq!(editing(&shell, &mut cx).unwrap().2, "ote");

        cx.simulate_mouse_down(end, MouseButton::Right, Modifiers::default());
        draw(&mut cx);
        cx.simulate_mouse_up(end, MouseButton::Right, Modifiers::default());
        assert!(shell.read_with(&cx, |shell, _| shell.menu.text.is_some()));
        if release_left_in_menu {
            cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
        }
        cx.simulate_keystrokes("escape");
        draw(&mut cx);
        assert!(shell.read_with(&cx, |shell, _| shell.menu.text.is_none()));
        let held = (!release_left_in_menu).then_some(MouseButton::Left);
        cx.simulate_mouse_move(start, held, Modifiers::default());
        draw(&mut cx);
        assert_eq!(
            editing(&shell, &mut cx).unwrap().2,
            "ote",
            "Escape must not revive the drag"
        );
        if !release_left_in_menu {
            cx.simulate_mouse_up(start, MouseButton::Left, Modifiers::default());
        }
        drag(&shell, &mut cx, 2, 5);
        assert_eq!(editing(&shell, &mut cx).unwrap().2, "tes");
        assert!(sent(&mut lines).is_empty());
        close(&shell, &mut cx);
    }
}

/// A backend refusal received before the next move must not revive a submitted drag.
#[gpui::test]
fn rename_refusal_without_motion_does_not_revive_selection(cx: &mut TestAppContext) {
    let (shell, mut cx, mut lines) = ready_root(cx, "default");
    cx.simulate_keystrokes("f2");
    cx.simulate_input("alpha");
    draw(&mut cx);
    let (start, end) = points(&shell, &mut cx, 1, 4);
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    draw(&mut cx);
    cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::default());
    draw(&mut cx);
    assert_eq!(editing(&shell, &mut cx).unwrap().2, "lph");

    cx.simulate_keystrokes("enter");
    assert_eq!(sent(&mut lines).len(), 1);
    receive(
        &shell,
        &mut cx,
        BackendEvent::Refused {
            operation: "rename".into(),
            path: "/files/notes.txt".into(),
            message: "file exists".into(),
            mode: 0,
        },
    );
    draw(&mut cx);
    cx.simulate_mouse_move(start, Some(MouseButton::Left), Modifiers::default());
    draw(&mut cx);
    assert_eq!(editing(&shell, &mut cx).unwrap().2, "lph");
    cx.simulate_mouse_up(start, MouseButton::Left, Modifiers::default());
    assert!(sent(&mut lines).is_empty());
    close(&shell, &mut cx);
}

/// Losing window activation ends the drag even when the release goes to another window.
#[gpui::test]
fn rename_window_blur_ends_selection_drag(cx: &mut TestAppContext) {
    let (shell, mut cx, _) = ready_root(cx, "default");
    cx.update(|window, _| window.activate_window());
    cx.simulate_keystrokes("f2");
    draw(&mut cx);
    let (start, end) = points(&shell, &mut cx, 1, 4);
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    draw(&mut cx);
    cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::default());
    draw(&mut cx);
    assert_eq!(editing(&shell, &mut cx).unwrap().2, "ote");
    cx.deactivate_window();
    cx.run_until_parked();
    assert!(!cx.update(|window, _| window.is_window_active()));
    cx.update(|window, _| window.activate_window());
    draw(&mut cx);
    cx.simulate_mouse_move(start, Some(MouseButton::Left), Modifiers::default());
    draw(&mut cx);
    assert_eq!(editing(&shell, &mut cx).unwrap().2, "ote");
    cx.simulate_mouse_up(start, MouseButton::Left, Modifiers::default());
    close(&shell, &mut cx);
}

#[gpui::test]
fn rename_fill_tracks_the_stem_without_an_extra_selection_line(cx: &mut TestAppContext) {
    use crate::path::field::marks::marks;

    let (shell, mut cx, _lines) = ready(cx, "default");
    cx.simulate_keystrokes("f2");
    draw(&mut cx);
    let (frame, stem) = shell.read_with(&cx, |shell, _| {
        let edit = shell.rename.edit.as_ref().unwrap();
        let dot = edit.entry.text.rfind('.').unwrap();
        (edit.line.frame.unwrap(), dot)
    });
    let (start, end) = points(&shell, &mut cx, 0, stem);
    let opened = cx.update(|window, _| marks(window, frame));
    assert!(opened.underlines.is_empty());
    assert!(opened
        .washes
        .iter()
        .any(|edge| { opened.lands(edge.left(), start.x) && opened.lands(edge.right(), end.x) }));
    cx.simulate_click(end, Modifiers::default());
    draw(&mut cx);
    let collapsed = cx.update(|window, _| marks(window, frame));
    assert!(collapsed.underlines.is_empty() && collapsed.washes.is_empty());
    close(&shell, &mut cx);
}
