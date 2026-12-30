use super::*;

fn sentinel(cx: &mut VisualTestContext, label: &str) {
    cx.update(|_, cx| {
        cx.write_clipboard(
            gpui::ClipboardKind::Standard,
            ClipboardItem::new_string(label.to_owned()),
        )
    });
}

fn clipboard(cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|_, cx| {
        cx.read_clipboard(gpui::ClipboardKind::Standard)
            .and_then(|item| item.text())
    })
}

#[gpui::test]
fn code_select_all_stays_in_the_preview_and_ignores_listing_drag(cx: &mut TestAppContext) {
    let (shell, mut cx, code, start, end) = code_preview(cx, true);
    let count = shell.read_with(&cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().selected.len()
    });
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    assert!(!cx.update(|_, cx| cx.has_active_drag()));
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    cx.simulate_keystrokes("ctrl-a ctrl-c");
    pump(&mut cx);
    let copied = clipboard(&mut cx).expect("document text copied");
    assert!(copied.starts_with("h\u{e9}llo world\n\u{7b2c}\u{4e8c} line\n"));
    assert!(copied.ends_with("line 199"));
    assert_eq!(
        shell.read_with(&cx, |shell, _| shell.panes[0]
            .as_ref()
            .unwrap()
            .selected
            .len()),
        count
    );
    cx.simulate_keystrokes("escape");
    code.read_with(&cx, |view, _| assert!(view.selection.range().is_none()));
    let preview = cx.debug_bounds("column-preview").expect("preview root");
    let padding = preview.origin + point(px(2.), px(2.));
    cx.simulate_mouse_down(padding, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        padding + point(px(20.), px(1.)),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    assert!(
        !cx.update(|_, cx| cx.has_active_drag()),
        "preview padding never drags a file"
    );
    cx.simulate_mouse_up(padding, MouseButton::Left, Modifiers::none());
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn html_column_source_toggle_routes_code_and_copies_the_document(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, "/files");
    super::super::test_shell::land(
        &shell,
        &mut cx,
        "/files",
        vec![
            file("page.html", "text-html", "HTML document", 0o100644),
            file("other.txt", "text-plain", "Other text", 0o100644),
        ],
        1,
    );
    let asks = local(&shell, &mut cx, "/files");
    meta(&shell, &mut cx, &asks, "");
    cx.advance_clock(std::time::Duration::from_millis(1200));
    pump(&mut cx);
    cx.simulate_keystrokes("ctrl-tab r");
    let lines = pump(&mut cx);
    let code = ask(&lines, "code");
    assert!(code.contains(r#""slot":"column""#), "{code}");
    answer(
        &shell,
        &mut cx,
        &format!(
            r#"{{"t":"code","token":{},"slot":"column","state":"plain","first":1,"total":1,"lines":[[0,"<p>Hello</p>"]]}}"#,
            field(code, "token")
        ),
    );
    pump(&mut cx);
    cx.simulate_keystrokes("ctrl-a ctrl-c");
    pump(&mut cx);
    assert_eq!(clipboard(&mut cx).as_deref(), Some("<p>Hello</p>"));
    let selected = shell.read_with(&cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().selected.len()
    });
    assert!(selected < 2);
    cx.simulate_keystrokes("escape");
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn column_filename_and_compact_facts_copy_and_clear(cx: &mut TestAppContext) {
    let (shell, mut cx, _, _, _) = code_preview(cx, true);
    let name = cx
        .debug_bounds("column-preview-name")
        .expect("preview filename");
    let start = point(name.left() + px(1.), name.center().y);
    let end = point(name.right() - px(1.), name.center().y);
    drag(&mut cx, start, end);
    cx.simulate_keystrokes("ctrl-c");
    assert_eq!(clipboard(&mut cx).as_deref(), Some("main.rs"));
    cx.simulate_click(start, Modifiers::none());
    sentinel(&mut cx, "before filename select all");
    cx.simulate_keystrokes("ctrl-a ctrl-c escape");
    assert_eq!(clipboard(&mut cx).as_deref(), Some("main.rs"));
    assert_cleared(&mut cx, "after filename escape");
    let facts = cx
        .debug_bounds("column-preview-facts")
        .expect("compact preview facts");
    let start = point(facts.left() + px(1.), facts.center().y);
    let end = point(facts.right() - px(1.), facts.center().y);
    drag(&mut cx, start, end);
    cx.simulate_click(start, Modifiers::none());
    assert_cleared(&mut cx, "before compact facts select all");
    cx.simulate_keystrokes("ctrl-a ctrl-c");
    assert_eq!(clipboard(&mut cx).as_deref(), Some("Text"));
    cx.simulate_keystrokes("escape");
    assert_cleared(&mut cx, "after compact facts escape");
    cx.simulate_keystrokes("i");
    pump(&mut cx);
    let value = cx
        .debug_bounds("column-preview-value-0")
        .expect("full facts value");
    sentinel(&mut cx, "before value click");
    cx.simulate_click(
        point(value.left() + px(1.), value.center().y),
        Modifiers::none(),
    );
    sentinel(&mut cx, "before full facts select all");
    cx.simulate_keystrokes("ctrl-a ctrl-c");
    assert_eq!(clipboard(&mut cx).as_deref(), Some("Text"));
    cx.simulate_keystrokes("escape");
    assert_cleared(&mut cx, "after full facts escape");
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

fn assert_cleared(cx: &mut VisualTestContext, label: &str) {
    sentinel(cx, label);
    cx.simulate_keystrokes("ctrl-c");
    assert_eq!(clipboard(cx).as_deref(), Some(label));
}
