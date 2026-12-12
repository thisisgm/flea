//! Settings > View > Highlight on hover reaches the live menu: off, the pointer lights no row and opens no flyout.
use super::join_tests::{open, read, ready, Fixture};
use crate::list::hover_wash::HoverWash;
use gpui::{point, px, AppContext, MouseButton, Pixels, Point, TestAppContext, VisualTestContext};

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
fn highlight_hover_off_leaves_the_menu_cursor_and_flyouts_to_the_keys(cx: &mut TestAppContext) {
    let (fixture, (parent, parent_at), (plain, plain_at)) = opened(cx, false);
    rest(cx, &fixture, plain_at);
    assert_eq!(
        read(cx, fixture.handle, "contextMenuCursor").stdout,
        "0\n",
        "a pointer resting on row {plain} lights nothing"
    );
    rest(cx, &fixture, parent_at);
    assert_eq!(
        read(cx, fixture.handle, "contextMenuCursor").stdout,
        "0\n",
        "a pointer resting on the flyout parent {parent} lights nothing"
    );
    assert_eq!(
        read(cx, fixture.handle, "contextMenuSubmenuEntries")
            .stdout
            .trim(),
        "",
        "and opens no flyout"
    );
    VisualTestContext::from_window(fixture.handle.into(), cx).simulate_keystrokes("j");
    assert_ne!(
        read(cx, fixture.handle, "contextMenuCursor").stdout,
        "0\n",
        "the keys still step the cursor under a resting pointer"
    );
    VisualTestContext::from_window(fixture.handle.into(), cx).simulate_keystrokes("up");
    assert_eq!(
        read(cx, fixture.handle, "contextMenuCursor").stdout,
        "0\n",
        "back on row 0, so the click below is what takes the parent"
    );
    VisualTestContext::from_window(fixture.handle.into(), cx).simulate_mouse_down(
        parent_at,
        MouseButton::Left,
        Default::default(),
    );
    draw(cx, &fixture);
    assert_eq!(
        read(cx, fixture.handle, "contextMenuCursor").stdout.trim(),
        parent.to_string(),
        "a click still takes the row under the pointer"
    );
    assert_ne!(
        read(cx, fixture.handle, "contextMenuSubmenuEntries")
            .stdout
            .trim(),
        "",
        "and a click on a flyout parent still opens its flyout"
    );
}

#[gpui::test]
fn highlight_hover_on_lets_the_resting_pointer_light_rows_and_open_flyouts(
    cx: &mut TestAppContext,
) {
    let (fixture, (parent, parent_at), (plain, plain_at)) = opened(cx, true);
    for (row, at) in [(plain, plain_at), (parent, parent_at)] {
        rest(cx, &fixture, at);
        assert_eq!(read(cx, fixture.handle, "contextMenuCursor").stdout, "0\n");
        fixture
            .handle
            .update(cx, |root, _, cx| {
                let menu = root.shell.read(cx).menu.menu.borrow();
                assert_eq!(menu.card.as_ref().unwrap().hovered, Some(row));
            })
            .unwrap();
    }
    assert_ne!(
        read(cx, fixture.handle, "contextMenuSubmenuEntries")
            .stdout
            .trim(),
        "",
        "resting on a flyout parent opens its flyout"
    );
}

#[gpui::test]
fn escape_closes_the_main_menu_with_a_pointer_preview_open(cx: &mut TestAppContext) {
    let (fixture, (_, at), _) = opened(cx, true);
    rest(cx, &fixture, at);
    fixture
        .handle
        .update(cx, |root, _, cx| {
            let menu = root.shell.read(cx).menu.menu.borrow();
            assert!(menu.opened());
            assert!(menu.flyout.as_ref().is_some_and(|flyout| flyout.preview));
            assert_eq!(menu.card.as_ref().unwrap().cursor, Some(0));
        })
        .unwrap();
    VisualTestContext::from_window(fixture.handle.into(), cx).simulate_keystrokes("escape");
    fixture
        .handle
        .update(cx, |root, _, cx| {
            assert!(!root.shell.read(cx).menu.menu.borrow().opened());
        })
        .unwrap();
}
