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
        let (shell, cx, _lines) = ready_root(cx, "default");
        cx.simulate_accessibility_activation();
        cx.simulate_keystrokes(key);
        draw(cx);
        focused_entry(cx, Some(initial));
        if !initial.is_empty() {
            cx.simulate_keystrokes("ctrl-a");
        }
        cx.simulate_input("résumé");
        draw(cx);
        focused_entry(cx, Some("résumé"));
        close(&shell, cx);
    }
}

#[gpui::test]
fn accessibility_reaches_the_filter_after_closing_search(cx: &mut TestAppContext) {
    let (shell, cx, _lines) = ready_root(cx, "default");
    cx.simulate_accessibility_activation();
    cx.simulate_keystrokes("ctrl-f");
    draw(cx);
    focused_entry(cx, Some(""));
    cx.simulate_keystrokes("escape");
    draw(cx);
    cx.simulate_keystrokes("/");
    draw(cx);
    focused_entry(cx, Some(""));
    cx.simulate_input("draft");
    draw(cx);
    focused_entry(cx, Some("draft"));
    close(&shell, cx);
}
