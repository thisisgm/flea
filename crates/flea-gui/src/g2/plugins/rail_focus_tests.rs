use super::rail_place_fixture::*;
use gpui::TestAppContext;
use std::time::Duration;

#[gpui::test]
fn plugin_rail_sections_pause_while_the_window_is_inactive_and_catch_up_on_return(
    cx: &mut TestAppContext,
) {
    let (mut fixture, shell, cx) = Fixture::open("syncthing", cx);
    fixture.pump(cx);
    frame(cx);
    shell.update(cx, |s, cx| s.plugin_rail_focus(false, cx));
    let before = fixture.count("section");
    for _ in 0..4 {
        cx.executor().advance_clock(Duration::from_secs(30));
        fixture.pump(cx);
        frame(cx);
    }
    assert_eq!(
        fixture.count("section"),
        before,
        "no section asked while inactive"
    );
    shell.read_with(cx, |s, _| assert!(s.plugins.rail.timer.is_none()));
    shell.update(cx, |s, cx| s.plugin_rail_focus(true, cx));
    fixture.pump(cx);
    assert_eq!(
        fixture.count("section"),
        before + 1,
        "a stale section is asked once on return"
    );
}
