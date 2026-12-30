//! Preview keys travel through the mounted root and preserve the listing behind them.
use super::previewtypes_tests::{answer, file, local, open, pump};
use crate::window::u07_tests::read;
use flea::jsondoc::Json;
use gpui::Platform as _;
use gpui::{Entity, TestAppContext, VisualTestContext};

// focusView reads "list" while the preview holds focus too, so the preview's own focus flag is the witness.
fn preview_focused(shell: &Entity<crate::state::Shell>, cx: &mut VisualTestContext) -> bool {
    let state = flea::jsondoc::parse(&read(shell, cx, "keyDeliveryState", &[])).unwrap();
    state
        .get("preview")
        .and_then(|preview| preview.get("focused"))
        == Some(&Json::Bool(true))
}

#[gpui::test]
fn pb_preview_ctrl_tab_returns_from_every_column_kind(cx: &mut TestAppContext) {
    crate::g2::doc_preview::render::without_threads(|| {
        let (shell, mut cx) = open(cx, "/files");
        let rows = vec![
            file("plain.bin", "application-octet-stream", "Data", 0o100644),
            file("clip.mp4", "video-x-generic", "Video", 0o100644),
            file("pages.pdf", "application-pdf", "PDF document", 0o100644),
        ];
        super::test_shell::land(&shell, &mut cx, "/files", rows, 1);
        local(&shell, &mut cx, "/files");
        for row in 0..3 {
            if row > 0 {
                cx.simulate_keystrokes("down");
            }
            pump(&mut cx);
            cx.simulate_keystrokes("ctrl-tab");
            pump(&mut cx);
            assert!(
                preview_focused(&shell, &mut cx),
                "Ctrl+Tab focuses row {row}'s preview"
            );
            cx.simulate_keystrokes("ctrl-tab");
            pump(&mut cx);
            assert!(
                !preview_focused(&shell, &mut cx),
                "Ctrl+Tab returns from row {row}"
            );
            assert_eq!(read(&shell, &mut cx, "focusView", &[]), "list");
            assert_eq!(read(&shell, &mut cx, "cursor", &[]), row.to_string());
        }
    });
}

#[gpui::test]
fn pb_preview_focused_pdf_scrolls_and_return_expands(cx: &mut TestAppContext) {
    crate::g2::doc_preview::render::without_threads(|| {
        let (shell, mut cx, _) = super::pb_preview_fixture::pdf(cx);
        cx.simulate_keystrokes("ctrl-tab");
        let state = |cx: &mut gpui::VisualTestContext| {
            flea::jsondoc::parse(&read(&shell, cx, "pdfState", &["false"])).unwrap()
        };
        // PreviewColumn.qml activeFocus: the PDF inside the column holds the keyboard.
        assert_eq!(
            state(&mut cx)
                .get("focused")
                .and_then(flea::jsondoc::Json::as_bool),
            Some(true)
        );
        let scroll = |cx: &mut gpui::VisualTestContext| {
            state(cx)
                .get("scrollY")
                .and_then(flea::jsondoc::Json::as_f64)
                .unwrap()
        };
        assert_eq!(scroll(&mut cx), 0.);
        cx.simulate_keystrokes("down");
        pump(&mut cx);
        assert!(scroll(&mut cx) > 0., "Down scrolls the PDF column");
        assert_eq!(read(&shell, &mut cx, "cursor", &[]), "0");
        cx.simulate_keystrokes("up");
        pump(&mut cx);
        assert_eq!(scroll(&mut cx), 0., "Up scrolls back");
        for key in ["enter", "return"] {
            cx.simulate_keystrokes(key);
            pump(&mut cx);
            assert_eq!(
                read(&shell, &mut cx, "previewOpen", &[]),
                "true",
                "{key} expands the PDF"
            );
            // Quick Look closes back onto the column it opened from, which keeps the keyboard.
            cx.simulate_keystrokes("escape");
            pump(&mut cx);
            assert_eq!(
                read(&shell, &mut cx, "previewOpen", &[]),
                "false",
                "escape after {key} closes Quick Look"
            );
            assert!(
                preview_focused(&shell, &mut cx),
                "escape after {key} returns focus to the PDF column"
            );
        }
    });
}

#[gpui::test]
fn pb_preview_menu_compare_reaches_copy_patch(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, "/files");
    super::test_shell::land(
        &shell,
        &mut cx,
        "/files",
        vec![
            file("a.txt", "text-plain", "Text", 0o100644),
            file("b.txt", "text-plain", "Text", 0o100644),
        ],
        1,
    );
    local(&shell, &mut cx, "/files");
    cx.simulate_keystrokes("shift-down");
    cx.simulate_keystrokes("shift-f10");
    super::menus_tests::answer(&shell, &mut cx, &[0o100644, 0o100644]);
    super::menus_tests::choose(&shell, &mut cx, "compare");
    super::menus_tests::validated(
        &shell,
        &mut cx,
        "compare",
        &["/files/a.txt", "/files/b.txt"],
    );
    let lines = pump(&mut cx);
    let ask = super::previewtypes_tests::ask(&lines, "compare");
    let token = super::previewtypes_tests::field(ask, "token");
    let patch = "--- a.txt\n+++ b.txt\n@@ -1 +1 @@\n-old\n+new\n";
    answer(
        &shell,
        &mut cx,
        &format!(
            r#"{{"t":"compare","token":{token},"state":"diff","patch":"{}"}}"#,
            flea::json::escape(patch)
        ),
    );
    pump(&mut cx);
    assert_eq!(read(&shell, &mut cx, "previewKind", &[]), "compare");
    cx.simulate_keystrokes("y");
    pump(&mut cx);
    assert_eq!(
        cx.platform()
            .read_clipboard(gpui::ClipboardKind::Standard)
            .and_then(|item| item.text())
            .as_deref(),
        Some(patch)
    );
}

#[gpui::test]
fn pb_preview_panel_up_down_and_j_k_leave_the_listing_and_focus_alone(cx: &mut TestAppContext) {
    // The toolbar is a Tab stop only in Dual; single-pane Tab runs list, rail.
    let (shell, mut cx) =
        super::test_shell::open_with(cx, r#""keys":"default","view":"dual""#, None);
    super::test_shell::land(
        &shell,
        &mut cx,
        "/files",
        vec![file("a.bin", "application-octet-stream", "Data", 0o100644); 3],
        1,
    );
    pump(&mut cx);
    for _ in 0..8 {
        if read(&shell, &mut cx, "focusView", &[]) == "chrome" {
            break;
        }
        cx.simulate_keystrokes("tab");
        pump(&mut cx);
    }
    assert_eq!(read(&shell, &mut cx, "focusView", &[]), "chrome");
    let focus = read(&shell, &mut cx, "focusStop", &[]);
    for key in ["down", "up", "j", "k"] {
        cx.simulate_keystrokes(key);
        pump(&mut cx);
        assert_eq!(
            read(&shell, &mut cx, "cursor", &[]),
            "0",
            "{key} stays quiet like ChromeKeys.js"
        );
        assert_eq!(read(&shell, &mut cx, "focusStop", &[]), focus);
    }
}
