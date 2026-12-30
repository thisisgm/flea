use super::*;

#[gpui::test]
fn a_rows_menu_cut_publishes_the_validated_snapshot_once(cx: &mut TestAppContext) {
    let (handle, mut lines) = open(cx);
    lines();
    key(cx, handle, "m");
    let id = lines()
        .iter()
        .find(|line| line.contains(r#""op":"snapshot""#))
        .and_then(|line| flea::json::field_usize(line, "id"))
        .expect("M9_MENU_ASKS_ITS_SNAPSHOT");
    for operation in ["snapshot", "applications"] {
        reply(
            cx,
            handle,
            &format!(
                r#"{{"t":"menuaction","id":{id},"op":"{operation}","ok":true,"kinds":[32768],"applications":[]}}"#
            ),
        );
    }
    lines();
    // The row pick the card makes: its action becomes the pending choice and activates.
    edit(cx, handle, |shell, window, cx| {
        assert!(
            shell
                .menu_entries()
                .iter()
                .any(|entry| entry.action == "cut"),
            "M9_MENU_LISTS_CUT"
        );
        shell.menu.pending = Some(("cut".into(), String::new()));
        shell.activate_menu(window, cx);
    });
    frame(cx, handle);
    let validate = lines();
    assert!(
        validate
            .iter()
            .any(|line| line.contains(r#""op":"validate""#) && line.contains(r#""action":"cut""#)),
        "M9_MENU_CUT_VALIDATES: {validate:?}"
    );
    reply(
        cx,
        handle,
        &format!(
            r#"{{"t":"menuaction","id":{id},"op":"validate","ok":true,"action":"cut","paths":["/files/a.txt"]}}"#
        ),
    );
    let sent = lines();
    assert_menu_cut_sent(&sent);
    let status = edit(cx, handle, |shell, _, _| {
        shell.panes[0].as_ref().unwrap().status.to_string()
    });
    assert_eq!(status, "Cut 1 item");
}

fn assert_menu_cut_sent(sent: &[String]) {
    let published: Vec<_> = sent
        .iter()
        .filter(|line| line.contains(r#""c":"clipSet""#))
        .map(String::as_str)
        .collect();
    assert_eq!(
        published,
        [r#"{"c":"clipSet","op":"cut","paths":["/files/a.txt"]}"#],
        "MENU_CUT_PUBLISHES_ONCE: {sent:?}"
    );
    assert!(
        !sent.iter().any(|line| line.contains(r#""c":"paths""#)),
        "M9_MENU_CUT_CLAIMS_THE_SNAPSHOT: {sent:?}"
    );
}

#[test]
#[should_panic(expected = "MENU_CUT_PUBLISHES_ONCE")]
fn a_duplicate_clipboard_publication_fails_the_menu_trace_check() {
    let expected = r#"{"c":"clipSet","op":"cut","paths":["/files/a.txt"]}"#.to_string();
    assert_menu_cut_sent(&[expected.clone(), expected]);
}

// EY-346: after a one-file copy lands, Ctrl+A then y asks for every selected row and publishes all three.
#[gpui::test]
fn ey346_select_all_then_copy_publishes_every_selected_path(cx: &mut TestAppContext) {
    let (handle, mut lines) = open(cx);
    lines();
    key(cx, handle, "y");
    assert_eq!(
        lines().last().map(String::as_str),
        Some(r#"{"c":"paths","rows":[0]}"#)
    );
    reply(cx, handle, r#"{"t":"paths","paths":["/files/a.txt"]}"#);
    assert_eq!(
        lines(),
        vec![r#"{"c":"clipSet","op":"copy","paths":["/files/a.txt"]}"#.to_string()]
    );
    reply(
        cx,
        handle,
        r#"{"t":"clip","op":"set","ok":true,"token":"T1"}"#,
    );
    reply(
        cx,
        handle,
        r#"{"t":"clip","op":"changed","clip":"copy","paths":["/files/a.txt"],"token":"T1","skipped":0}"#,
    );
    key(cx, handle, "ctrl-a");
    key(cx, handle, "y");
    assert_eq!(
        lines(),
        vec![r#"{"c":"paths","rows":[0,1,2]}"#.to_string()],
        "EY346_COPY_ASKS_EVERY_SELECTED_ROW"
    );
    reply(
        cx,
        handle,
        r#"{"t":"paths","paths":["/files/a.txt","/files/b.txt","/files/c.txt"]}"#,
    );
    assert_eq!(
        lines(),
        vec![
            r#"{"c":"clipSet","op":"copy","paths":["/files/a.txt","/files/b.txt","/files/c.txt"]}"#
                .to_string()
        ],
        "EY346_COPY_PUBLISHES_ALL_THREE"
    );
}
