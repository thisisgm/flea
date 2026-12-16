use super::*;
use gpui::TestAppContext;

fn data(text: &str) -> Json {
    flea::jsondoc::parse(text).unwrap()
}

#[gpui::test]
fn the_row_or_hyprland_turns_motion_off_and_both_on_restore_it(cx: &mut TestAppContext) {
    cx.update(|cx| {
        follow_settings(&data(r#"{"display":{"animations":true}}"#), cx);
        assert!(!cx.reduce_motion());
        follow_settings(&data(r#"{"display":{"animations":false}}"#), cx);
        assert!(cx.reduce_motion(), "unchecked Animations turns motion off");
        follow_hyprland(false, cx);
        follow_settings(&data(r#"{"display":{"animations":true}}"#), cx);
        assert!(cx.reduce_motion(), "Hyprland's switch off keeps it off");
        assert!(!hyprland_animates(cx));
        follow_hyprland(true, cx);
        assert!(!cx.reduce_motion());
        assert!(hyprland_animates(cx));
    });
}

#[gpui::test]
fn an_absent_row_animates_and_capture_holds_motion_off(cx: &mut TestAppContext) {
    cx.update(|cx| {
        follow_settings(&data("{}"), cx);
        assert!(
            !cx.reduce_motion(),
            "a document from before the row animates"
        );
        hold_for_capture(cx);
        follow_settings(&data(r#"{"display":{"animations":true}}"#), cx);
        assert!(cx.reduce_motion());
    });
}

#[gpui::test]
fn a_flag_a_test_set_directly_survives_an_unchanged_switch(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_reduce_motion(true);
        follow_settings(&data(r#"{"display":{"animations":true}}"#), cx);
        follow_hyprland(true, cx);
        assert!(
            cx.reduce_motion(),
            "the switch writes the flag only when it changes"
        );
    });
}
