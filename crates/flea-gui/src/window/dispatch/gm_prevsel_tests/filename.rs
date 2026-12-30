use super::*;
use crate::g2::doc_preview::selection::selectable_text::PaintedText;

#[gpui::test]
fn issue_719_selection_preview_copies_the_original_rtl_mark(cx: &mut TestAppContext) {
    let name = "\u{5d0}\u{5d1}\u{200f}.txt";
    let (shell, mut cx) = filename_preview(cx, name);
    assert_select_all_copies_filename(&mut cx, name);
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn issue_719_selection_preview_draws_sanitized_name_and_copies_original_rlo(
    cx: &mut TestAppContext,
) {
    let name = "notes\u{202e}txt.sh";
    cx.update(|cx| cx.set_global(PaintedText("preview-selectable-name".into(), None)));
    let (shell, mut cx) = filename_preview(cx, name);
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
        cx.global::<PaintedText>()
            .1
            .as_ref()
            .expect("the Selection Preview painted its selectable name")
            .read(cx)
            .assert_ltr_filename_glyphs_and_source_bytes(name);
    });
    assert_select_all_copies_filename(&mut cx, name);
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn issue_719_selection_preview_drag_copies_a_leading_rlo(cx: &mut TestAppContext) {
    let name = "\u{202e}fdp.exe";
    let (shell, mut cx) = filename_preview(cx, name);
    let bounds = filename_bounds(&mut cx);
    let start = point(bounds.left() + px(1.), bounds.center().y);
    let end = point(bounds.right() - px(1.), bounds.center().y);
    drag(&mut cx, start, end);
    assert_copy(&mut cx, "ctrl-c", name);
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

fn filename_preview(cx: &mut TestAppContext, name: &str) -> (Entity<Shell>, VisualTestContext) {
    let (shell, mut cx) = open(cx, "/files");
    crate::window::dispatch::test_shell::land(
        &shell,
        &mut cx,
        "/files",
        vec![file(name, "text-x-generic", "Text", 0o100644)],
        1,
    );
    let asks = local(&shell, &mut cx, "/files");
    meta(&shell, &mut cx, &asks, r#","lines":1"#);
    pump(&mut cx);
    (shell, cx)
}

fn filename_bounds(cx: &mut VisualTestContext) -> gpui::Bounds<Pixels> {
    cx.debug_bounds("column-preview-name")
        .expect("the selectable filename")
}

fn assert_select_all_copies_filename(cx: &mut VisualTestContext, name: &str) {
    let bounds = filename_bounds(cx);
    let at = point(bounds.left() + px(2.), bounds.center().y);
    cx.simulate_click(at, Modifiers::none());
    assert_copy(cx, "ctrl-a ctrl-c", name);
}

fn assert_copy(cx: &mut VisualTestContext, keys: &str, name: &str) {
    cx.update(|_, cx| {
        cx.write_clipboard(
            gpui::ClipboardKind::Standard,
            ClipboardItem::new_string("sentinel".into()),
        )
    });
    cx.simulate_keystrokes(keys);
    assert_eq!(
        cx.update(|_, cx| cx
            .read_clipboard(gpui::ClipboardKind::Standard)
            .and_then(|item| item.text()))
            .as_deref(),
        Some(name),
    );
}
