use super::*;
use crate::g2::doc_preview::selection::selectable_text::assert_ltr_filename_glyphs_and_source_bytes;

#[gpui::test]
fn issue_719_selection_preview_copies_the_original_rtl_mark(cx: &mut TestAppContext) {
    assert_copied_filename(cx, "\u{5d0}\u{5d1}\u{200f}.txt", |_, _| {});
}

#[gpui::test]
fn issue_719_selection_preview_draws_sanitized_name_and_copies_original_rlo(
    cx: &mut TestAppContext,
) {
    assert_copied_filename(
        cx,
        "notes\u{202e}txt.sh",
        assert_ltr_filename_glyphs_and_source_bytes,
    );
}

fn assert_copied_filename(
    cx: &mut TestAppContext,
    name: &str,
    check_glyphs: impl FnOnce(&gpui::Window, &str),
) {
    let (shell, cx) = open(cx, "/files");
    crate::window::dispatch::test_shell::land(
        &shell,
        cx,
        "/files",
        vec![file(name, "text-x-generic", "Text", 0o100644)],
        1,
    );
    let asks = local(&shell, cx, "/files");
    meta(&shell, cx, &asks, r#","lines":1"#);
    pump(cx);
    cx.update(|window, _| check_glyphs(window, name));
    let bounds = cx
        .debug_bounds("column-preview-name")
        .expect("the selectable filename");
    let at = point(bounds.left() + px(2.), bounds.center().y);
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.simulate_keystrokes("ctrl-a ctrl-c");
    assert_eq!(
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
            .as_deref(),
        Some(name),
    );
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}
