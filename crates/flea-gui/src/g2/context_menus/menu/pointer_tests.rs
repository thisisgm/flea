//! Pointer and keyboard navigation share one cursor per menu card.
use super::super::super::tests::{file_rows, window, with, WIDE};
use super::super::{Card, Face, Menu, Outcome};
use flea::ui_logic_context_menus::{fit, Entry, Text};
use gpui::{point, px, TestAppContext, VisualTestContext};

fn row(card: &Card, action: &str) -> (usize, f32, f32) {
    let index = card
        .entries
        .iter()
        .position(|entry| entry.action == action)
        .unwrap();
    (index, card.frame.x + 20., card.row_screen_top(index) + 8.)
}

fn scroll_card(menu: &Menu, flyout: bool) -> &Card {
    if flyout {
        &menu.keyboard_flyout().unwrap().card
    } else {
        menu.card.as_ref().unwrap()
    }
}

#[gpui::test]
fn scrolling_keeps_cursor_until_pointer_crosses_a_row(cx: &mut TestAppContext) {
    #[derive(Debug)]
    enum Input {
        Keyboard,
        Wheel,
        Touchpad,
        Land,
    }
    use Input::*;

    let (handle, _) = window(cx);
    with(cx, handle, |menu, env, window| {
        let work = fit::Rect { h: 150., ..WIDE };
        let last = 11;
        let cross = last - 1;
        let steps = (last - 1) as i32;
        let entries = || {
            (0..=last)
                .map(|index| Entry::leaf(index.to_string(), Text::Data(format!("Row {index}"))))
                .collect::<Vec<_>>()
        };
        for (flyout, input) in [
            (false, Keyboard),
            (false, Wheel),
            (false, Touchpad),
            (false, Land),
            (true, Keyboard),
            (true, Wheel),
            (true, Touchpad),
        ] {
            let mut rows = entries();
            rows[0].submenu = Some(entries());
            rows[cross].submenu = Some(entries());
            menu.open(Face::File, rows, (40., 40.), work, "a", env, window);
            if flyout {
                assert_eq!(
                    menu.act("menuRight", None, "a", env, window),
                    Outcome::Redraw
                );
            }
            let card = scroll_card(menu, flyout);
            let (x, y) = (card.frame.x + 20., card.row_screen_top(1) + 8.);
            let row_height = card.built.metrics.row as f32;
            let before = card.content_y;
            assert_eq!(card.row_at(x, y), Some(1));
            assert_eq!(menu.pointer_moved(x, y, env, window), Outcome::Redraw);
            match input {
                Keyboard => {
                    for _ in 1..last {
                        menu.act("cursorDown", None, "a", env, window);
                    }
                }
                Wheel => assert_eq!(menu.wheel(x, y, -steps * fit::NOTCH_UNITS), Outcome::Redraw),
                Touchpad => assert_eq!(
                    menu.touchpad(x, y, -steps as f32 * row_height, true),
                    Outcome::Redraw
                ),
                Land => menu.land(last),
            }
            let card = scroll_card(menu, flyout);
            assert!(card.content_y > before, "{input:?}, flyout={flyout}");
            let under_pointer = card.row_at(x, y).unwrap();
            assert_ne!(under_pointer, 1);
            assert_ne!(under_pointer, last);
            assert_eq!(card.row_at(x + 1., y), Some(under_pointer));
            assert_eq!(card.cursor, Some(last));
            let cross_y = card.row_screen_top(cross) + 8.;
            assert_ne!(under_pointer, cross);
            assert_eq!(card.row_at(x + 1., cross_y), Some(cross));

            assert_eq!(
                menu.pointer_moved(x + 1., y, env, window),
                Outcome::Nothing,
                "{input:?}, flyout={flyout}"
            );
            assert_eq!(scroll_card(menu, flyout).cursor, Some(last));
            assert_eq!(
                menu.pointer_moved(x + 1., cross_y, env, window),
                Outcome::Redraw
            );
            assert_eq!(scroll_card(menu, flyout).cursor, Some(cross));
            if !flyout {
                let submenu = menu.flyout.as_ref().unwrap();
                assert_eq!(submenu.parent, Some(cross));
                assert!(submenu.preview);
            }
        }
    });
}

#[gpui::test]
fn moving_across_parents_replaces_the_open_flyout(cx: &mut TestAppContext) {
    let (handle, _) = window(cx);
    with(cx, handle, |menu, env, window| {
        menu.open(Face::File, file_rows(), (40., 40.), WIDE, "a", env, window);
        let card = menu.card.as_ref().unwrap();
        assert_eq!(card.cursor, Some(0));
        let (open_with, x, y) = row(card, "openWith");
        let (copy_as, copy_x, copy_y) = row(card, "copyAs");
        let (cut, cut_x, cut_y) = row(card, "cut");
        assert_eq!(menu.pointer_moved(x, y, env, window), Outcome::Redraw);
        let card = menu.card.as_ref().unwrap();
        let flyout = menu.flyout.as_ref().unwrap();
        assert_eq!(card.cursor, Some(open_with));
        assert_eq!(flyout.parent, Some(open_with));
        assert!(flyout.card.frame.w >= card.frame.w);
        assert_eq!(flyout.card.frame.x, card.frame.x + card.frame.w - 1.);
        menu.act("menuRight", None, "a", env, window);
        assert!(menu.keyboard_flyout().is_some());

        assert_eq!(
            menu.pointer_moved(copy_x, copy_y, env, window),
            Outcome::Redraw
        );
        assert_eq!(menu.card.as_ref().unwrap().cursor, Some(copy_as));
        let flyout = menu.flyout.as_ref().unwrap();
        assert_eq!((flyout.parent, flyout.card.cursor), (Some(copy_as), None));
        assert_eq!(
            menu.pointer_moved(cut_x, cut_y, env, window),
            Outcome::Redraw
        );
        assert_eq!(menu.card.as_ref().unwrap().cursor, Some(cut));
        assert!(menu.flyout.is_none());
    });
}

#[gpui::test]
fn keys_continue_from_the_hovered_main_row(cx: &mut TestAppContext) {
    let (handle, _) = window(cx);
    with(cx, handle, |menu, env, window| {
        menu.open(Face::File, file_rows(), (40., 40.), WIDE, "a", env, window);
        let card = menu.card.as_ref().unwrap();
        let (copy, x, y) = row(card, "copy");
        let (_, paste_x, paste_y) = row(card, "paste");
        let (duplicate, _, _) = row(card, "duplicate");

        assert_eq!(menu.pointer_moved(x, y, env, window), Outcome::Redraw);
        assert_eq!(menu.card.as_ref().unwrap().cursor, Some(copy));
        assert_eq!(
            menu.pointer_moved(paste_x, paste_y, env, window),
            Outcome::Nothing
        );
        assert_eq!(menu.pointer_moved(1., 1., env, window), Outcome::Nothing);
        assert_eq!(menu.card.as_ref().unwrap().cursor, Some(copy));
        menu.act("cursorDown", None, "a", env, window);
        assert_eq!(menu.card.as_ref().unwrap().cursor, Some(duplicate));
        menu.act("cursorUp", None, "a", env, window);
        assert_eq!(
            menu.act("open", None, "a", env, window),
            Outcome::Fire {
                action: "copy".into(),
                leaf: String::new(),
            }
        );
    });
}

#[gpui::test]
fn keys_continue_from_a_hovered_leaf_for_either_open_path(cx: &mut TestAppContext) {
    let (handle, _) = window(cx);
    with(cx, handle, |menu, env, window| {
        for by_key in [false, true] {
            menu.open(Face::File, file_rows(), (40., 40.), WIDE, "a", env, window);
            let (parent, x, y) = row(menu.card.as_ref().unwrap(), "copyAs");
            if by_key {
                menu.land(parent);
                menu.act("menuRight", None, "a", env, window);
            } else {
                menu.pointer_moved(x, y, env, window);
            }
            let fly = &menu.flyout.as_ref().unwrap().card;
            let (leaf_x, leaf_y) = (fly.frame.x + 20., fly.row_screen_top(1) + 8.);
            let leaf = fly.entries[1].id.to_string();
            assert_eq!(
                menu.pointer_moved(leaf_x, leaf_y, env, window),
                Outcome::Redraw
            );
            assert_eq!(menu.keyboard_flyout().unwrap().card.cursor, Some(1));
            assert_eq!(menu.card.as_ref().unwrap().cursor, Some(parent));

            assert_eq!(
                menu.act("menuRight", None, "a", env, window),
                Outcome::Nothing
            );
            menu.act("cursorUp", None, "a", env, window);
            assert_eq!(
                menu.pointer_moved(leaf_x + 1., leaf_y, env, window),
                Outcome::Nothing
            );
            assert_eq!(menu.keyboard_flyout().unwrap().card.cursor, Some(0));
            menu.act("cursorDown", None, "a", env, window);
            assert_eq!(menu.pointer_moved(1., 1., env, window), Outcome::Nothing);
            assert_eq!(
                menu.act("open", None, "a", env, window),
                Outcome::Fire {
                    action: "copyAs".into(),
                    leaf,
                }
            );
        }
    });
}

#[gpui::test]
fn one_pixel_of_motion_keeps_the_key_entered_flyout(cx: &mut TestAppContext) {
    let (handle, _) = window(cx);
    with(cx, handle, |menu, env, window| {
        let rows = file_rows()
            .into_iter()
            .filter(|row| matches!(&*row.action, "copy" | "copyAs"))
            .collect();
        menu.open(Face::File, rows, (40., 40.), WIDE, "a", env, window);
        let card = menu.card.as_ref().unwrap();
        let (copy, x, _) = row(card, "copy");
        let (parent, _, _) = row(card, "copyAs");
        let boundary = card.row_screen_top(parent);
        menu.pointer_moved(x, boundary - 1., env, window);
        assert_eq!(menu.card.as_ref().unwrap().cursor, Some(copy));
        menu.act("cursorDown", None, "a", env, window);
        assert_eq!(menu.card.as_ref().unwrap().cursor, Some(parent));
        menu.act("menuRight", None, "a", env, window);
        menu.act("cursorDown", None, "a", env, window);
        let flyout = menu.keyboard_flyout().unwrap();
        let (id, leaf) = (flyout.card.access_id, flyout.card.cursor);
        assert_eq!(
            menu.pointer_moved(x + 1., boundary - 1., env, window),
            Outcome::Nothing
        );
        assert_eq!(menu.card.as_ref().unwrap().cursor, Some(parent));
        let flyout = menu.keyboard_flyout().unwrap();
        assert_eq!((flyout.card.access_id, flyout.card.cursor), (id, leaf));

        assert_eq!(
            menu.pointer_moved(x + 1., boundary, env, window),
            Outcome::Redraw
        );
        let flyout = menu.flyout.as_ref().unwrap();
        assert!(flyout.preview);
        assert_eq!(flyout.parent, Some(parent));
        assert_eq!(flyout.card.cursor, None);
    });
}

#[gpui::test]
fn first_motion_in_the_opening_row_keeps_key_navigation(cx: &mut TestAppContext) {
    let (handle, _) = window(cx);
    let (x, y) = (40., 30.);
    VisualTestContext::from_window(handle.into(), cx).simulate_mouse_move(
        point(px(x), px(y)),
        None,
        Default::default(),
    );
    with(cx, handle, |menu, env, window| {
        let work = flea::ui_logic_context_menus::fit::Rect { h: 100., ..WIDE };
        for anchor in [(x, y), (35., 29.)] {
            let rows = file_rows()
                .into_iter()
                .filter(|row| matches!(&*row.action, "copy" | "copyAs"))
                .collect();
            menu.open(Face::File, rows, anchor, work, "a", env, window);
            let card = menu.card.as_ref().unwrap();
            let (copy, _, _) = row(card, "copy");
            let (parent, _, parent_y) = row(card, "copyAs");
            assert_eq!(card.row_at(x, y), Some(copy));
            assert_eq!(
                menu.act("cursorDown", None, "a", env, window),
                Outcome::Redraw
            );
            assert_eq!(
                menu.act("menuRight", None, "a", env, window),
                Outcome::Redraw
            );
            assert_eq!(menu.pointer_moved(x + 1., y, env, window), Outcome::Nothing);
            assert_eq!(menu.card.as_ref().unwrap().cursor, Some(parent));
            assert_eq!(menu.keyboard_flyout().unwrap().parent, Some(parent));

            assert_eq!(
                menu.pointer_moved(x + 1., parent_y, env, window),
                Outcome::Redraw
            );
            assert!(menu.flyout.as_ref().unwrap().preview);
        }
    });
}

#[gpui::test]
fn first_motion_in_a_new_flyout_keeps_the_keyboard_leaf(cx: &mut TestAppContext) {
    let (handle, _) = window(cx);
    with(cx, handle, |menu, env, window| {
        menu.open(Face::File, file_rows(), (40., 40.), WIDE, "a", env, window);
        let (parent, _, _) = row(menu.card.as_ref().unwrap(), "copyAs");
        menu.land(parent);
        menu.act("menuRight", None, "a", env, window);
        let fly = &menu.keyboard_flyout().unwrap().card;
        let (x, y) = (fly.frame.x + 20., fly.row_screen_top(0) + 8.);
        menu.act("parent", None, "a", env, window);
        assert_eq!(menu.pointer_moved(x, y, env, window), Outcome::Nothing);
        menu.act("menuRight", None, "a", env, window);
        menu.act("cursorDown", None, "a", env, window);
        assert_eq!(menu.pointer_moved(x + 1., y, env, window), Outcome::Nothing);
        assert_eq!(menu.keyboard_flyout().unwrap().card.cursor, Some(1));
    });
}

#[gpui::test]
fn one_pixel_of_motion_does_not_reopen_a_dismissed_flyout(cx: &mut TestAppContext) {
    let (handle, _) = window(cx);
    with(cx, handle, |menu, env, window| {
        for key in ["parent", "escape"] {
            menu.open(Face::File, file_rows(), (40., 40.), WIDE, "a", env, window);
            let card = menu.card.as_ref().unwrap();
            let (parent, x, y) = row(card, "copyAs");
            assert_eq!(menu.pointer_moved(x, y, env, window), Outcome::Redraw);
            menu.act("menuRight", None, "a", env, window);
            assert_eq!(menu.act(key, None, "a", env, window), Outcome::Redraw);
            assert_eq!(menu.pointer_moved(x + 1., y, env, window), Outcome::Nothing);
            assert!(menu.flyout.is_none());
            assert_eq!(menu.card.as_ref().unwrap().cursor, Some(parent));

            assert_eq!(menu.pointer_moved(1., 1., env, window), Outcome::Nothing);
            assert_eq!(menu.pointer_moved(x, y, env, window), Outcome::Redraw);
            assert!(menu.flyout.as_ref().unwrap().preview);
        }
    });
}

#[gpui::test]
fn returning_to_a_flyout_parent_restores_main_key_navigation(cx: &mut TestAppContext) {
    let (handle, _) = window(cx);
    with(cx, handle, |menu, env, window| {
        menu.open(Face::File, file_rows(), (40., 40.), WIDE, "a", env, window);
        let (parent, x, y) = row(menu.card.as_ref().unwrap(), "copyAs");
        menu.land(parent);
        menu.act("menuRight", None, "a", env, window);
        menu.act("cursorDown", None, "a", env, window);
        let id = menu.flyout.as_ref().unwrap().card.access_id;

        assert_eq!(menu.pointer_moved(x, y, env, window), Outcome::Redraw);
        assert!(menu.keyboard_flyout().is_none());
        assert_eq!(menu.flyout.as_ref().unwrap().card.cursor, None);
        assert_eq!(menu.act("open", None, "a", env, window), Outcome::Redraw);
        let fly = &menu.keyboard_flyout().unwrap().card;
        assert_eq!((fly.access_id, fly.cursor), (id, Some(0)));
        assert_eq!(menu.act("parent", None, "a", env, window), Outcome::Redraw);
        assert!(menu.flyout.is_none());
        assert_eq!(menu.card.as_ref().unwrap().cursor, Some(parent));
    });
}

#[gpui::test]
fn clicking_a_preview_leaf_chooses_that_leaf(cx: &mut TestAppContext) {
    let (handle, _) = window(cx);
    with(cx, handle, |menu, env, window| {
        let parent = file_rows()
            .into_iter()
            .find(|row| row.action == "copyAs")
            .unwrap();
        menu.open(Face::File, vec![parent], (40., 40.), WIDE, "a", env, window);
        menu.pointer_moved(60., 55., env, window);
        let fly = &menu.flyout.as_ref().unwrap().card;
        let (x, y) = (fly.frame.x + 20., fly.row_screen_top(1) + 8.);
        let leaf = fly.entries[1].id.to_string();
        assert!(menu.keyboard_flyout().is_none());
        assert_eq!(
            menu.click(x, y, None, "a", env, window),
            Outcome::Fire {
                action: "copyAs".into(),
                leaf,
            }
        );
    });
}
