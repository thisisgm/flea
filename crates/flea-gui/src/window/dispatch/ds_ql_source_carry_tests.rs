//! v0.3.12 Preview.qml retains markdownSource until Quick Look closes.
use super::{
    preview_tests::{close, file, opened, press, Lines},
    test_shell::{land, set_cursor},
};
use crate::{state::Shell, window::u07_tests::read};
use gpui::{Entity, TestAppContext, VisualTestContext};

fn fixture(cx: &mut TestAppContext) -> (Entity<Shell>, VisualTestContext, Lines) {
    let (shell, mut cx, requests) = opened(cx);
    land(
        &shell,
        &mut cx,
        "/files",
        vec![
            file("a.md", "text-markdown"),
            file("b.md", "text-markdown"),
            file("c.txt", "text-plain"),
            file("d.img", "application-octet-stream"),
            file("e.md", "text-markdown"),
        ],
        1,
    );
    set_cursor(&shell, &mut cx, 0);
    press(&mut cx, "space");
    assert_markdown(&shell, &mut cx, "a.md", "rendered");
    (shell, cx, requests)
}

fn assert_markdown(shell: &Entity<Shell>, cx: &mut VisualTestContext, name: &str, shown: &str) {
    assert_eq!(read(shell, cx, "previewOpen", &[]), "true");
    shell.read_with(cx, |shell, cx| {
        let look = shell.quick_look.as_ref().unwrap().view.read(cx);
        assert_eq!(look.subject().unwrap().name, name);
    });
    assert_eq!(read(shell, cx, "previewMarkdownView", &[]), shown);
}

#[gpui::test]
fn ds_ql_source_carry_follows_the_next_markdown(cx: &mut TestAppContext) {
    crate::g2::doc_preview::render::without_markdown_threads(|| {
        let (shell, mut cx, _requests) = fixture(cx);
        press(&mut cx, "r");
        assert_markdown(&shell, &mut cx, "a.md", "source");
        press(&mut cx, "down");
        assert_markdown(&shell, &mut cx, "b.md", "source");
        press(&mut cx, "r");
        assert_markdown(&shell, &mut cx, "b.md", "rendered");
        press(&mut cx, "up");
        assert_markdown(&shell, &mut cx, "a.md", "rendered");
        close(&shell, &mut cx);
    });
}

#[gpui::test]
fn ds_ql_source_carry_survives_other_file_kinds(cx: &mut TestAppContext) {
    crate::g2::doc_preview::render::without_markdown_threads(|| {
        let (shell, mut cx, _requests) = fixture(cx);
        press(&mut cx, "r");
        for (cursor, kind) in [("1", "text"), ("2", "text"), ("3", "unsupported")] {
            cx.advance_clock(std::time::Duration::from_millis(100));
            press(&mut cx, "down");
            assert_eq!(read(&shell, &mut cx, "cursor", &[]), cursor);
            assert_eq!(read(&shell, &mut cx, "previewKind", &[]), kind);
        }
        cx.advance_clock(std::time::Duration::from_millis(100));
        press(&mut cx, "down");
        assert_markdown(&shell, &mut cx, "e.md", "source");
        close(&shell, &mut cx);
    });
}

#[gpui::test]
fn ds_ql_source_carry_close_then_reopen_starts_rendered(cx: &mut TestAppContext) {
    crate::g2::doc_preview::render::without_markdown_threads(|| {
        let (shell, mut cx, _requests) = fixture(cx);
        for key in ["escape", "space"] {
            press(&mut cx, "r");
            assert_markdown(&shell, &mut cx, "a.md", "source");
            press(&mut cx, key);
            assert_eq!(read(&shell, &mut cx, "previewOpen", &[]), "false");
            press(&mut cx, "space");
            assert_markdown(&shell, &mut cx, "a.md", "rendered");
        }
        close(&shell, &mut cx);
    });
}
