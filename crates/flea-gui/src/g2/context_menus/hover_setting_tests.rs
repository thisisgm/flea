//! The live context menu tracks pointer selection under both HoverWash settings.
use super::join_tests::{open, read, ready, Fixture};
use crate::list::hover_wash::HoverWash;
use gpui::{point, px, AppContext, Pixels, Point, TestAppContext, VisualTestContext};
use std::{cell::Cell, rc::Rc};

fn draw(cx: &mut TestAppContext, fixture: &Fixture) {
    cx.update_window(fixture.handle.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    })
    .unwrap();
}

// A menu row: its index and its centre in the window.
type Row = (usize, Point<Pixels>);

// The open menu, at the pointer's top left corner, with its first enabled flyout parent and a plain row below the cursor.
fn opened(cx: &mut TestAppContext, on: bool) -> (Fixture, Row, Row) {
    cx.update(|cx| {
        cx.set_reduce_motion(true);
        cx.set_global(HoverWash(on));
    });
    let mut fixture = open(cx);
    draw(cx, &fixture);
    VisualTestContext::from_window(fixture.handle.into(), cx).simulate_keystrokes("m");
    ready(cx, &mut fixture);
    draw(cx, &fixture);
    let rows = fixture
        .handle
        .update(cx, |root, _, cx| {
            let shell = root.shell.read(cx);
            let menu = shell.menu.menu.borrow();
            let card = menu.card.as_ref().expect("the open menu's card");
            let centre = |index: usize| {
                (
                    index,
                    point(
                        px(card.frame.x + card.frame.w / 2.),
                        px(card.row_screen_top(index)
                            + flea::ui_logic_context_menus::fit::ROW as f32 / 2.),
                    ),
                )
            };
            let parent = card
                .entries
                .iter()
                .position(|entry| entry.submenu.is_some() && !entry.disabled)
                .expect("a flyout parent in the file menu");
            let plain = card
                .entries
                .iter()
                .enumerate()
                .skip(1)
                .position(|(_, entry)| entry.steppable() && entry.submenu.is_none())
                .map(|at| at + 1)
                .expect("a plain row after the first");
            (centre(parent), centre(plain))
        })
        .unwrap();
    assert_eq!(read(cx, fixture.handle, "contextMenuCursor").stdout, "0\n");
    (fixture, rows.0, rows.1)
}

// Two moves, so the menu sees real travel and not the pointer it opened under.
fn rest(cx: &mut TestAppContext, fixture: &Fixture, at: Point<Pixels>) {
    let mut window = VisualTestContext::from_window(fixture.handle.into(), cx);
    window.simulate_mouse_move(point(at.x - px(2.), at.y), None, Default::default());
    window.simulate_mouse_move(at, None, Default::default());
    draw(cx, fixture);
}

#[gpui::test]
fn pointer_selects_main_and_flyout_rows_with_either_hover_setting(cx: &mut TestAppContext) {
    for on in [false, true] {
        let (fixture, (parent, parent_at), (plain, plain_at)) = opened(cx, on);
        for (row, at) in [(plain, plain_at), (parent, parent_at)] {
            rest(cx, &fixture, at);
            assert_eq!(
                read(cx, fixture.handle, "contextMenuCursor").stdout.trim(),
                row.to_string()
            );
        }
        let (leaf, leaf_at) = fixture
            .handle
            .update(cx, |root, _, cx| {
                let menu = root.shell.read(cx).menu.menu.borrow();
                let flyout = menu.flyout.as_ref().expect("hover opens the submenu");
                assert_eq!(flyout.parent, Some(parent));
                assert!(flyout.preview);
                let card = &flyout.card;
                let index = card
                    .entries
                    .iter()
                    .rposition(|entry| entry.steppable())
                    .unwrap();
                (
                    index,
                    point(
                        px(card.frame.x + card.frame.w / 2.),
                        px(card.row_screen_top(index) + card.built.metrics.row as f32 / 2.),
                    ),
                )
            })
            .unwrap();
        rest(cx, &fixture, leaf_at);
        fixture
            .handle
            .update(cx, |root, _, cx| {
                let menu = root.shell.read(cx).menu.menu.borrow();
                assert_eq!(menu.card.as_ref().unwrap().cursor, Some(parent));
                assert_eq!(menu.keyboard_flyout().unwrap().card.cursor, Some(leaf));
            })
            .unwrap();
        VisualTestContext::from_window(fixture.handle.into(), cx).simulate_keystrokes("escape");
        fixture
            .handle
            .update(cx, |root, _, cx| {
                let menu = root.shell.read(cx).menu.menu.borrow();
                assert!(menu.flyout.is_none());
                assert_eq!(menu.card.as_ref().unwrap().cursor, Some(parent));
            })
            .unwrap();
        VisualTestContext::from_window(fixture.handle.into(), cx).simulate_keystrokes("escape");
        assert_eq!(
            read(cx, fixture.handle, "contextMenuVisible").stdout,
            "false\n"
        );
    }
}

#[gpui::test]
fn escape_closes_the_main_menu_with_only_a_pointer_preview_open(cx: &mut TestAppContext) {
    let (fixture, (parent, at), _) = opened(cx, false);
    rest(cx, &fixture, at);
    fixture
        .handle
        .update(cx, |root, _, cx| {
            let menu = root.shell.read(cx).menu.menu.borrow();
            assert!(menu.flyout.as_ref().is_some_and(|flyout| flyout.preview));
            assert_eq!(menu.card.as_ref().unwrap().cursor, Some(parent));
        })
        .unwrap();
    VisualTestContext::from_window(fixture.handle.into(), cx).simulate_keystrokes("escape");
    assert_eq!(
        read(cx, fixture.handle, "contextMenuVisible").stdout,
        "false\n"
    );
}

#[gpui::test]
fn shell_notifies_for_a_row_change_and_stays_quiet_within_the_row(cx: &mut TestAppContext) {
    let (fixture, (_, parent), (_, plain)) = opened(cx, false);
    rest(cx, &fixture, plain);
    cx.run_until_parked();
    let shell = fixture
        .handle
        .update(cx, |root, _, _| root.shell.clone())
        .unwrap();
    let notifications = Rc::new(Cell::new(0));
    let seen = Rc::clone(&notifications);
    let _subscription = cx.update(|cx| cx.observe(&shell, move |_, _| seen.set(seen.get() + 1)));

    for dx in [1., 2., 3.] {
        VisualTestContext::from_window(fixture.handle.into(), cx).simulate_mouse_move(
            point(plain.x + px(dx), plain.y),
            None,
            Default::default(),
        );
        cx.run_until_parked();
    }
    assert_eq!(notifications.get(), 0);

    VisualTestContext::from_window(fixture.handle.into(), cx).simulate_mouse_move(
        parent,
        None,
        Default::default(),
    );
    cx.run_until_parked();
    assert!(notifications.get() >= 1);
}
