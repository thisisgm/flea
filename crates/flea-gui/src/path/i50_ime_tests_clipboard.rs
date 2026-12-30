use super::*;

#[gpui::test]
fn path_entry_accepts_platform_clipboard_shortcuts(cx: &mut TestAppContext) {
    let mut bar = bar(cx, Box::new(Unranked));
    bar.visual.update(|_, cx| {
        cx.write_clipboard(
            gpui::ClipboardKind::Standard,
            gpui::ClipboardItem::new_string("/a\u{1}b\u{85}\nignored".into()),
        );
    });
    for (keys, want) in [
        ("super-a shift-insert shift-insert", "/ab/ab"),
        ("super-a super-c end super-v", "/ab/ab/ab/ab"),
        ("super-a super-x", ""),
        ("super-v", "/ab/ab/ab/ab"),
    ] {
        bar.visual.simulate_keystrokes(keys);
        assert_eq!(bar.read(|view| view.entry.text.clone()), want);
    }
}
