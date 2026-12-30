//! The header above an open card is the window's title bar: its buttons, its drag ground and the room it keeps.
use super::*;
use crate::window::dispatch::test_shell::{land, row};
use gpui::MouseDownEvent;

const COPY_TO: &str = "Copy To";
type IsOpen = fn(&Shell, &App) -> bool;

/// Each kind of card, the keys that open it and whether it still stands; Copy To opens from its own call.
const CARDS: [(&str, IsOpen); 4] = [
    ("ctrl-,", |shell, _| shell.settings.opened),
    ("ctrl-shift-p", |shell, _| shell.settings.sheet.is_some()),
    (COPY_TO, |shell, cx| shell.pane_card_showing(cx)),
    ("space", |shell, cx| shell.quick_look_open(cx)),
];

fn carded(
    cx: &mut TestAppContext,
    window: (f32, f32),
    (keys, open): (&str, IsOpen),
) -> (Entity<Shell>, VisualTestContext) {
    let (shell, mut cx) = framed(cx, 14, LAYOUTS[0]);
    land(&shell, &mut cx, "/files", vec![row("a.txt", false)], 1);
    cx.simulate_resize(size(px(window.0), px(window.1)));
    draw(&mut cx);
    if keys == COPY_TO {
        shell.update_in(&mut cx, |shell, window, cx| {
            shell.open_overlay_copy_to(false, "/files", window, cx)
        });
    } else {
        cx.simulate_keystrokes(keys);
    }
    cx.run_until_parked();
    draw(&mut cx);
    assert!(shell.read_with(&cx, open), "{keys} opens its card");
    requested(&mut cx);
    (shell, cx)
}

#[gpui::test]
fn the_window_buttons_work_above_every_card(cx: &mut TestAppContext) {
    for window in [(1280., 800.), (640., 400.)] {
        for card in CARDS {
            let case = format!("{window:?} {}", card.0);
            let (shell, mut cx) = carded(cx, window, card);
            for (index, action) in [
                (MINIMIZE, "minimizeWindow"),
                (MAXIMIZE, "toggleMaximize"),
                (CLOSE, ""),
            ] {
                let at = bounds_of(&shell, &mut cx, index).center();
                cx.simulate_mouse_move(at, None, Modifiers::default());
                draw(&mut cx);
                let hovered = shell.read_with(&cx, |shell, cx| {
                    let chrome = shell.chrome.view.as_ref().unwrap().read(cx);
                    chrome.frame.borrow().controls[index].hovered
                });
                assert!(hovered, "{case}: {index} answers the pointer");
                cx.simulate_click(at, Modifiers::default());
                cx.run_until_parked();
                if index == CLOSE {
                    assert!(drive::closing(&shell, &mut cx), "{case}");
                } else {
                    assert_eq!(requested(&mut cx), [action], "{case}");
                    assert!(shell.read_with(&cx, card.1), "{case} stays open");
                }
            }
            shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
        }
    }
}

fn double_click(cx: &mut VisualTestContext, at: Point<Pixels>) {
    for click_count in [1, 2] {
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count,
            first_mouse: false,
        });
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
    }
}

#[gpui::test]
fn above_a_card_the_rest_of_the_header_is_bare_title_bar(cx: &mut TestAppContext) {
    for window in [(1280., 800.), (640., 400.)] {
        for card in CARDS {
            let case = format!("{window:?} {}", card.0);
            let (shell, mut cx) = carded(cx, window, card);
            let view = shell.read_with(&cx, |shell, _| shell.view);
            // Grid and the path both wait: a click there neither switches the view nor closes the card.
            let grid = bounds_of(&shell, &mut cx, 7).center();
            let path = point(bounds_of(&shell, &mut cx, 1).right() + px(24.), grid.y);
            for at in [grid, path] {
                cx.simulate_mouse_move(at, None, Modifiers::default());
                cx.simulate_click(at, Modifiers::default());
                cx.run_until_parked();
                draw(&mut cx);
                assert!(shell.read_with(&cx, card.1), "{case} stays open");
                assert_eq!(shell.read_with(&cx, |shell, _| shell.view), view, "{case}");
                assert!(requested(&mut cx).is_empty(), "{case}");
                double_click(&mut cx, at);
                assert_eq!(requested(&mut cx), ["toggleMaximize"], "{case}");
                assert!(shell.read_with(&cx, card.1), "{case} stays open");
            }
            shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
        }
    }
}

#[gpui::test]
fn a_card_stays_below_the_title_bar_and_fills_the_window_without_one(cx: &mut TestAppContext) {
    for (keys, selector) in [("ctrl-,", "settings"), ("ctrl-shift-p", "sheet-card")] {
        let card = CARDS.into_iter().find(|(own, _)| *own == keys).unwrap();
        let (shell, mut cx) = carded(cx, (640., 400.), card);
        let band = bounds_of(&shell, &mut cx, CLOSE).bottom();
        let top = |cx: &mut VisualTestContext| match selector {
            "settings" => {
                shell.read_with(cx, |shell, _| shell.settings.cover.card().unwrap().top())
            }
            _ => cx.debug_bounds("sheet-card").unwrap().top(),
        };
        let below = top(&mut cx);
        assert!(
            below > band,
            "{keys}: the card at {below} meets the header to {band}"
        );
        decorate(&mut cx, Decorations::Server);
        let above = top(&mut cx);
        assert!(
            above < below,
            "{keys}: a desktop titlebar gives the room back"
        );
        // There the toolbar lies under the card's scrim, and a press on it closes the card as before.
        cx.simulate_click(point(px(2.), px(2.)), Modifiers::default());
        cx.run_until_parked();
        assert!(!shell.read_with(&cx, card.1), "{keys}");
        shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
    }
}
