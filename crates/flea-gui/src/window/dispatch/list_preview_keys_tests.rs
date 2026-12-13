//! Preview commands keep their original delivery when a document is mounted beside the List.
use super::{
    super::{answer, ask, field, file},
    draw, land, open, sent,
};
use crate::window::selection_preview::{docs::Doc, Mounted};
use flea::jsondoc::Json;
use gpui::TestAppContext;
use std::time::Duration;

#[gpui::test]
fn list_preview_document_keys_load_page_select_and_open_quick_look(cx: &mut TestAppContext) {
    let (shell, cx) = open(
        cx,
        r#""view":"list","preview":{"list":true,"loadOn":"manual"}"#,
    );
    land(
        &shell,
        cx,
        "/files",
        vec![file("long.rs", "text-x-rust", "Rust source", 0o100644)],
        1,
    );
    assert!(!sent().iter().any(|line| line.contains(r#""c":"meta""#)));
    cx.simulate_keystrokes("ctrl-space");
    draw(cx);
    let lines = sent();
    let generation = field(ask(&lines, "meta"), "token");
    let token = field(ask(&lines, "code"), "token");
    answer(
        &shell,
        cx,
        &format!(r#"{{"t":"meta","row":0,"token":{generation},"lines":200}}"#),
    );
    let body = (0..200)
        .map(|n| format!(r#"[0,"line {n}"]"#))
        .collect::<Vec<_>>()
        .join(",");
    answer(
        &shell,
        cx,
        &format!(
            r#"{{"t":"code","token":{token},"slot":"column","state":"plain","first":1,"total":200,"lines":[{body}]}}"#
        ),
    );
    cx.executor().advance_clock(Duration::from_millis(200));
    draw(cx);
    let code = shell.read_with(cx, |shell, cx| {
        let preview = shell.selection_preview(0).unwrap().read(cx);
        match &preview.drawn.as_ref().unwrap().mounted {
            Mounted::Doc(Doc::Code(code)) => code.clone(),
            _ => panic!("code is drawn in the List preview"),
        }
    });

    cx.simulate_keystrokes("i");
    assert!(shell.read_with(cx, |shell, _| {
        shell
            .launch
            .settings
            .data
            .get("previewFacts")
            .and_then(Json::as_str)
            == Some("full")
    }));
    cx.simulate_keystrokes("ctrl-tab pagedown");
    draw(cx);
    assert!(code.read_with(cx, |code, _| code.top > 0));
    cx.simulate_keystrokes("pageup");
    draw(cx);
    assert_eq!(code.read_with(cx, |code, _| code.top), 0);
    cx.simulate_keystrokes("ctrl-a ctrl-c");
    draw(cx);
    let text = cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .unwrap();
    assert!(text.starts_with("line 0\n") && text.contains("line 199"));
    cx.simulate_keystrokes("escape escape");
    assert!(cx.update(|window, cx| shell.read(cx).focus.is_focused(window)));
    cx.simulate_keystrokes("space");
    draw(cx);
    assert!(shell.read_with(cx, |shell, _| shell.quick_look.is_some()));
}
