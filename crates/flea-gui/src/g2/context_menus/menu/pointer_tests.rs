//! Menu::pointer_moved, the one pointer entry every menu host calls, follows Highlight on hover.
use super::super::super::lines::Env;
use super::super::super::tests::{file_rows, window, with, WIDE};
use super::super::{Face, Outcome};
use crate::list::{hover_wash::HoverWash, Typeface};
use flea::i18n::{I18n, Paths};
use gpui::TestAppContext;

#[gpui::test]
fn pointer_moved_previews_a_row_only_with_highlight_on_hover(cx: &mut TestAppContext) {
    let (handle, menu) = window(cx);
    let catalog = I18n::load(Paths {
        omarchy: "/nonexistent".into(),
        language_file: "/nonexistent".into(),
        catalogs: vec![crate::test_catalogs::english_only()],
    });
    let typeface = Typeface::omarchy_default();
    let env = Env {
        catalog: &catalog,
        preset: "default",
        key_hints: true,
        typeface: &typeface,
        inset: 4.,
    };
    for on in [false, true] {
        handle
            .update(cx, |_, window, cx| {
                cx.set_global(HoverWash(on));
                let mut menu = menu.borrow_mut();
                menu.open(Face::File, file_rows(), (40., 40.), WIDE, "a", &env, window);
                let card = menu.card.as_ref().expect("the menu is open");
                let parent = card
                    .entries
                    .iter()
                    .position(|entry| entry.action == "openWith")
                    .expect("the Open With row");
                let (x, y) = (card.frame.x + 30., card.row_screen_top(parent) + 10.);
                let outcome = menu.pointer_moved(x, y, &env, window, cx);
                let cursor = menu.card.as_ref().and_then(|card| card.cursor);
                let flyout = menu.flyout.as_ref().and_then(|flyout| flyout.parent);
                if on {
                    assert_eq!(outcome, Outcome::Redraw);
                    assert_eq!((cursor, flyout), (Some(0), Some(parent)));
                    assert_eq!(menu.card.as_ref().unwrap().hovered, Some(parent));
                    assert!(menu.keyboard_flyout().is_none());
                    cx.set_global(HoverWash(false));
                    assert_eq!(menu.pointer_moved(x, y, &env, window, cx), Outcome::Redraw);
                    assert!(menu.flyout.is_none());
                    assert_eq!(menu.card.as_ref().unwrap().hovered, None);
                } else {
                    assert_eq!(menu.card.as_ref().unwrap().hovered, None);
                    assert_eq!(
                        outcome,
                        Outcome::Nothing,
                        "off, the pointer changes nothing"
                    );
                    assert_eq!(
                        (cursor, flyout),
                        (Some(0), None),
                        "the cursor stays and no flyout opens"
                    );
                }
            })
            .unwrap();
    }
}

#[gpui::test]
fn sol_menu_order_pointer_hover_lights_a_flyout_parent(cx: &mut TestAppContext) {
    let (handle, _) = window(cx);
    with(cx, handle, |menu, env, window| {
        menu.open(Face::File, file_rows(), (40., 40.), WIDE, "a", env, window);
        assert_eq!(
            menu.card.as_ref().unwrap().cursor,
            Some(0),
            "a pointer open lands on the first row, as v0.3.12 place() does"
        );
        let card = menu.card.as_ref().unwrap();
        let open_with = card
            .entries
            .iter()
            .position(|e| e.action == "openWith")
            .unwrap();
        let y = card.row_screen_top(open_with) + 10.;
        let x = card.frame.x + 30.;
        assert_eq!(menu.hover(x, y, env, window), Outcome::Redraw);
        let flyout = menu
            .flyout
            .as_ref()
            .expect("hovering a flyout parent opens its flyout");
        assert_eq!(
            (flyout.parent, flyout.card.cursor),
            (Some(open_with), None),
            "a preview has no keyboard cursor"
        );
        assert!(
            flyout.card.frame.w >= menu.card.as_ref().unwrap().frame.w,
            "a flyout is at least its parent's width"
        );
        assert_eq!(
            flyout.card.frame.x,
            menu.card.as_ref().unwrap().frame.x + menu.card.as_ref().unwrap().frame.w - 1.,
            "sharing one frame pixel with its parent"
        );
        menu.act("cursorDown", None, "a", env, window);
        assert_eq!(
            menu.click(x, y, None, "a", env, window),
            Outcome::Redraw,
            "a press on the parent opens its flyout afresh"
        );
        assert_eq!(
            menu.flyout.as_ref().map(|f| (f.parent, f.card.cursor)),
            Some((Some(open_with), Some(0))),
            "back on its first leaf"
        );
        let cut = menu
            .card
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.action == "cut")
            .unwrap();
        menu.hover(
            x,
            menu.card.as_ref().unwrap().row_screen_top(cut) + 10.,
            env,
            window,
        );
        assert!(
            menu.keyboard_flyout().is_some(),
            "hover keeps the clicked flyout active"
        );
        assert_eq!(menu.card.as_ref().unwrap().hovered, Some(cut));
        let card = menu.card.as_ref().unwrap();
        let below = card.frame.y + card.frame.h + 40.;
        assert_eq!(
            menu.click(x, below, None, "a", env, window),
            Outcome::Closed,
            "a press outside closes"
        );
    });
}

#[gpui::test]
fn hover_moves_feedback_but_keys_follow_the_cursor_and_clicks_follow_the_pointer(
    cx: &mut TestAppContext,
) {
    let (handle, _) = window(cx);
    with(cx, handle, |menu, env, window| {
        for click in [false, true] {
            menu.open(Face::File, file_rows(), (40., 40.), WIDE, "a", env, window);
            let card = menu.card.as_ref().unwrap();
            let x = card.frame.x + 20.;
            let point = |action: &str| {
                let row = card
                    .entries
                    .iter()
                    .position(|e| e.action == action)
                    .unwrap();
                (row, card.row_screen_top(row) + 8.)
            };
            let (copy, copy_y) = point("copy");
            let (_, paste_y) = point("paste");
            let (cut, cut_y) = point("cut");
            for (y, expected) in [(copy_y, Some(copy)), (paste_y, None), (cut_y, Some(cut))] {
                menu.hover(x, y, env, window);
                let card = menu.card.as_ref().unwrap();
                assert_eq!((card.cursor, card.hovered), (Some(0), expected));
            }
            let outcome = if click {
                menu.click(x, cut_y, None, "a", env, window)
            } else {
                menu.act("cursorDown", None, "a", env, window);
                assert_eq!(menu.card.as_ref().unwrap().cursor, Some(1));
                menu.hover(x, copy_y, env, window);
                menu.act("cursorUp", None, "a", env, window);
                menu.hover(x, cut_y, env, window);
                menu.act("open", None, "a", env, window)
            };
            assert_eq!(
                outcome,
                Outcome::Fire {
                    action: if click { "cut" } else { "open" }.into(),
                    leaf: String::new(),
                }
            );
        }
    });
}

#[gpui::test]
fn hovering_a_leaf_and_then_the_parent_card_keeps_the_keyboard_leaf(cx: &mut TestAppContext) {
    let (handle, _) = window(cx);
    with(cx, handle, |menu, env, window| {
        menu.open(Face::File, file_rows(), (40., 40.), WIDE, "a", env, window);
        menu.open_submenu_for("copyAs", false, env, window);
        let fly = &menu.keyboard_flyout().unwrap().card;
        let (x, y) = (fly.frame.x + 20., fly.row_screen_top(1) + 8.);
        menu.hover(x, y, env, window);
        let fly = &menu.keyboard_flyout().unwrap().card;
        assert_eq!((fly.cursor, fly.hovered), (Some(0), Some(1)));
        menu.act("cursorDown", None, "a", env, window);
        menu.hover(x, y, env, window);
        menu.act("cursorUp", None, "a", env, window);
        let main = menu.card.as_ref().unwrap();
        menu.hover(main.frame.x + 20., main.row_screen_top(0) + 8., env, window);
        assert_eq!(
            menu.act("open", None, "a", env, window),
            Outcome::Fire {
                action: "copyAs".into(),
                leaf: "copyPath".into(),
            }
        );
    });
}

#[gpui::test]
fn clicking_a_preview_leaf_chooses_that_leaf(cx: &mut TestAppContext) {
    let (handle, _) = window(cx);
    with(cx, handle, |menu, env, window| {
        let rows = file_rows();
        let parent = rows.into_iter().find(|row| row.action == "copyAs").unwrap();
        menu.open(Face::File, vec![parent], (40., 40.), WIDE, "a", env, window);
        menu.hover(60., 55., env, window);
        let fly = &menu.flyout.as_ref().unwrap().card;
        let (x, y) = (fly.frame.x + 20., fly.row_screen_top(1) + 8.);
        let leaf = fly.entries[1].id.to_string();
        menu.hover(x, y, env, window);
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
