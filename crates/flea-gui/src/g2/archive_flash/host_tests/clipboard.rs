use super::cancel_click::{compress_card, extract_card};
use super::*;
use crate::g2::file_ops::dialog_editor::Slot;
use gpui::ClipboardItem;
use gpui::Platform as _;

fn assert_password(cx: &mut TestAppContext, handle: Handle, slot: Slot, password: &str) {
    edit(cx, handle, |shell, _, _| {
        assert_eq!(shell.dialog_value(), Some((slot, password)));
        assert_eq!(
            shell.rename.ime.entry.display(),
            "\u{2022}".repeat(password.chars().count())
        );
    });
}

#[test]
fn archive_clipboard_pastes_into_both_compress_password_fields() {
    let mut cx = crate::list::bench::real_cx();
    let (handle, mut requests, _) = compress_card(&mut cx);
    cx.platform().write_clipboard(
        gpui::ClipboardKind::Standard,
        ClipboardItem::new_string("se\tcr\u{85}et\r\nignored".into()),
    );
    keys(&mut cx, handle, "ctrl-v");
    assert_password(&mut cx, handle, Slot::ArchivePassword, "secret");

    keys(&mut cx, handle, "tab tab");
    keys(&mut cx, handle, "x->previous ctrl-a super-v");
    assert_password(&mut cx, handle, Slot::ArchiveConfirm, "secret");

    cx.platform().write_clipboard(
        gpui::ClipboardKind::Standard,
        ClipboardItem::new_string("sentinel".into()),
    );
    keys(&mut cx, handle, "ctrl-a ctrl-c ctrl-x");
    assert_password(&mut cx, handle, Slot::ArchiveConfirm, "secret");
    assert_eq!(
        cx.platform()
            .read_clipboard(gpui::ClipboardKind::Standard)
            .and_then(|item| item.text())
            .as_deref(),
        Some("sentinel")
    );

    keys(&mut cx, handle, "enter");
    assert!(drain(&mut requests)
        .iter()
        .any(|line| line.contains(r#""password":"secret""#)));
}

#[test]
fn archive_clipboard_pastes_into_the_extract_password_field() {
    let mut cx = crate::list::bench::real_cx();
    let (handle, mut requests, _) = extract_card(&mut cx);
    cx.platform().write_clipboard(
        gpui::ClipboardKind::Standard,
        ClipboardItem::new_string("un\u{7f}lock\nignored".into()),
    );
    keys(&mut cx, handle, "shift-insert");
    assert_password(&mut cx, handle, Slot::ExtractPassword, "unlock");
    keys(&mut cx, handle, "enter");
    assert_eq!(
        drain(&mut requests),
        [
            r#"{"c":"archive","op":"extract","path":"/files/photos.7z","dest":"/files/photos","password":"unlock","menuId":0}"#
        ]
    );
}

#[test]
fn archive_empty_paste_preserves_password_selections() {
    let mut cx = crate::list::bench::real_cx();
    let (handle, _requests, _other) = compress_card(&mut cx);
    cx.platform().write_clipboard(
        gpui::ClipboardKind::Standard,
        ClipboardItem::new_string("a b".into()),
    );
    keys(&mut cx, handle, "ctrl-v");
    for (select, expected) in [("ctrl-a", 0..3), ("end shift-left", 2..3)] {
        keys(&mut cx, handle, select);
        for text in ["", "\u{85}", "\nfoo"] {
            cx.platform().write_clipboard(
                gpui::ClipboardKind::Standard,
                ClipboardItem::new_string(text.into()),
            );
            keys(&mut cx, handle, "super-v");
            assert_password(&mut cx, handle, Slot::ArchivePassword, "a b");
            edit(&mut cx, handle, |shell, _, _| {
                assert_eq!(shell.rename.ime.entry.selected, expected);
            });
        }
    }
}
