//! Keys move the menu highlight and leave the selected name visible.
use super::{frame, key, open, ready};
use gpui::{px, TestAppContext};

#[gpui::test]
fn tall_keyboard_menu_opens_beside_the_target(cx: &mut TestAppContext) {
    let mut fixture = open(cx);
    let handle = fixture.handle;
    cx.platform()
        .window(handle.into())
        .unwrap()
        .simulate_resize(gpui::size(px(900.), px(420.)));
    frame(cx, handle);
    key(cx, handle, "m");
    let target = handle
        .update(cx, |root, _, cx| {
            root.shell.read(cx).menu.presentation.target.unwrap()
        })
        .unwrap();
    ready(cx, &mut fixture);
    handle
        .update(cx, |root, _, cx| {
            let menu = root.shell.read(cx).menu.menu.borrow();
            let frame = menu.card.as_ref().unwrap().frame;
            assert!(frame.y < target.y + target.h);
            assert!(frame.x >= target.x + target.w);
            assert!(frame.x + frame.w <= menu.work.w);
        })
        .unwrap();
}

#[gpui::test]
fn keyboard_menu_clears_the_name_and_its_fill_tracks_the_active_card(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let mut fixture = open(cx);
    let handle = fixture.handle;
    cx.platform()
        .window(handle.into())
        .unwrap()
        .simulate_resize(gpui::size(px(1280.), px(1000.)));
    handle
        .update(cx, |_, window, _| window.activate_window())
        .unwrap();
    frame(cx, handle);
    key(cx, handle, "m");
    ready(cx, &mut fixture);
    let check = |cx: &mut TestAppContext, flyout: bool| {
        let quads = frame(cx, handle);
        handle
            .update(cx, |root, window, cx| {
                let shell = root.shell.read(cx);
                let menu = shell.menu.menu.borrow();
                let parent = menu.card.as_ref().unwrap();
                let list = shell.panes[0].as_ref().unwrap().list.borrow();
                let bottom = f32::from(list.drawn.bounds.top()) + list.drawn.metrics.row;
                assert_eq!(parent.frame.y, bottom);
                assert_eq!(menu.flyout.is_some(), flyout);
                let card = menu.flyout.as_ref().map_or(parent, |f| &f.card);
                let cursor = card.cursor.unwrap();
                assert!(card.entries[cursor].steppable());
                let metrics = card.built.metrics;
                let ink = crate::g2::context_menus::element::frames::ink(window, cx);
                let scale = window.scale_factor();
                // One frame pixel and three pixels of clearance on each side.
                let inset = 4.;
                let highlighted = |x: f32, y: f32, width: f32| {
                    quads.iter().any(|quad| {
                        let bounds = quad.bounds;
                        quad.background.as_solid()
                            == Some(ink.label.opacity(crate::controls::ROW_FOCUS))
                            && (bounds.origin.x.0 / scale - x).abs() < 0.5
                            && (bounds.origin.y.0 / scale - y).abs() < 0.5
                            && (bounds.size.width.0 / scale - (width - 2. * inset)).abs() < 0.5
                            && (bounds.size.height.0 / scale - metrics.row as f32).abs() < 0.5
                    })
                };
                assert!(highlighted(
                    card.frame.x + inset,
                    card.row_screen_top(cursor),
                    card.frame.w
                ));
                assert!(quads.iter().any(|quad| {
                    quad.background.as_solid() == Some(ink.accent)
                        && (quad.bounds.left().0 / scale - (card.frame.x + inset)).abs() < 0.5
                        && (quad.bounds.top().0 / scale - card.row_screen_top(cursor)).abs() < 0.5
                        && quad.bounds.size.width.0 == 2. * scale
                        && (quad.bounds.size.height.0 / scale - metrics.row as f32).abs() < 0.5
                }));
                if flyout {
                    assert!(!highlighted(
                        parent.frame.x + inset,
                        parent.row_screen_top(parent.cursor.unwrap()),
                        parent.frame.w
                    ));
                }
                cursor
            })
            .unwrap()
    };
    assert_eq!(check(cx, false), 0);
    key(cx, handle, "down");
    assert_eq!(check(cx, false), 1);
    key(cx, handle, "right");
    check(cx, true);
    key(cx, handle, "escape");
    assert_eq!(check(cx, false), 1);
    let paste = handle
        .update(cx, |root, _, cx| {
            let menu = root.shell.read(cx).menu.menu.borrow();
            let entries = &menu.card.as_ref().unwrap().entries;
            let at = entries
                .iter()
                .position(|row| row.action == "paste")
                .unwrap();
            assert!(entries[at].disabled);
            at
        })
        .unwrap();
    let mut cursor = 1;
    while cursor < paste {
        key(cx, handle, "down");
        let next = check(cx, false);
        assert!(next > cursor);
        cursor = next;
    }
    assert!(cursor > paste);
}
