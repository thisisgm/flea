//! #880: an overflowing places rail scrolls its keyboard row into view and otherwise stays where the wheel left it.
use super::tests::fixture::{fixture, Fixture};
use gpui::{point, px, size, Bounds, Pixels, TestAppContext};

const PLACES: usize = 40;
const INSET: f32 = 7.;

// Recent and Home stand around `count` favourites, all through the rail's own rebuild.
fn places(f: &mut Fixture, count: usize) {
    let rows: Vec<String> = (0..count)
        .map(|at| format!(r#"{{"label":"Place {at}","path":"/place/{at}"}}"#))
        .collect();
    let state = format!(r#"{{"places":{{"favourites":[{}]}}}}"#, rows.join(","));
    let state = flea::jsondoc::parse(&state).unwrap();
    f.update(|picker, cx| picker.rail_favourites(&state, cx));
    f.cx.run_until_parked_with_frame();
}

fn overflowing(cx: &mut TestAppContext) -> Fixture {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.simulate_resize(size(px(900.), px(500.)));
    places(&mut f, PLACES);
    assert_eq!(f.read(|picker| picker.rail.entries.len()), PLACES + 2);
    f
}

fn focus(f: &mut Fixture, rail: bool) {
    let handle = f.read(|picker| {
        if rail {
            picker.rail.focus.clone()
        } else {
            picker.focus.clone()
        }
    });
    f.cx.update(|window, cx| window.focus(&handle, cx));
    f.cx.run_until_parked();
}

fn press(f: &mut Fixture, keys: &str) {
    f.cx.simulate_keystrokes(keys);
    f.cx.run_until_parked_with_frame();
}

fn wheel(f: &mut Fixture, delta: f32) {
    let position = rail(f).center();
    f.cx.simulate_event(gpui::ScrollEvent {
        position,
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(delta))),
        modifiers: gpui::Modifiers::none(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
    f.cx.run_until_parked_with_frame();
}

fn rail(f: &mut Fixture) -> Bounds<Pixels> {
    f.cx.debug_bounds("picker-rail").unwrap()
}

fn row(f: &mut Fixture, index: usize) -> Bounds<Pixels> {
    let id: &'static str = format!("picker-rail-row-{index}").leak();
    f.cx.debug_bounds(id).unwrap()
}

fn offset(f: &mut Fixture) -> f32 {
    f.read(|picker| f32::from(picker.rail.scroll.offset().y))
}

fn cursor(f: &mut Fixture) -> usize {
    f.read(|picker| picker.rail.cursor)
}

fn shown(f: &mut Fixture, index: usize) -> bool {
    let (rail, row) = (rail(f), row(f, index));
    row.top() >= rail.top() - px(0.5) && row.bottom() <= rail.bottom() + px(0.5)
}

fn near(left: Pixels, right: Pixels) -> bool {
    (f32::from(left) - f32::from(right)).abs() < 0.5
}

#[gpui::test]
fn rail880_stepping_past_either_edge_keeps_the_cursor_row_in_view(cx: &mut TestAppContext) {
    let mut f = overflowing(cx);
    let last = PLACES + 1;
    assert!(!shown(&mut f, last), "the places overflow the rail");
    focus(&mut f, true);
    let mut before = offset(&mut f);
    assert_eq!(before, 0.);
    for at in 1..=last {
        press(&mut f, if at % 2 == 0 { "down" } else { "j" });
        assert_eq!(cursor(&mut f), at);
        assert!(shown(&mut f, at), "row {at} is in view on the way down");
        let now = offset(&mut f);
        // A moved rail stops with exactly the cursor's row on its bottom edge, so no other child was scrolled to.
        if now != before {
            assert!(now < before);
            let (rail, row) = (rail(&mut f), row(&mut f, at));
            assert!(near(row.bottom(), rail.bottom()), "row {at}: {row:?}");
        }
        before = now;
    }
    assert!(before < 0., "the rail scrolled");
    for at in (0..last).rev() {
        press(&mut f, if at % 2 == 0 { "up" } else { "k" });
        assert_eq!(cursor(&mut f), at);
        assert!(shown(&mut f, at), "row {at} is in view on the way up");
    }
    assert_eq!(offset(&mut f), 0.);
    let (rail, first) = (rail(&mut f), row(&mut f, 0));
    assert!(near(first.top(), rail.top() + px(INSET)), "{first:?}");
}

#[gpui::test]
fn rail880_end_and_home_jump_with_the_rail(cx: &mut TestAppContext) {
    let mut f = overflowing(cx);
    focus(&mut f, true);
    press(&mut f, "end");
    assert_eq!(cursor(&mut f), PLACES + 1);
    assert!(shown(&mut f, PLACES + 1));
    press(&mut f, "home");
    assert_eq!((cursor(&mut f), offset(&mut f)), (0, 0.));
    // Both moves before one frame: the later one wins.
    f.update(|picker, cx| {
        picker.rail.cursor = PLACES + 1;
        picker.rail.reveal_cursor();
        picker.rail.cursor = 0;
        picker.rail.reveal_cursor();
        cx.notify();
    });
    f.cx.run_until_parked();
    assert_eq!(offset(&mut f), 0.);
}

#[gpui::test]
fn rail880_the_wheel_moves_freely_until_the_next_key(cx: &mut TestAppContext) {
    let mut f = overflowing(cx);
    focus(&mut f, true);
    press(&mut f, "down");
    wheel(&mut f, -600.);
    let wheeled = offset(&mut f);
    assert_eq!(wheeled, -600., "the wheel scrolls past the cursor");
    assert!(!shown(&mut f, 1));
    f.update(|_, cx| cx.notify());
    f.cx.run_until_parked();
    places(&mut f, PLACES);
    assert_eq!(
        offset(&mut f),
        wheeled,
        "a redraw and a refresh leave it alone"
    );
    press(&mut f, "down");
    assert!(shown(&mut f, 2), "the next key brings its row back");
    press(&mut f, "end");
    wheel(&mut f, 5000.);
    assert_eq!(offset(&mut f), 0.);
    press(&mut f, "down");
    assert!(
        shown(&mut f, PLACES + 1),
        "a key at the end still brings the last row back"
    );
}

#[gpui::test]
fn rail880_focus_returning_to_the_rail_shows_its_cursor(cx: &mut TestAppContext) {
    let mut f = overflowing(cx);
    focus(&mut f, true);
    press(&mut f, "end");
    focus(&mut f, false);
    wheel(&mut f, 5000.);
    assert!(!shown(&mut f, PLACES + 1));
    assert_eq!(offset(&mut f), 0., "the files hold the keyboard");
    press(&mut f, "shift-tab");
    assert_eq!(
        f.read(|picker| picker.chrome.focused),
        Some("picker-rail"),
        "Shift+Tab steps from the files to the rail"
    );
    assert!(shown(&mut f, PLACES + 1));
}

#[gpui::test]
fn rail880_a_refresh_that_clamps_the_cursor_shows_it_only_to_the_keyboard(cx: &mut TestAppContext) {
    let mut f = overflowing(cx);
    for focused in [true, false] {
        places(&mut f, PLACES);
        focus(&mut f, true);
        press(&mut f, "end");
        focus(&mut f, focused);
        wheel(&mut f, 5000.);
        assert_eq!(offset(&mut f), 0.);
        places(&mut f, PLACES - 10);
        let last = PLACES - 9;
        assert_eq!(cursor(&mut f), last, "the cursor clamps to the last place");
        assert_eq!(shown(&mut f, last), focused);
        assert_eq!(offset(&mut f) == 0., !focused);
    }
}
