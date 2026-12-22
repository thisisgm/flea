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
