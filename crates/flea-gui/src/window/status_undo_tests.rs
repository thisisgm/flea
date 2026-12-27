use super::*;

#[gpui::test]
fn the_footer_reads_undo_progress_from_the_wire(cx: &mut TestAppContext) {
    let handle = open(cx);
    frame(cx, handle);
    let receive = |cx: &mut TestAppContext, handle: WindowHandle<Shell>, line: &str| {
        handle
            .update(cx, |shell, window, cx| {
                shell.receive(0, Backend::test_wire_line(line), window, cx);
            })
            .unwrap();
    };
    let name = "x; restored 1 of 2 items; Undo can be tried again";
    receive(
        cx,
        handle,
        &format!(r#"{{"t":"error","where":"undo","path":"","msg":"could not verify {name}"}}"#),
    );
    assert_eq!(
        read(cx, handle, "lastMessage"),
        Reply::value(format!("Could not verify {name}."))
    );
    let handle = open(cx);
    frame(cx, handle);
    receive(
        cx,
        handle,
        r#"{"t":"error","where":"undo","path":"","msg":"already exists","undo":{"retry":false,"completed":1,"total":2}}"#,
    );
    assert!(read(cx, handle, "lastMessage")
        .stdout
        .trim_end()
        .ends_with("Restored 1 of 2 items"));
}
