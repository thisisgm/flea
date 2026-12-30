use super::field_tests::{open, state};
use gpui::Platform as _;
use gpui::{ClipboardItem, EntityInputHandler, TestAppContext, VisualTestContext};

#[gpui::test]
fn copy_to_clipboard_cleans_paste_and_preserves_preedit(cx: &mut TestAppContext) {
    let (handle, view, _received) = open(cx, "/files");
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    visual.platform().write_clipboard(
        gpui::ClipboardKind::Standard,
        ClipboardItem::new_string("/new\u{85} folder\r\nignored".into()),
    );
    visual.simulate_keystrokes("super-v ctrl-a");
    assert_eq!(state(&view, &visual).0, "/new folder");
    for text in ["", "\u{85}", "\nfoo"] {
        visual.platform().write_clipboard(
            gpui::ClipboardKind::Standard,
            ClipboardItem::new_string(text.into()),
        );
        visual.simulate_keystrokes("super-v");
        assert_eq!(state(&view, &visual).0, "/new folder");
        view.read_with(&visual, |view, _| {
            assert_eq!(view.editor.entry.selected, 0..11);
        });
    }
    visual.platform().write_clipboard(
        gpui::ClipboardKind::Standard,
        ClipboardItem::new_string("/clipboard".into()),
    );
    view.update_in(&mut visual, |view, window, cx| {
        view.replace_and_mark_text_in_range(None, "/draft", Some(1..3), window, cx);
    });
    assert_eq!(state(&view, &visual).0, "/draft");
    for chord in [
        "shift-insert",
        "super-v",
        "ctrl-v",
        "ctrl-a",
        "ctrl-c",
        "ctrl-x",
    ] {
        visual.simulate_keystrokes(chord);
        assert_eq!(state(&view, &visual).0, "/draft", "{chord}");
        view.read_with(&visual, |view, _| {
            let entry = &view.editor.entry;
            assert_eq!(entry.text, "/draft", "{chord}");
            assert_eq!(entry.marked, Some(0..6), "{chord}");
            assert_eq!(entry.selected, 1..3, "{chord}");
        });
        assert_eq!(
            visual
                .platform()
                .read_clipboard(gpui::ClipboardKind::Standard)
                .and_then(|item| item.text())
                .as_deref(),
            Some("/clipboard")
        );
    }
}
