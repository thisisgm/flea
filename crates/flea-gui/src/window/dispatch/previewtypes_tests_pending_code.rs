use super::*;

/// The plain lines of the drawn frame's code view, and whether a pending frame waits behind it.
fn drawn_code(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (Vec<String>, bool) {
    shell.read_with(cx, |shell, cx| {
        let preview = shell.selection_preview(0).expect("the column is mounted");
        let preview = preview.read(cx);
        match preview.drawn.as_ref().map(|frame| &frame.mounted) {
            Some(Mounted::Doc(Doc::Code(code))) => {
                (code.read(cx).lines.plain_lines(), preview.pending.is_some())
            }
            _ => panic!("the code view is drawn"),
        }
    })
}

#[gpui::test]
fn a_code_reply_for_the_pending_frame_leaves_the_drawn_lines_alone(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, "/files");
    let rows = vec![
        file("a.rs", "text-x-rust", "Rust source code", 0o100644),
        file("b.rs", "text-x-rust", "Rust source code", 0o100644),
    ];
    super::super::test_shell::land(&shell, &mut cx, "/files", rows, 1);
    let lines = local(&shell, &mut cx, "/files");
    let code = ask(&lines, "code").to_owned();
    meta(&shell, &mut cx, &lines, r#","lines":1"#);
    let reply = |token: u64, first: u64, text: &str| {
        format!(
            r#"{{"t":"code","token":{token},"slot":"column","state":"styled","first":{first},"total":1,"lines":[[5,"fn",0," {text}()"]]}}"#
        )
    };
    answer(
        &shell,
        &mut cx,
        &reply(field(&code, "token"), field(&code, "first"), "drawn"),
    );
    pump(&mut cx);
    assert_eq!(
        drawn_code(&shell, &mut cx),
        (vec!["fn drawn()".to_owned()], false)
    );
    cx.simulate_keystrokes("down");
    let lines = pump(&mut cx);
    let next = ask(&lines, "code").to_owned();
    assert_ne!(
        field(&next, "token"),
        field(&code, "token"),
        "b.rs asks with its own token"
    );
    answer(
        &shell,
        &mut cx,
        &reply(field(&next, "token"), field(&next, "first"), "pending"),
    );
    pump(&mut cx);
    assert_eq!(
        drawn_code(&shell, &mut cx),
        (vec!["fn drawn()".to_owned()], true),
        "the pending frame's reply never reaches the drawn view while b.rs waits on its meta"
    );
    meta(&shell, &mut cx, &lines, r#","lines":1"#);
    pump(&mut cx);
    assert_eq!(
        drawn_code(&shell, &mut cx),
        (vec!["fn pending()".to_owned()], false),
        "b.rs lands with the reply it took while pending"
    );
}
