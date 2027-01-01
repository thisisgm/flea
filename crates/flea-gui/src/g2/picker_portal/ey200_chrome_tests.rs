//! EY-200: the chooser's Up mark held for the press-and-hold interval is a long press, so its release never navigates.
use super::process::Line;
use super::tests::fixture::fixture;
use gpui::{Modifiers, MouseButton, TestAppContext};
use std::time::Duration;

// QStyleHints::mousePressAndHoldInterval, as path/tap.rs LONG_PRESS.
const LONG_PRESS: Duration = Duration::from_millis(800);

#[gpui::test]
fn ey200_chooser_up_held_past_the_long_press_interval_stays(cx: &mut TestAppContext) {
    for (held, location) in [
        (LONG_PRESS, "/d/sub"),
        (LONG_PRESS - Duration::from_millis(1), "/d"),
    ] {
        let mut f = fixture(cx, r#"{"folder":"/d/sub"}"#, None);
        f.listing.say(Line::Reply(
            r#"{"t":"listed","n":0,"path":"/d/sub"}"#.into(),
        ));
        f.cx.run_until_parked_with_frame();
        let at = f.cx.debug_bounds("picker-up").unwrap().center();
        f.cx.simulate_mouse_move(at, None, Modifiers::none());
        f.cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        f.cx.advance_clock(held);
        f.cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        f.cx.run_until_parked();
        assert_eq!(
            f.read(|picker| picker.listing.location.clone()),
            location,
            "held {held:?}"
        );
    }
}

#[gpui::test]
fn every_chooser_toolbar_button_shows_its_action_tooltip(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d/sub"}"#, None);
    f.listing.say(Line::Reply(
        r#"{"t":"listed","n":0,"path":"/d/sub"}"#.into(),
    ));
    f.cx.run_until_parked_with_frame();
    for (id, label, selector) in [
        ("picker-back", "Back", "flea-tip Back"),
        ("picker-up", "Parent folder", "flea-tip Parent folder"),
        ("picker-search", "Find", "flea-tip Find"),
        ("picker-filter", "Filter", "flea-tip Filter"),
        ("picker-list", "List view", "flea-tip List view"),
        ("picker-grid-view", "Grid view", "flea-tip Grid view"),
    ] {
        let control = f.cx.debug_bounds(id).unwrap();
        f.cx.simulate_mouse_move(control.center(), None, Modifiers::none());
        f.cx.advance_clock(Duration::from_millis(700));
        f.cx.run_until_parked_with_frame();
        let tip =
            f.cx.debug_bounds(selector)
                .unwrap_or_else(|| panic!("{id} shows {label}"));
        assert!(
            tip.top() >= control.bottom() && tip.top() <= control.bottom() + gpui::px(4.),
            "{id}: {tip:?} is below {control:?}"
        );
    }
}

#[gpui::test]
fn search_and_filter_fit_before_view_switches(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d/sub"}"#, None);
    f.listing.say(Line::Reply(
        r#"{"t":"listed","n":0,"path":"/d/sub"}"#.into(),
    ));
    f.listing.say(Line::Reply(
        r#"{"t":"rows","start":0,"rows":[],"listing":1}"#.into(),
    ));
    for width in [420., 560., 720., 1100.] {
        f.cx.simulate_resize(gpui::size(gpui::px(width), gpui::px(560.)));
        f.cx.run_until_parked_with_frame();
        let mut end = gpui::px(0.);
        for id in [
            "picker-path-slot",
            "picker-search",
            "picker-filter",
            "picker-list",
            "picker-grid-view",
        ] {
            let bounds = f.cx.debug_bounds(id).expect("toolbar control");
            assert!(
                end <= bounds.left() && bounds.right() <= gpui::px(width),
                "{id} at {width}"
            );
            end = bounds.right();
        }
    }
}
