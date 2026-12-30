use super::{close, draw, editing, ready};
use gpui::Platform as _;
use gpui::{ClipboardItem, TestAppContext};

#[gpui::test]
fn inline_rename_accepts_platform_clipboard_shortcuts(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines) = ready(cx, "default");
    cx.simulate_keystrokes("f2");
    draw(&mut cx);
    cx.update(|_, cx| {
        cx.write_clipboard(
            gpui::ClipboardKind::Standard,
            ClipboardItem::new_string("new\u{1}\u{85}.txt\nignored".into()),
        );
    });
    cx.simulate_keystrokes("super-a shift-insert ctrl-shift-v");
    assert_eq!(editing(&shell, &mut cx).unwrap().1, "new.txtnew.txt");
    cx.simulate_keystrokes("super-a super-c end super-v");
    assert_eq!(
        editing(&shell, &mut cx).unwrap().1,
        "new.txtnew.txtnew.txtnew.txt"
    );
    cx.simulate_keystrokes("super-a super-x");
    assert_eq!(editing(&shell, &mut cx).unwrap().1, "");
    cx.simulate_keystrokes("super-v");
    assert_eq!(
        editing(&shell, &mut cx).unwrap().1,
        "new.txtnew.txtnew.txtnew.txt"
    );
    close(&shell, &mut cx);
}

#[gpui::test]
fn inline_rename_clipboard_shortcuts_preserve_preedit(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler;

    let (shell, mut cx, mut lines) = super::ready_root(cx, "default");
    cx.simulate_keystrokes("f2");
    draw(&mut cx);
    cx.update(|window, cx| {
        cx.write_clipboard(
            gpui::ClipboardKind::Standard,
            ClipboardItem::new_string("clipboard".into()),
        );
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
    let before = read(&mut cx);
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
        assert_eq!(read(&mut cx), before, "{chord}");
        assert_eq!(
            cx.platform()
                .read_clipboard(gpui::ClipboardKind::Standard)
                .and_then(|item| item.text())
                .as_deref(),
            Some("clipboard")
        );
    }
    assert!(!std::iter::from_fn(&mut lines).any(|line| line.contains(r#""c":"rename""#)));
    close(&shell, &mut cx);
}

#[gpui::test]
fn issue_719_rename_clipboard_and_backend_receive_only_the_logical_name(cx: &mut TestAppContext) {
    use crate::row::filename::tests::REPROS;

    for name in REPROS {
        let (shell, mut cx, mut lines) = ready(cx, "default");
        super::land(&shell, &mut cx, "/files", vec![super::row(name, false)], 10);
        super::set_cursor(&shell, &mut cx, 0);
        draw(&mut cx);
        cx.simulate_keystrokes("f2");
        draw(&mut cx);
        assert_eq!(editing(&shell, &mut cx).unwrap().1, name);
        cx.simulate_keystrokes("super-a super-c");
        assert_eq!(
            cx.platform()
                .read_clipboard(gpui::ClipboardKind::Standard)
                .and_then(|item| item.text())
                .as_deref(),
            Some(name)
        );
        let changed = format!("copy-{name}");
        cx.simulate_input(&changed);
        cx.simulate_keystrokes("enter");
        let requests = super::sent(&mut lines);
        let request = requests
            .iter()
            .find(|line| line.contains(r#""c":"rename""#))
            .unwrap();
        assert!(request.contains(&format!("/files/{name}")), "{request}");
        assert!(request.contains(&changed), "{request}");
        assert!(
            !request.contains(['\u{200f}', '\u{2066}', '\u{2069}']),
            "{request}"
        );
        close(&shell, &mut cx);
    }
}
