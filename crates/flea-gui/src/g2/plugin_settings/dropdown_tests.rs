//! The Icon set menu: Enter, Space or a click opens Flea's menu card on the row's right rail with the saved set
//! checked; keys, letters, the pointer and the wheel move and pick; Escape or a press outside close it.
mod placement;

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

fn accent_edges(cx: &mut VisualTestContext, expected: usize) {
    let (scale, quads) = crate::presentation::frame_gate::capture(cx);
    let edges = quads.iter().filter(|quad| {
        quad.bounds.size.width == px(2.).scale(scale)
            && quad.bounds.size.height >= px(20.).scale(scale)
            && quad.background.as_solid().is_some_and(|ink| ink.s >= 0.2)
    });
    assert_eq!(edges.count(), expected);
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
    accent_edges(cx, 1);
    keys(cx, "down");
    accent_edges(cx, 1);
    cx.deactivate_window();
    accent_edges(cx, 0);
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
    accent_edges(cx, 1);
    keys(cx, "down down");
    accent_edges(cx, 1);
    keys(cx, "escape");
    accent_edges(cx, 1);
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
    cx.deactivate_window();
    accent_edges(cx, 0);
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

#[gpui::test]
fn live_title_band_change_closes_plugin_dropdown_in_one_frame(cx: &mut TestAppContext) {
    use crate::window::{
        dispatch::test_shell::land,
        title_band::band,
        window_controls::tests::{decorate, mounted, CLIENT},
    };
    use gpui::{size, AppContext, Decorations, TextStyle};

    let (shell, cx) = mounted(
        cx,
        r#""windowControls":"always","textSize":{"mode":14}"#,
        "list",
    );
    land(&shell, cx, "/files", Vec::new(), 1);
    let viewport = size(px(1100.), px(700.));
    cx.simulate_resize(viewport);
    decorate(cx, Decorations::Server);
    let wire = Rc::new(Recorder::default());
    let pane = shell.update_in(cx, |shell, window, cx| {
        shell.open_settings(window, cx);
        let pane = cx.new(|cx| {
            let theme = crate::palette::Theme::default();
            let palette = crate::list::Palette::inherited(&TextStyle::default(), theme);
            let tokens = super::seam::Tokens::on_surface(&palette, theme);
            PluginsPane::new(super::page_tests::english(), wire.clone(), tokens, 0., cx)
        });
        pane.update(cx, |pane, cx| {
            pane.receive(
                &super::page_tests::listing(wire.last_id(), vec![saved("papirus")]),
                cx,
            );
            pane.open_at("example.file-icons", PRESET, cx);
        });
        shell.settings.plugins.pane = Some(pane.clone());
        let settings = shell.settings.panel.as_ref().unwrap();
        settings.update(cx, |view, cx| {
            view.panel.show_section("plugins");
            view.panel.side = crate::g2::settings_pages::Side::Pane;
            view.plugins = Some(pane.clone());
            cx.notify();
        });
        window.focus(&pane.read(cx).focus_handle().clone(), cx);
        pane
    });
    draw(cx);
    let trigger = index_of(&pane, cx, PRESET);
    let requests = sent(&wire);
    for (decorations, height) in [(CLIENT, px(30.)), (Decorations::Server, px(0.))] {
        keys(cx, "enter");
        assert_eq!(cursor(&pane, cx), Some(9), "opens on the saved option");
        assert!(cx.debug_bounds("plugins-choice-menu").is_some());
        let handle = cx.update(|window, _| window.window_handle());
        cx.simulate_window_decorations_change(handle, decorations);
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert_eq!(window.viewport_size(), viewport);
            assert_eq!(band(window, cx), height);
            let pane = pane.read(cx);
            assert!(!pane.menu_shows(), "stale dropdown after {decorations:?}");
            assert_eq!(pane.page().cursor(), Some(trigger));
            assert!(pane.focus_handle().is_focused(window));
        });
        assert!(cx.debug_bounds("plugins-choice-menu").is_none());
        assert_eq!(sent(&wire), requests);
    }
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}
