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
    cx.simulate_keystrokes("super-a shift-insert shift-insert");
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
