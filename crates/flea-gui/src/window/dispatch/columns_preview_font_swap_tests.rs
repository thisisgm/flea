use super::*;
use crate::window::dispatch::test_shell::set_cursor;
use gpui::{KeyDownEvent, Keystroke};

fn open_two_fonts(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
    let (shell, cx) = open(cx, "/files");
    cx.executor().allow_parking();
    land(
        &shell,
        cx,
        "/files",
        vec![font_row("First.ttf"), font_row("Second.ttf")],
        1,
    );
    let lines = local(&shell, cx, "/files");
    meta(&shell, cx, &lines, "");
    let id = field(ask(&lines, "fontlook"), "id");
    answer(&shell, cx, &fallback_reply(id));
    pump(cx);
    assert_eq!(read(&shell, cx, "previewColumnState", &[]), "font");
    (shell, cx)
}

#[gpui::test]
fn column_font_restyle_during_hold_only_refreshes_the_pending_sheet(cx: &mut TestAppContext) {
    let (shell, cx) = open_two_fonts(cx);
    let previous = column(&shell, cx);
    set_cursor(&shell, cx, 1);
    draw(cx);
    let initial = drain();
    let original = field(ask(&initial, "fontlook"), "id");
    let pending = column(&shell, cx);
    assert_ne!(previous, pending);
    assert_eq!(read(&shell, cx, "previewColumnState", &[]), "font");
    let before = cx.read(|cx| previous.read(cx).painted.get());

    cx.update(|window, cx| {
        let mut theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        theme.foreground = theme.accent;
        cx.set_global(theme);
        // Layout would issue a new size request even if only sync_font skipped the old view.
        window.set_scale_factor(window.scale_factor() * 1.5);
    });
    draw(cx);
    let lines = drain();
    let asks = lines
        .iter()
        .filter(|line| line.contains(r#""c":"fontlook""#))
        .collect::<Vec<_>>();
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert!(asks[0].contains(r#""path":"/files/Second.ttf""#));
    let current = field(asks[0], "id");
    assert!(current > original);
    cx.read(|cx| {
        let previous = previous.read(cx);
        assert!(previous.drawn());
        assert!(previous.painted.get() > before);
        assert_eq!(previous.page.pending, 0);
        assert!(pending.read(cx).owns(current));
    });
    assert!(!route(&shell, cx, &rejected(original)));
    meta(&shell, cx, &initial, "");
    assert!(route(&shell, cx, &fallback_reply(current)));
    pump(cx);
    assert_eq!(read(&shell, cx, "previewColumnState", &[]), "font");
    assert!(cx.read(|cx| pending.read(cx).drawn()));
    close(&shell, cx);
}

#[gpui::test]
fn a_hidden_column_font_cannot_keep_copy_or_escape(cx: &mut TestAppContext) {
    let (shell, cx) = open_two_fonts(cx);
    let previous = column(&shell, cx);
    let selection_key = |key: &'static str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            crate::g2::doc_preview::selection::key(
                &KeyDownEvent {
                    keystroke: Keystroke::parse(key).unwrap(),
                    is_held: false,
                    prefer_character_input: false,
                },
                window,
                cx,
            )
        })
    };
    cx.update(|window, cx| previous.update(cx, |view, cx| view.select_all_text(window, cx)));
    assert!(selection_key("ctrl-c", cx));
    assert_eq!(
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .as_deref(),
        Some("Inter · Bold")
    );

    set_cursor(&shell, cx, 1);
    let lines = pump(cx);
    assert_eq!(read(&shell, cx, "previewColumnState", &[]), "loading");
    assert!(
        cx.read(|cx| previous.read(cx).drawn()),
        "the hidden font is still retained"
    );
    assert!(!selection_key("ctrl-c", cx));
    assert!(!selection_key("escape", cx));

    let incoming = column(&shell, cx);
    meta(&shell, cx, &lines, "");
    answer(
        &shell,
        cx,
        &fallback_reply(field(ask(&lines, "fontlook"), "id")),
    );
    pump(cx);
    cx.update(|window, cx| {
        incoming.update(cx, |view, cx| view.select_all_text(window, cx));
        previous.update(cx, |view, cx| view.set_active(false, cx));
    });
    assert!(
        selection_key("ctrl-c", cx),
        "retiring the old font cannot clear the new selection"
    );
    close(&shell, cx);
}

#[gpui::test]
fn a_column_font_under_quick_look_keeps_its_code_until_the_restyled_sheet_decodes(
    cx: &mut TestAppContext,
) {
    let (shell, cx) = open(cx, "/files");
    cx.executor().allow_parking();
    cx.update(|window, _| window.activate_window());
    land(&shell, cx, "/files", vec![font_row("Inter.ttf")], 1);
    let lines = local(&shell, cx, "/files");
    let initial = field(ask(&lines, "fontlook"), "id");
    meta(&shell, cx, &lines, "");
    let packed = PackedCode::new();
    answer(&shell, cx, &packed.sheet_reply(initial));
    let lines = pump(cx);
    let code = ask(&lines, "fontlook");
    assert!(code.contains(r#""specimen":"code","inks":["#));
    answer(&shell, cx, &packed.code_reply(field(code, "id")));
    draw(cx);
    assert!(cx.debug_bounds("font-code-layer").is_some());

    let column = column(&shell, cx);
    cx.simulate_keystrokes("space");
    let opened = pump(cx);
    let card = ask(&opened, "fontlook");
    assert!(card.contains(r#""slot":"look""#));
    assert!(!opened.iter().any(
        |line| line.contains(r#""c":"fontlook","id":"#) && line.contains(r#""slot":"column""#)
    ));
    assert!(cx.debug_bounds("font-code-layer").is_some());

    let recolor = |cx: &mut gpui::App| {
        let mut theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        std::mem::swap(&mut theme.foreground, &mut theme.background);
        cx.set_global(theme);
    };
    cx.update(|_, cx| recolor(cx));
    let lines = pump(cx);
    let requests = lines
        .iter()
        .filter(|line| line.contains(r#""c":"fontlook","id":"#))
        .filter(|line| line.contains(r#""slot":"column""#))
        .collect::<Vec<_>>();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].contains(r#""specimen":"sheet","inks":["#));
    let current = field(requests[0], "id");
    assert!(current > initial);
    assert!(cx.debug_bounds("font-code-layer").is_some());
    assert_eq!(cx.read(|cx| column.read(cx).decoded), 1);
    assert!(route(&shell, cx, &packed.sheet_reply(current)));
    assert!(!pump(cx).iter().any(
        |line| line.contains(r#""c":"fontlook","id":"#) && line.contains(r#""slot":"column""#)
    ));
    cx.read(|cx| {
        let column = column.read(cx);
        assert_eq!(column.decoded, 2);
        assert!(column.drawn());
    });
    assert!(cx.debug_bounds("font-code-layer").is_some());

    cx.simulate_keystrokes("escape alt-p");
    pump(cx);
    cx.update(|_, cx| recolor(cx));
    assert!(!pump(cx)
        .iter()
        .any(|line| line.contains(r#""c":"fontlook""#)));
    assert_eq!(read(&shell, cx, "previewColumnState", &[]), "");
    close(&shell, cx);
}
