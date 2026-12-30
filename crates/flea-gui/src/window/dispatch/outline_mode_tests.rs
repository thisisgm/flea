//! A pending outline line rides only the re-list of its own folder, leaving List sends the mode, and the setting refuses an open.
use super::test_shell::{land, open, open_root, open_root_with, row, sent};
use crate::{state::Shell, window::u07_tests::read};
use gpui::{point, px, Entity, Modifiers, TestAppContext, VisualTestContext};

fn key(cx: &mut VisualTestContext, key: &str) {
    cx.simulate_keystrokes(key);
    cx.run_until_parked();
}

#[gpui::test]
fn tree_outline_leaving_list_sends_the_mode_in_place_of_the_list(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, "default");
    land(
        &shell,
        &mut cx,
        "/files",
        vec![row("A", true), row("end.txt", false)],
        1,
    );
    sent();
    key(&mut cx, "ctrl-right");
    sent();
    let mut folder = row("A", true);
    folder.open = true;
    land(
        &shell,
        &mut cx,
        "/files",
        vec![folder, row("end.txt", false)],
        2,
    );
    sent();
    key(&mut cx, "ctrl-3");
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
    let (shell, mut cx) = open(cx, "default");
    land(
        &shell,
        &mut cx,
        "/files",
        vec![row("A", true), row("B", true)],
        1,
    );
    sent();
    shell.update(&mut cx, |shell, _| {
        shell.panes[0].as_mut().unwrap().outline_request = Some(crate::window::outline::Request {
            folder: "/files".into(),
            line: line.into(),
            mode,
            open: !mode,
        });
    });
    key(&mut cx, "enter");
    let commands = sent();
    shell.read_with(&cx, |shell, _| {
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
    let line = "{\"c\":\"outline\",\"row\":1,\"open\":true,\"listing\":1}";
    let (commands, _, outline) = ride(cx, line, false);
    assert_eq!(outline, None, "{commands:?}");
}

#[gpui::test]
fn tree_outline_mode_switch_reaches_the_backend_before_a_list_elsewhere(cx: &mut TestAppContext) {
    let line = "{\"c\":\"outline\",\"enabled\":false}";
    let (commands, list, outline) = ride(cx, line, true);
    assert!(outline.is_some() && outline < list, "{commands:?}");
}

pub(super) const OFF: &str = r#""keys":"default","view":"list","outline":false"#;

/// Settings > View "Open folders in place", as the panel's switch hands it to an open window.
pub(super) fn set_in_place(shell: &Entity<Shell>, cx: &mut VisualTestContext, on: bool) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let mut data = shell.launch.settings.data.clone();
            if let flea::jsondoc::Json::Obj(fields) = &mut data {
                fields.retain(|(key, _)| key != "outline");
                fields.push(("outline".into(), flea::jsondoc::Json::Bool(on)));
            }
            shell.apply_settings(data, window, cx)
        })
    });
    cx.run_until_parked();
}

fn opened() -> Vec<flea::protocol::RowFacts> {
    let mut folder = row("B", true);
    folder.open = true;
    let mut child = row("B/child.txt", false);
    child.depth = 1;
    vec![row("A", true), folder, child, row("end.txt", false)]
}

/// The middle of a row's mark, inside the slot before its name.
fn click_mark(shell: &Entity<Shell>, cx: &mut VisualTestContext, index: usize) {
    let rect: Vec<f32> = read(shell, cx, "rowRect", &[&index.to_string()])
        .split_whitespace()
        .map(|value| value.parse().unwrap())
        .collect();
    let at = point(px(rect[0] + 20.), px(rect[1] + rect[3] / 2.));
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

fn outlines(lines: &[String]) -> Vec<&String> {
    lines
        .iter()
        .filter(|line| flea::json::field_str(line, "c").as_deref() == Some("outline"))
        .collect()
}

fn selected(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<usize> {
    shell.read_with(cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().selected.to_vec()
    })
}

#[gpui::test]
fn outline_off_a_closed_mark_is_plain_row_and_an_open_mark_still_closes(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root_with(cx, OFF, None);
    land(&shell, &mut cx, "/files", opened(), 1);
    super::test_shell::set_cursor(&shell, &mut cx, 3);
    assert_ne!(read(&shell, &mut cx, "rowGlyph", &["0"]), "folder-open");
    assert_eq!(read(&shell, &mut cx, "rowGlyph", &["1"]), "folder-open");
    sent();
    click_mark(&shell, &mut cx, 0);
    let lines = sent();
    assert!(outlines(&lines).is_empty(), "{lines:?}");
    assert_eq!(
        selected(&shell, &mut cx),
        [0],
        "the mark selects as the name does"
    );
    assert_eq!(read(&shell, &mut cx, "cursor", &[]), "0");
    click_mark(&shell, &mut cx, 1);
    let lines = sent();
    assert_eq!(outlines(&lines).len(), 1, "{lines:?}");
    assert!(
        outlines(&lines)[0].contains(r#""rows":[1],"open":false"#),
        "{lines:?}"
    );
    assert_eq!(
        selected(&shell, &mut cx),
        [0],
        "a closing mark selects nothing"
    );
}

#[gpui::test]
fn outline_off_keys_close_but_never_open(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root_with(cx, OFF, None);
    land(&shell, &mut cx, "/files", opened(), 1);
    super::test_shell::set_cursor(&shell, &mut cx, 0);
    sent();
    for chord in ["ctrl-right", ">"] {
        key(&mut cx, chord);
        let lines = sent();
        assert!(lines.is_empty(), "{chord} asks for nothing: {lines:?}");
    }
    super::test_shell::set_cursor(&shell, &mut cx, 1);
    sent();
    key(&mut cx, "ctrl-left");
    let lines = sent();
    assert_eq!(outlines(&lines).len(), 1, "{lines:?}");
    assert!(
        outlines(&lines)[0].contains(r#""rows":[1],"open":false"#),
        "{lines:?}"
    );
}

#[gpui::test]
fn outline_switch_applies_to_the_open_window_both_ways(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    let rows = || vec![row("A", true), row("B", true)];
    land(&shell, &mut cx, "/files", rows(), 1);
    set_in_place(&shell, &mut cx, false);
    sent();
    click_mark(&shell, &mut cx, 1);
    key(&mut cx, "ctrl-right");
    let lines = sent();
    assert!(outlines(&lines).is_empty(), "{lines:?}");
    assert_eq!(selected(&shell, &mut cx), [1]);
    set_in_place(&shell, &mut cx, true);
    sent();
    click_mark(&shell, &mut cx, 0);
    let lines = sent();
    assert_eq!(outlines(&lines).len(), 1, "{lines:?}");
    assert!(
        outlines(&lines)[0].contains(r#""rows":[0],"open":true"#),
        "{lines:?}"
    );
}

/// A line waiting for the listing of its own folder when the setting is off, then Ctrl+Right and that listing.
fn waited(cx: &mut TestAppContext, open: bool) -> Vec<String> {
    let (shell, mut cx) = open_root_with(cx, OFF, None);
    land(&shell, &mut cx, "/files", opened(), 1);
    sent();
    shell.update(&mut cx, |shell, _| {
        shell.panes[0].as_mut().unwrap().outline_request = Some(crate::window::outline::Request {
            folder: "/files".into(),
            line: format!(r#"{{"c":"outline","rows":[1],"open":{open},"listing":1}}"#),
            mode: false,
            open,
        });
    });
    key(&mut cx, "ctrl-right");
    key(&mut cx, "f5");
    let commands = sent();
    shell.read_with(&cx, |shell, _| {
        assert!(shell.panes[0].as_ref().unwrap().outline_request.is_none());
    });
    commands
}

#[gpui::test]
fn outline_off_drops_an_open_still_waiting_for_its_listing(cx: &mut TestAppContext) {
    let commands = waited(cx, true);
    assert!(outlines(&commands).is_empty(), "{commands:?}");
    assert!(
        commands
            .iter()
            .any(|line| flea::json::field_str(line, "c").as_deref() == Some("list")),
        "the plain list goes in its place: {commands:?}"
    );
}

#[gpui::test]
fn outline_off_still_sends_a_close_waiting_for_its_listing(cx: &mut TestAppContext) {
    let commands = waited(cx, false);
    assert_eq!(outlines(&commands).len(), 1, "{commands:?}");
}

#[path = "outline_undo_tests.rs"]
mod undo;
