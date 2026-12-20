//! A pending outline line rides only the re-list of its own folder, and leaving List sends the mode.
use super::test_shell::{land, open, row, sent};
use gpui::{TestAppContext, VisualTestContext};

fn key(cx: &mut VisualTestContext, key: &str) {
    cx.simulate_keystrokes(key);
    cx.run_until_parked();
}

#[gpui::test]
fn tree_outline_leaving_list_sends_the_mode_in_place_of_the_list(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx, "default");
    land(
        &shell,
        cx,
        "/files",
        vec![row("A", true), row("end.txt", false)],
        1,
    );
    sent();
    key(cx, "ctrl-right");
    sent();
    let mut folder = row("A", true);
    folder.open = true;
    land(&shell, cx, "/files", vec![folder, row("end.txt", false)], 2);
    sent();
    key(cx, "ctrl-3");
    let commands = sent();
    assert!(
        commands
            .iter()
            .any(|line| line.contains("\"c\":\"outline\"") && line.contains("\"enabled\":false")),
        "{commands:?}"
    );
    assert!(!commands
        .iter()
        .any(|line| flea::json::field_str(line, "c").as_deref() == Some("list")));
}

fn ride(
    cx: &mut TestAppContext,
    line: &str,
    mode: bool,
) -> (Vec<String>, Option<usize>, Option<usize>) {
    let (shell, cx) = open(cx, "default");
    land(
        &shell,
        cx,
        "/files",
        vec![row("A", true), row("B", true)],
        1,
    );
    sent();
    shell.update(cx, |shell, _| {
        shell.panes[0].as_mut().unwrap().outline_request = Some(crate::window::outline::Request {
            folder: "/files".into(),
            line: line.into(),
            mode,
            open: false,
        });
    });
    key(cx, "enter");
    let commands = sent();
    shell.read_with(cx, |shell, _| {
        assert!(shell.panes[0].as_ref().unwrap().outline_request.is_none());
    });
    let list = commands
        .iter()
        .position(|sent| flea::json::field_str(sent, "path").as_deref() == Some("/files/A"));
    let outline = commands
        .iter()
        .position(|sent| flea::json::field_str(sent, "c").as_deref() == Some("outline"));
    assert!(
        list.is_some(),
        "a list of another folder is never replaced: {commands:?}"
    );
    (commands, list, outline)
}

#[gpui::test]
fn tree_outline_row_toggle_of_a_folder_left_behind_is_dropped(cx: &mut TestAppContext) {
    let line = "{\"c\":\"outline\",\"row\":1,\"open\":true,\"listing\":1,\"first\":350}";
    let (commands, _, outline) = ride(cx, line, false);
    assert_eq!(outline, None, "{commands:?}");
}

#[gpui::test]
fn tree_outline_mode_switch_reaches_the_backend_before_a_list_elsewhere(cx: &mut TestAppContext) {
    let line = "{\"c\":\"outline\",\"enabled\":false,\"first\":350}";
    let (commands, list, outline) = ride(cx, line, true);
    assert!(outline.is_some() && outline < list, "{commands:?}");
}

#[gpui::test]
fn outline_off_blocks_ctrl_right_on_closed_folder_and_allows_closing_open_folder(
    cx: &mut TestAppContext,
) {
    let (shell, cx) = open(cx, "default");
    shell.update(cx, |shell, _| {
        shell.launch.settings.data = flea::jsondoc::parse(r#"{"outline":false}"#).unwrap();
    });
    land(
        &shell,
        cx,
        "/files",
        vec![row("A", true), row("end.txt", false)],
        1,
    );
    sent();
    key(cx, "ctrl-right");
    let commands = sent();
    assert!(
        !commands
            .iter()
            .any(|line| flea::json::field_str(line, "c").as_deref() == Some("outline")),
        "Ctrl+Right must not open a closed folder while outline is off: {commands:?}"
    );
    let mut open_folder = row("A", true);
    open_folder.open = true;
    land(
        &shell,
        cx,
        "/files",
        vec![open_folder, row("end.txt", false)],
        2,
    );
    sent();
    key(cx, "ctrl-left");
    let commands = sent();
    assert!(
        commands
            .iter()
            .any(|line| line.contains("\"c\":\"outline\"") && line.contains("\"open\":false")),
        "Ctrl+Left must still close an already-open folder while outline is off: {commands:?}"
    );
}

#[gpui::test]
fn outline_off_drops_pending_open_request_on_relist(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx, "default");
    land(
        &shell,
        cx,
        "/files",
        vec![row("A", true), row("B", true)],
        1,
    );
    sent();
    // Only the settings change; the frame's copy in the List view stays stale, as before the next paint.
    shell.update(cx, |shell, _| {
        shell.launch.settings.data = flea::jsondoc::parse(r#"{"outline":false}"#).unwrap();
        let host = shell.panes[0].as_mut().unwrap();
        assert!(!host.list.borrow().view.outline_off);
        host.outline_request = Some(crate::window::outline::Request {
            folder: "/files".into(),
            line: "{\"c\":\"outline\",\"rows\":[0],\"open\":true,\"anchor\":0,\"listing\":1,\"first\":350}".into(),
            mode: false,
            open: true,
        });
    });
    key(cx, "f5");
    let commands = sent();
    assert!(
        !commands
            .iter()
            .any(|line| flea::json::field_str(line, "c").as_deref() == Some("outline")),
        "a waiting open request must be dropped once outline is turned off: {commands:?}"
    );
    assert!(
        commands
            .iter()
            .any(|line| flea::json::field_str(line, "c").as_deref() == Some("list")),
        "plain list command runs instead: {commands:?}"
    );
}
