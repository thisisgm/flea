use super::*;

#[gpui::test]
fn a_digit_in_the_open_row_menu_tags_the_row(cx: &mut gpui::TestAppContext) {
    let (shell, mut cx) = on_notes(cx);
    cx.simulate_keystrokes("m");
    tags_answer(&shell, &mut cx, &[FILE]);
    sent();
    cx.simulate_keystrokes("1");
    settle(&mut cx);
    assert_ne!(status(&shell, &mut cx), UNAVAILABLE);
    assert_ne!(read(&shell, &mut cx, "lastMessage", &[]), UNAVAILABLE);
    validated(&shell, &mut cx, "tags:tag1", &["/files/notes.txt"]);
    let lines = sent_json();
    let settags = lines
        .iter()
        .find(|line| line.get("c").and_then(Json::as_str) == Some("settags"))
        .unwrap_or_else(|| panic!("no settags sent: {lines:?}"));
    assert_eq!(settags.get("tag").and_then(Json::as_str), Some("Red"));
    assert_ne!(read(&shell, &mut cx, "lastMessage", &[]), UNAVAILABLE);
    assert!(
        shell.read_with(&cx, |shell, _| shell.menu_opened()),
        "the menu stays open, as v0.3.12 keeps it"
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
