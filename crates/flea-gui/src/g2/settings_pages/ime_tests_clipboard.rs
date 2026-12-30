use super::*;

#[gpui::test]
fn settings_query_accepts_platform_clipboard_shortcuts(cx: &mut TestAppContext) {
    let (view, mut cx) = settings(cx);
    cx.update(|_, cx| {
        cx.write_clipboard(
            gpui::ClipboardKind::Standard,
            gpui::ClipboardItem::new_string("th\u{1}u\u{85}mb\nignored".into()),
        );
    });
    cx.simulate_keystrokes("shift-insert ctrl-shift-v");
    view.read_with(&cx, |view, _| {
        assert_eq!(view.panel.query.as_deref(), Some("thumbthumb"));
    });
    cx.simulate_keystrokes("super-a super-c end super-v");
    view.read_with(&cx, |view, _| {
        assert_eq!(view.panel.query.as_deref(), Some("thumbthumbthumbthumb"));
    });
    cx.simulate_keystrokes("super-a super-x");
    view.read_with(&cx, |view, _| {
        assert_eq!(view.panel.query.as_deref(), Some(""));
    });
    cx.simulate_keystrokes("super-v");
    view.read_with(&cx, |view, _| {
        assert_eq!(view.panel.query.as_deref(), Some("thumbthumbthumbthumb"));
    });
}
