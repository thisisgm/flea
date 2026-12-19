//! The Icon set menu: Enter, Space or a click opens Flea's menu card on the row's right rail with the saved set
//! checked; keys, letters, the pointer and the wheel move and pick; Escape or a press outside close it.
use super::choice_tests::{draw, drawn, index_of, opened_from, plugin_from, EXAMPLE, PRESET};
use super::page_tests::{go, Recorder};
use super::view::PluginsPane;
use flea::ui_logic_plugin_settings::wire::Plugin;
use gpui::{
    point, px, Entity, Modifiers, ScrollDelta, ScrollEvent, TestAppContext, TouchPhase,
    VisualTestContext,
};
use std::rc::Rc;

const SETS: [&str; 13] = [
    "Automatic",
    "App icons",
    "Papercraft",
    "Adwaita",
    "Breeze",
    "Colloid",
    "Gruvbox Plus",
    "Kora",
    "Nordzy",
    "Papirus",
    "Tela",
    "WhiteSur",
    "Yaru",
];

type Opened<'a> = (Entity<PluginsPane>, Rc<Recorder>, &'a mut VisualTestContext);

// The Icons page at the board width and the given height, with the cursor on Icon set.
pub(super) fn focused(cx: &mut TestAppContext, plugin: Plugin, height: f32) -> Opened<'_> {
    let (pane, wire, cx) = opened_from(cx, plugin, 462., height);
    cx.update(|_, cx| pane.update(cx, |pane, _| go(&mut pane.page, &wire, PRESET)));
    draw(cx);
    (pane, wire, cx)
}

pub(super) fn saved(preset: &str) -> Plugin {
    plugin_from(EXAMPLE, Some(&format!(r#"{{"preset":"{preset}"}}"#)))
}

pub(super) fn state(
    pane: &Entity<PluginsPane>,
    cx: &mut VisualTestContext,
) -> Option<(Vec<String>, Option<usize>)> {
    pane.read_with(cx, |pane, _| pane.menu_state())
}

fn cursor(pane: &Entity<PluginsPane>, cx: &mut VisualTestContext) -> Option<usize> {
    state(pane, cx).and_then(|(_, at)| at)
}

pub(super) fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    draw(cx);
}

pub(super) fn sent(wire: &Recorder) -> usize {
    wire.lines.borrow().len()
}

#[gpui::test]
fn enter_opens_the_sets_in_order_with_the_saved_one_checked(cx: &mut TestAppContext) {
    let (pane, wire, cx) = focused(cx, saved("papirus"), 1400.);
    let before = sent(&wire);
    keys(cx, "enter");
    let (labels, at) = state(&pane, cx).expect("Enter opens the menu");
    assert_eq!(labels, SETS);
    assert_eq!(at, Some(9), "the cursor starts on the saved set");
    let checks: Vec<_> = pane.read_with(cx, |pane, _| {
        let menu = pane.menu.menu.borrow();
        let card = menu.card.as_ref().expect("the card is open");
        card.entries.iter().map(|entry| entry.check).collect()
    });
    let want: Vec<_> = (0..13).map(|n| Some(n == 9)).collect();
    assert_eq!(checks, want, "only the saved set is checked");
    assert_eq!(sent(&wire), before, "opening sends nothing");
}

#[gpui::test]
fn arrows_home_and_end_move_and_enter_picks_once(cx: &mut TestAppContext) {
    let (pane, wire, cx) = focused(cx, saved("auto"), 1400.);
    let preset = index_of(&pane, cx, PRESET);
    keys(cx, "enter");
    assert_eq!(cursor(&pane, cx), Some(0));
    keys(cx, "down down");
    assert_eq!(cursor(&pane, cx), Some(2));
    keys(cx, "up");
    assert_eq!(cursor(&pane, cx), Some(1));
    keys(cx, "end");
    assert_eq!(cursor(&pane, cx), Some(12));
    keys(cx, "home");
    assert_eq!(cursor(&pane, cx), Some(0));
    keys(cx, "tab tab");
    assert_eq!(
        cursor(&pane, cx),
        Some(2),
        "Tab walks the options while the menu shows"
    );
    keys(cx, "shift-tab");
    assert_eq!(cursor(&pane, cx), Some(1));
    keys(cx, "down");
    let before = sent(&wire);
    keys(cx, "enter");
    assert_eq!(sent(&wire), before + 1, "one pick is sent");
    assert!(
        wire.last()
            .ends_with(r#""key":"preset","value":"papercraft"}"#),
        "{}",
        wire.last()
    );
    assert!(state(&pane, cx).is_none(), "a pick closes the menu");
    assert_eq!(
        pane.read_with(cx, |pane, _| pane.page().cursor()),
        Some(preset),
        "the keys return to Icon set"
    );
}

#[gpui::test]
fn escape_closes_without_a_pick_and_the_saved_set_sends_nothing(cx: &mut TestAppContext) {
    let (pane, wire, cx) = focused(cx, saved("auto"), 1400.);
    let preset = index_of(&pane, cx, PRESET);
    let before = sent(&wire);
    keys(cx, "space");
    assert!(state(&pane, cx).is_some(), "Space opens the menu");
    keys(cx, "down down escape");
    assert!(state(&pane, cx).is_none(), "Escape closes the menu");
    assert_eq!(sent(&wire), before, "Escape picks nothing");
    assert_eq!(
        pane.read_with(cx, |pane, _| pane.page().cursor()),
        Some(preset)
    );
    keys(cx, "space");
    assert_eq!(
        cursor(&pane, cx),
        Some(0),
        "a reopened menu starts on the saved set again"
    );
    keys(cx, "enter");
    assert!(state(&pane, cx).is_none());
    assert_eq!(sent(&wire), before, "picking the saved set sends nothing");
}

#[gpui::test]
fn a_letter_jumps_to_the_next_set_that_starts_with_it(cx: &mut TestAppContext) {
    let (pane, wire, cx) = focused(cx, saved("auto"), 1400.);
    let before = sent(&wire);
    keys(cx, "enter");
    keys(cx, "p");
    assert_eq!(cursor(&pane, cx), Some(2), "p finds Papercraft");
    keys(cx, "p");
    assert_eq!(cursor(&pane, cx), Some(9), "p again finds Papirus");
    keys(cx, "p");
    assert_eq!(cursor(&pane, cx), Some(2), "the search wraps");
    keys(cx, "y");
    assert_eq!(cursor(&pane, cx), Some(12), "y finds Yaru");
    assert!(state(&pane, cx).is_some(), "letters keep the menu open");
    assert_eq!(sent(&wire), before, "letters pick nothing");
}

#[gpui::test]
fn a_click_opens_the_menu_and_a_click_on_a_set_picks_it(cx: &mut TestAppContext) {
    let (pane, wire, cx) = focused(cx, saved("auto"), 1400.);
    let index = index_of(&pane, cx, PRESET);
    let trigger = drawn(&pane, cx, &format!("trigger:{index}")).expect("the pick is drawn");
    cx.simulate_click(trigger.center(), Modifiers::none());
    draw(cx);
    assert!(
        state(&pane, cx).is_some(),
        "a click on the pick opens the menu"
    );
    let (x, y) = pane.read_with(cx, |pane, _| {
        let menu = pane.menu.menu.borrow();
        let card = menu.card.as_ref().expect("the card is open");
        (
            card.frame.x + card.frame.w / 2.,
            card.row_screen_top(4) + 4.,
        )
    });
    cx.simulate_click(point(px(x), px(y)), Modifiers::none());
    draw(cx);
    assert!(
        wire.last().ends_with(r#""key":"preset","value":"breeze"}"#),
        "{}",
        wire.last()
    );
    assert!(state(&pane, cx).is_none(), "a picked set closes the menu");
}

#[gpui::test]
fn the_wheel_moves_the_highlight_and_a_press_outside_closes(cx: &mut TestAppContext) {
    let (pane, wire, cx) = focused(cx, saved("auto"), 1400.);
    let before = sent(&wire);
    keys(cx, "enter");
    let frame = pane
        .read_with(cx, |pane, _| pane.menu_frame())
        .expect("the card is open");
    cx.simulate_event(ScrollEvent {
        position: point(px(frame.x + frame.w / 2.), px(frame.y + frame.h / 2.)),
        // The platform reports one wheel notch as three lines.
        delta: ScrollDelta::Lines(point(0., -3.)),
        touch_phase: TouchPhase::Moved,
        ..Default::default()
    });
    draw(cx);
    assert_eq!(
        cursor(&pane, cx),
        Some(1),
        "one notch down steps one set down"
    );
    cx.simulate_click(point(px(frame.x - 40.), px(4.)), Modifiers::none());
    draw(cx);
    assert!(
        state(&pane, cx).is_none(),
        "a press outside closes the menu"
    );
    assert_eq!(sent(&wire), before, "closing picks nothing");
}

// The card's right edge on the trigger's right rail, its top on the row's bottom, with strictly square corners at
// Sharp 0 and the compositor's radius otherwise; the open trigger's wash follows the same corners.
#[gpui::test]
fn the_card_hangs_from_the_rail_with_the_compositor_corners(cx: &mut TestAppContext) {
    let (pane, _, cx) = focused(cx, saved("auto"), 1400.);
    let index = index_of(&pane, cx, PRESET);
    let trigger = drawn(&pane, cx, &format!("trigger:{index}")).expect("the pick is drawn");
    // A quad that wraps the pick closely: wider than it by its padding alone, so the row's own ground is not it.
    let washed = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            let factor = window.scale_factor();
            let (inner, outer) = (trigger.scale(factor), trigger.dilate(px(20.)).scale(factor));
            window
                .painted_quads()
                .into_iter()
                .find(|q| {
                    q.bounds.left() < inner.left()
                        && q.bounds.left() > outer.left()
                        && q.bounds.right() > inner.right()
                        && q.bounds.right() < outer.right()
                })
                .map(|q| q.corner_radii.top_left)
        })
    };
    assert_eq!(washed(cx), None, "the pick draws no ground at rest");
    keys(cx, "enter");
    // The card fades in before its frame paints.
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    draw(cx);
    let row = drawn(&pane, cx, &format!("row:{PRESET}")).expect("the row is drawn");
    for radius in [0., 8.] {
        cx.update(|_, cx| pane.update(cx, |pane, cx| pane.set_tokens(pane.tokens(), radius, cx)));
        draw(cx);
        let frame = pane
            .read_with(cx, |pane, _| pane.menu_frame())
            .expect("the card stays open");
        assert!(
            (frame.x + frame.w - f32::from(trigger.right())).abs() < 1.,
            "the card ends on the rail: {frame:?} against {trigger:?}"
        );
        assert!(
            (frame.y - f32::from(row.bottom())).abs() < 1.,
            "the card hangs from the row: {frame:?} under {row:?}"
        );
        let corner = cx.update(|window, _| {
            let factor = window.scale_factor();
            let bounds = gpui::Bounds::new(
                point(px(frame.x), px(frame.y)),
                gpui::size(px(frame.w), px(frame.h)),
            )
            .scale(factor);
            let quad = window
                .painted_quads()
                .into_iter()
                .find(|quad| quad.bounds == bounds)
                .expect("the card paints its frame");
            (quad.corner_radii.top_left, px(radius).scale(factor))
        });
        assert_eq!(corner.0, corner.1, "the card's corners at radius {radius}");
        let inner = super::recipe::corners(radius).1;
        let wash = washed(cx).expect("the open pick draws a quiet wash");
        let want = cx.update(|window, _| px(inner).scale(window.scale_factor()));
        assert_eq!(wash, want, "the wash's corners at radius {radius}");
    }
}

// With no room under the row, the card rises so its bottom meets the row's top.
#[gpui::test]
fn the_card_rises_above_a_row_near_the_window_bottom(cx: &mut TestAppContext) {
    let fields: Vec<String> = (0..12)
        .map(|n| {
            format!(
                r#"{{"key": "f{n}", "label": "Field {n}", "type": "string", "defaultValue": ""}},"#
            )
        })
        .collect();
    let text = EXAMPLE.replacen(
        r#""schema": ["#,
        &format!(r#""schema": [{}"#, fields.concat()),
        1,
    );
    assert_ne!(text, EXAMPLE);
    let (pane, _, cx) = focused(cx, plugin_from(&text, None), 760.);
    keys(cx, "enter");
    let row = drawn(&pane, cx, &format!("row:{PRESET}")).expect("the row is drawn");
    let frame = pane
        .read_with(cx, |pane, _| pane.menu_frame())
        .expect("the card is open");
    assert!(
        f32::from(row.bottom()) + frame.h > 760.,
        "the card does not fit under {row:?}"
    );
    assert!(
        (frame.y + frame.h - f32::from(row.top())).abs() < 1.,
        "the card {frame:?} rises to the row {row:?}"
    );
}

#[gpui::test]
fn a_plugin_that_is_off_opens_no_menu(cx: &mut TestAppContext) {
    let mut plugin = saved("auto");
    plugin.enabled = false;
    let (pane, wire, cx) = opened_from(cx, plugin, 462., 1400.);
    let index = index_of(&pane, cx, PRESET);
    let before = sent(&wire);
    let trigger = drawn(&pane, cx, &format!("trigger:{index}")).expect("the pick is drawn");
    cx.simulate_click(trigger.center(), Modifiers::none());
    draw(cx);
    assert!(
        state(&pane, cx).is_none(),
        "an unavailable row opens nothing"
    );
    assert_eq!(sent(&wire), before);
}

#[gpui::test]
fn an_open_menu_closes_when_the_viewport_shrinks_or_grows(cx: &mut TestAppContext) {
    let (pane, wire, cx) = focused(cx, saved("auto"), 1400.);
    let before = sent(&wire);
    for width in [360., 620.] {
        keys(cx, "enter");
        assert!(state(&pane, cx).is_some());
        cx.simulate_resize(gpui::size(px(width), px(1200.)));
        draw(cx);
        assert!(state(&pane, cx).is_none());
        assert!(cx.debug_bounds("plugins-choice-menu").is_none());
    }
    assert_eq!(sent(&wire), before);
}

#[gpui::test]
fn losing_pane_input_dismisses_the_open_menu(cx: &mut TestAppContext) {
    let (pane, wire, cx) = focused(cx, saved("auto"), 1400.);
    let before = sent(&wire);
    keys(cx, "enter");
    assert!(state(&pane, cx).is_some());
    pane.update(cx, |pane, cx| {
        pane.mounted_input_focus(
            pane.focus_handle().clone(),
            false,
            pane.input_typeface.clone(),
        );
        cx.notify();
    });
    draw(cx);
    assert!(state(&pane, cx).is_none());
    assert!(cx.debug_bounds("plugins-choice-menu").is_none());
    assert_eq!(sent(&wire), before);
}
