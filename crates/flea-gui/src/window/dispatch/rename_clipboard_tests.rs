use super::{close, draw, editing, ready};
use gpui::{ClipboardItem, TestAppContext};

#[gpui::test]
fn inline_rename_accepts_platform_clipboard_shortcuts(cx: &mut TestAppContext) {
    let (shell, cx, _lines) = ready(cx, "default");
    cx.simulate_keystrokes("f2");
    draw(cx);
    cx.update(|_, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(
            "new\u{1}\u{85}.txt\nignored".into(),
        ));
    });
    cx.simulate_keystrokes("super-a shift-insert ctrl-shift-v");
    assert_eq!(editing(&shell, cx).unwrap().1, "new.txtnew.txt");
    cx.simulate_keystrokes("super-a super-c end super-v");
    assert_eq!(
        editing(&shell, cx).unwrap().1,
        "new.txtnew.txtnew.txtnew.txt"
    );
    cx.simulate_keystrokes("super-a super-x");
    assert_eq!(editing(&shell, cx).unwrap().1, "");
    cx.simulate_keystrokes("super-v");
    assert_eq!(
        editing(&shell, cx).unwrap().1,
        "new.txtnew.txtnew.txtnew.txt"
    );
    close(&shell, cx);
}

#[gpui::test]
fn inline_rename_clipboard_shortcuts_preserve_preedit(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler;

    let (shell, cx, mut lines) = super::ready_root(cx, "default");
    cx.simulate_keystrokes("f2");
    draw(cx);
    cx.update(|window, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string("clipboard".into()));
        shell.update(cx, |shell, cx| {
            shell.replace_and_mark_text_in_range(None, "draft", Some(1..3), window, cx);
        });
    });
    let read = |cx: &mut gpui::VisualTestContext| {
        shell.read_with(cx, |shell, _| {
            let entry = &shell.rename.edit.as_ref().unwrap().entry;
            (
                entry.text.clone(),
                entry.marked.clone(),
                entry.selected.clone(),
                entry.committed().into_owned(),
            )
        })
    };
    let before = read(cx);
    assert_eq!(before.0, "draft.txt");
    assert_eq!(before.1, Some(0..5));
    assert_eq!(before.2, 1..3);
    for chord in [
        "shift-insert",
        "super-v",
        "ctrl-v",
        "ctrl-a",
        "ctrl-c",
        "ctrl-x",
    ] {
        cx.simulate_keystrokes(chord);
        assert_eq!(read(cx), before, "{chord}");
        assert_eq!(
            cx.read_from_clipboard()
                .and_then(|item| item.text())
                .as_deref(),
            Some("clipboard")
        );
    }
    assert!(!std::iter::from_fn(&mut lines).any(|line| line.contains(r#""c":"rename""#)));
    close(&shell, cx);
}
