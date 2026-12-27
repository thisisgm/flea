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
        frame(cx, handle);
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
    for (retry, detail) in [
        (false, "Restored 1 of 2 items."),
        (true, "Restored 1 of 2 items. Undo can be tried again."),
    ] {
        let handle = open(cx);
        handle
            .update(cx, |shell, window, cx| shell.observe_operations(window, cx))
            .unwrap();
        frame(cx, handle);
        let refusal = format!(
            r#"{{"t":"error","where":"undo","path":"","msg":"already exists","undo":{{"retry":{retry},"completed":1,"total":2}}}}"#
        );
        receive(cx, handle, &refusal);
        assert_eq!(
            read(cx, handle, "lastMessage"),
            Reply::value("Already exists.")
        );
        assert_eq!(read(cx, handle, "statusDetail"), Reply::value(detail));

        escape(cx, handle);
        assert_eq!(read(cx, handle, "statusDetail"), Reply::value(""));
        assert_eq!(read(cx, handle, "lastMessage"), Reply::value(""));
        receive(cx, handle, &refusal);
        assert_eq!(read(cx, handle, "statusDetail"), Reply::value(detail));
        receive(cx, handle, r#"{"t":"undone","op":"move","ok":true}"#);
        assert_eq!(read(cx, handle, "statusDetail"), Reply::value(""));
    }
}
