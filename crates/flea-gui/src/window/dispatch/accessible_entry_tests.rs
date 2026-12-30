use super::{close, draw, ready_root};
use crate::accessibility::text::tests::focused_entry;
use gpui::TestAppContext;

#[gpui::test]
fn accessibility_tracks_the_inline_name_path_and_queries(cx: &mut TestAppContext) {
    for (key, initial) in [
        ("f2", "notes.txt"),
        ("ctrl-l", "/files/"),
        ("ctrl-f", ""),
        ("/", ""),
    ] {
        let (shell, mut cx, _lines) = ready_root(cx, "default");
        cx.simulate_accessibility_activation();
        cx.simulate_keystrokes(key);
        draw(&mut cx);
        focused_entry(&mut cx, Some(initial));
        if !initial.is_empty() {
            cx.simulate_keystrokes("ctrl-a");
        }
        cx.simulate_input("résumé");
        draw(&mut cx);
        focused_entry(&mut cx, Some("résumé"));
        close(&shell, &mut cx);
    }
}

#[gpui::test]
fn accessibility_reaches_the_filter_after_closing_search(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines) = ready_root(cx, "default");
    cx.simulate_accessibility_activation();
    cx.simulate_keystrokes("ctrl-f");
    draw(&mut cx);
    focused_entry(&mut cx, Some(""));
    cx.simulate_keystrokes("escape");
    draw(&mut cx);
    cx.simulate_keystrokes("/");
    draw(&mut cx);
    focused_entry(&mut cx, Some(""));
    cx.simulate_input("draft");
    draw(&mut cx);
    focused_entry(&mut cx, Some("draft"));
    close(&shell, &mut cx);
}
