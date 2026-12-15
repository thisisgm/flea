//! Every menu host shares one press and one scroll contract: only the left button chooses, a notch down steps one row down.
use super::super::super::lines::Env;
use super::super::super::tests::{window, with, WIDE};
use super::super::{Face, Menu, Outcome};
use crate::input::PLATFORM_SCROLL_GAIN;
use flea::ui_logic_context_menus::{fit, Entry, Text};
use gpui::{
    point, px, Modifiers, MouseButton, MouseDownEvent, ScrollDelta, ScrollEvent, ScrollSource,
    TestAppContext, TouchPhase, Window,
};

fn open(menu: &mut Menu, env: &Env, window: &Window) {
    let entries = (0..12)
        .map(|index| {
            let action = format!("row:{index}");
            let mut entry = Entry::leaf(action.clone(), Text::Data(format!("Row {index}")));
            entry.action = action.into();
            entry
        })
        .collect();
    let work = fit::Rect { h: 600., ..WIDE };
    menu.open(Face::File, entries, (40., 40.), work, "a", env, window);
}

fn row_point(menu: &Menu, row: usize) -> (f32, f32) {
    let card = menu.card.as_ref().expect("the card is open");
    (card.frame.x + 20., card.row_screen_top(row) + 8.)
}

fn press(at: (f32, f32), button: MouseButton) -> MouseDownEvent {
    MouseDownEvent {
        button,
        position: point(px(at.0), px(at.1)),
        modifiers: Modifiers::none(),
        click_count: 1,
        first_mouse: false,
    }
}

fn scroll(at: (f32, f32), delta: ScrollDelta, phase: TouchPhase) -> ScrollEvent {
    ScrollEvent {
        position: point(px(at.0), px(at.1)),
        delta,
        modifiers: Modifiers::none(),
        touch_phase: phase,
        source: ScrollSource::Pointer,
    }
}

fn cursor(menu: &Menu) -> Option<usize> {
    menu.card.as_ref().and_then(|card| card.cursor)
}

#[gpui::test]
fn a_right_press_on_a_row_closes_without_choosing(cx: &mut TestAppContext) {
    let (handle, _) = window(cx);
    with(cx, handle, |menu, env, window| {
        for button in [MouseButton::Right, MouseButton::Middle] {
            open(menu, env, window);
            let at = row_point(menu, 3);
            menu.pointer_moved(at.0, at.1, env, window);
            let outcome = menu.press(&press(at, button), None, "a", env, window);
            assert_eq!(outcome, Outcome::Closed, "{button:?} only dismisses");
            assert!(!menu.opened());
        }
        open(menu, env, window);
        let at = row_point(menu, 3);
        let outcome = menu.press(&press(at, MouseButton::Left), None, "a", env, window);
        assert!(
            matches!(&outcome, Outcome::Fire { action, .. } if action == "row:3"),
            "the left button chooses the row, got {outcome:?}"
        );
    });
}

#[gpui::test]
fn one_wheel_notch_down_steps_one_row_down(cx: &mut TestAppContext) {
    let (handle, _) = window(cx);
    with(cx, handle, |menu, env, window| {
        open(menu, env, window);
        let at = row_point(menu, 4);
        menu.card.as_mut().expect("the card is open").cursor = Some(4);
        let notch = PLATFORM_SCROLL_GAIN;
        for (lines, expected) in [(-notch, 5), (-notch, 6), (notch, 5)] {
            let event = scroll(at, ScrollDelta::Lines(point(0., lines)), TouchPhase::Moved);
            assert_eq!(menu.scroll(&event), Outcome::Redraw);
            assert_eq!(cursor(menu), Some(expected), "lines {lines}");
        }
    });
}

#[gpui::test]
fn one_row_of_touchpad_travel_down_steps_one_row_down(cx: &mut TestAppContext) {
    let (handle, _) = window(cx);
    with(cx, handle, |menu, env, window| {
        open(menu, env, window);
        let at = row_point(menu, 4);
        menu.card.as_mut().expect("the card is open").cursor = Some(4);
        let row = menu
            .card
            .as_ref()
            .expect("the card is open")
            .built
            .metrics
            .row as f32;
        let travel = row * PLATFORM_SCROLL_GAIN;
        let down = |phase| scroll(at, ScrollDelta::Pixels(point(px(0.), px(-travel))), phase);
        assert_eq!(menu.scroll(&down(TouchPhase::Started)), Outcome::Redraw);
        assert_eq!(cursor(menu), Some(5));
        assert_eq!(menu.scroll(&down(TouchPhase::Moved)), Outcome::Redraw);
        assert_eq!(cursor(menu), Some(6));
        let half = scroll(
            at,
            ScrollDelta::Pixels(point(px(0.), px(travel / 2.))),
            TouchPhase::Moved,
        );
        assert_eq!(menu.scroll(&half), Outcome::Nothing, "half a row stays put");
        assert_eq!(cursor(menu), Some(6));
    });
}
