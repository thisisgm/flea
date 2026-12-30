use super::*;

#[gpui::test]
fn quick_look_cursor_steps_pause_the_covered_columns_preview(cx: &mut TestAppContext) {
    use super::super::preview_tests::drain;
    let root = root();
    let (shell, mut cx, _, mut lines) = column(cx, &root);
    let _ = drain(&mut lines);
    cx.simulate_keystrokes("space");
    host::pump(&mut cx);
    let _ = drain(&mut lines);
    cx.simulate_keystrokes("down");
    host::pump(&mut cx);
    let traffic = drain(&mut lines);
    let meta: Vec<_> = traffic
        .iter()
        .filter(|doc| doc.get("c").and_then(flea::jsondoc::Json::as_str) == Some("meta"))
        .collect();
    assert_eq!(meta.len(), 1, "only Quick Look asks for the stepped row");
    assert_eq!(
        meta[0].get("text").and_then(flea::jsondoc::Json::as_bool),
        Some(false)
    );
    shell.read_with(&cx, |shell, cx| {
        let column = shell.selection_preview(0).unwrap();
        let view = column.read(cx);
        assert!(view.pending.is_none());
        assert_eq!(view.drawn.as_ref().unwrap().subject.index, 0);
    });
    cx.simulate_keystrokes("escape");
    host::pump(&mut cx);
    shell.read_with(&cx, |shell, cx| {
        let column = shell.selection_preview(0).unwrap();
        let view = column.read(cx);
        let frame = view.pending.as_ref().or(view.drawn.as_ref()).unwrap();
        assert_eq!(
            frame.subject.index, 1,
            "the column follows again after close"
        );
    });
}
