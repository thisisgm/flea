use super::*;

/// EY-507: SelectionPreview.qml takes the keyboard only from focusPreview, so a click on a too-large file's column leaves the listing focused and Right opens Quick Look.
#[gpui::test]
fn fixpreview_ey507_a_click_on_the_column_preview_keeps_the_listing_keys(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, "/files");
    let rows = vec![file(
        "huge.txt",
        "text-plain",
        "Plain text document",
        0o100644,
    )];
    land(&shell, &mut cx, "/files", rows, 1);
    let lines = local(&shell, &mut cx, "/files");
    let code = ask(&lines, "code").to_owned();
    answer(
        &shell,
        &mut cx,
        &format!(
            r#"{{"t":"code","token":{},"slot":"column","state":"large","first":0,"total":0,"lines":[]}}"#,
            field(&code, "token")
        ),
    );
    pump(&mut cx);
    let frame = cx
        .debug_bounds("column-preview")
        .expect("the column preview is drawn");
    cx.simulate_click(frame.center(), gpui::Modifiers::none());
    pump(&mut cx);
    let preview_focused = cx.update(|window, cx| {
        let preview = shell
            .read(cx)
            .selection_preview(0)
            .expect("the column is mounted");

        preview.read(cx).focus.is_focused(window)
    });
    assert!(
        !preview_focused,
        "a click on the preview leaves the listing focused"
    );
    assert_eq!(read(&shell, &mut cx, "focusView", &[]), "list");
    cx.simulate_keystrokes("right");
    pump(&mut cx);
    assert_eq!(
        read(&shell, &mut cx, "previewOpen", &[]),
        "true",
        "Right opens Quick Look on the file"
    );
}
