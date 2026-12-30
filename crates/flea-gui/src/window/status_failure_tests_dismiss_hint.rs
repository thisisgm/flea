use super::*;

#[gpui::test]
fn u05_long_errors_reserve_the_entire_dismiss_hint_in_a_narrow_lane(cx: &mut TestAppContext) {
    use flea::ui_logic_status_feedback::status::Hint;
    let handle = open(cx);
    cx.platform()
        .window(handle.into())
        .unwrap()
        .simulate_resize(gpui::size(gpui::px(600.), gpui::px(400.)));
    frame(cx, handle);
    handle
        .update(cx, |shell, _, cx| {
            shell.status_messages(cx, |m, now| {
                m.say(&"failure ".repeat(200), true, "", Hint::None, now)
            });
        })
        .unwrap();
    frame(cx, handle);
    let footer = json(cx, handle, "statusFooterState");
    let hint = footer.get("secondary").unwrap();
    let lane = footer.get("lane").unwrap();
    let n = |value: &flea::jsondoc::Json, key| value.get(key).unwrap().as_f64().unwrap();
    assert_eq!(hint.get("text").unwrap().as_str(), Some(" · esc dismisses"));
    assert!(n(hint, "width") >= n(hint, "implicitWidth") - 1.);
    assert!(n(hint, "x") >= n(lane, "x"));
    assert!(n(hint, "x") + n(hint, "width") <= n(lane, "x") + n(lane, "width") + 1.);
}
