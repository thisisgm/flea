//! Commander preset F5/F6 copyToOther and moveToOther, F7/F8, and Ctrl+R reload integration tests.
use super::super::super::{
    fileops_menu_tests::frame,
    menus_tests::{home, settle},
    test_shell::{asked_on, land, land_on, open_root_with, set_cursor},
};
use crate::{
    backend::Backend,
    g2::file_ops::model::{CopyFocus, Dialog},
    state::Shell,
    window::navigate::Step,
};
use flea::{
    json::{field_str, field_usize},
    protocol::RowFacts,
};
use gpui::{Entity, TestAppContext, VisualTestContext};

fn reply(shell: &Entity<Shell>, side: usize, line: &str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.receive(side, Backend::test_reply_line(line), window, cx)
        })
    });
    cx.run_until_parked();
}

fn snapshot_ok(shell: &Entity<Shell>, side: usize, id: u64, cx: &mut VisualTestContext) {
    let line = format!(r#"{{"t":"menuaction","id":{id},"op":"snapshot","ok":true}}"#);
    reply(shell, side, &line, cx);
    frame(cx);
}

fn spy(
    shell: &Entity<Shell>,
    side: usize,
    cx: &mut VisualTestContext,
) -> impl FnMut() -> Vec<String> + use<> {
    let (backend, mut read) = Backend::test_lines();
    shell.update(cx, |shell, _| {
        shell.panes[side].as_mut().unwrap().backend = Some(backend);
    });
    move || std::iter::from_fn(&mut read).collect()
}

fn open_folder(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    side: usize,
    path: &str,
    rows: Vec<RowFacts>,
) {
    if asked_on(shell, cx, side) != path {
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell
                    .step(side, Step::Open(path.into()), window, cx)
                    .expect("navigate to test folder");
            })
        });
    }
    let next = shell.read_with(cx, |shell, _| {
        shell.panes[side].as_ref().unwrap().pane.greatest_listing + 1
    });
    let total = rows.len();
    land_on(shell, cx, side, path, rows, total, next);
}

fn card(shell: &Entity<Shell>, side: usize, cx: &mut VisualTestContext) -> Option<Dialog> {
    shell.read_with(cx, |shell, cx| {
        shell
            .operation_view(side)
            .and_then(|view| view.read(cx).model.dialog.clone())
    })
}

fn req_id(lines: &[String], cmd: &str, op: Option<&str>) -> u64 {
    lines
        .iter()
        .find(|line| {
            field_str(line, "c").as_deref() == Some(cmd)
                && op.is_none_or(|want| field_str(line, "op").as_deref() == Some(want))
        })
        .map(|line| field_usize(line, "id").expect("request id") as u64)
        .unwrap_or_else(|| panic!("expected {cmd} ({op:?}) in {lines:?}"))
}

fn snapshot_id(lines: &[String]) -> u64 {
    req_id(lines, "menuaction", Some("snapshot"))
}

fn closed_snapshot(lines: &[String], id: u64) -> bool {
    lines.iter().any(|l| {
        field_str(l, "c").as_deref() == Some("menuaction")
            && field_str(l, "op").as_deref() == Some("close")
            && field_usize(l, "id") == Some(id as usize)
    })
}

fn assert_copy_card(
    shell: &Entity<Shell>,
    side: usize,
    want: (u64, bool, &str),
    cx: &mut VisualTestContext,
) {
    match card(shell, side, cx) {
        Some(Dialog::CopyTo {
            menu,
            moving,
            path,
            focus: CopyFocus::Field,
            ..
        }) => assert_eq!((menu, moving, path.as_str()), want),
        other => panic!("unexpected Copy To card: {other:?}"),
    }
}

#[gpui::test]
fn commander_f5_and_f6_prefill_opposite_pane_in_dual_and_confirm_or_cancel(
    cx: &mut TestAppContext,
) {
    let (shell, cx) = open_root_with(cx, r#""keys":"commander","view":"dual""#, None);
    land(&shell, cx, "/files", home(), 1);
    let right_start = asked_on(&shell, cx, 1);
    land_on(&shell, cx, 1, &right_start, home(), 4, 1);
    open_folder(&shell, cx, 0, "/left", home());
    open_folder(&shell, cx, 1, "/right", home());
    settle(cx);

    let mut left_sent = spy(&shell, 0, cx);
    let mut right_sent = spy(&shell, 1, cx);

    // Left pane F5 -> Copy To pre-filled with /right, Enter confirms through collisions to transfer.
    cx.simulate_keystrokes("f5");
    frame(cx);
    let id = snapshot_id(&left_sent());
    snapshot_ok(&shell, 0, id, cx);
    assert_copy_card(&shell, 0, (id, false, "/right"), cx);
    cx.simulate_keystrokes("enter");
    frame(cx);
    let after_enter = left_sent();
    assert!(
        after_enter.iter().any(|l| {
            field_str(l, "c").as_deref() == Some("menuaction")
                && field_str(l, "op").as_deref() == Some("validate")
                && field_str(l, "action").as_deref() == Some("copyTo")
                && field_str(l, "dest").as_deref() == Some("/right")
        }),
        "Enter must validate copyTo against /right: {after_enter:?}"
    );
    let ok = format!(
        r#"{{"t":"menuaction","id":{id},"op":"validate","ok":true,"action":"copyTo","paths":["/left/notes.txt"],"dest":"/right"}}"#
    );
    reply(&shell, 0, &ok, cx);
    frame(cx);
    assert!(
        card(&shell, 0, cx).is_none(),
        "validated Copy To closes card"
    );
    let cid = req_id(&left_sent(), "collisions", None);
    let clear =
        format!(r#"{{"t":"collisions","id":{cid},"total":0,"names":[],"mergeable":false}}"#);
    reply(&shell, 0, &clear, cx);
    frame(cx);
    let after_collisions = left_sent();
    assert!(
        after_collisions.iter().any(|l| {
            field_str(l, "c").as_deref() == Some("transfer")
                && field_str(l, "op").as_deref() == Some("copy")
                && field_str(l, "dest").as_deref() == Some("/right")
        }),
        "validated copyTo starts transfer after collisions: {after_collisions:?}"
    );

    // Switch to right pane (side 1): F6 -> Move To pre-filled with /left, Escape cancels.
    shell.update(cx, |shell, cx| shell.focus_pane(1, cx));
    frame(cx);
    cx.simulate_keystrokes("f6");
    frame(cx);
    let move_id = snapshot_id(&right_sent());
    snapshot_ok(&shell, 1, move_id, cx);
    assert_copy_card(&shell, 1, (move_id, true, "/left"), cx);
    cx.simulate_keystrokes("escape");
    frame(cx);
    assert!(card(&shell, 1, cx).is_none(), "Escape cancels Move To card");
    let after_esc = right_sent();
    assert!(
        closed_snapshot(&after_esc, move_id),
        "Escape closes snapshot without transferring: {after_esc:?}"
    );
    assert!(
        !after_esc
            .iter()
            .any(|l| field_str(l, "c").as_deref() == Some("transfer")),
        "Escape must never start a transfer"
    );
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn commander_f5_and_f6_prefill_current_folder_outside_dual(cx: &mut TestAppContext) {
    let (shell, cx) = open_root_with(cx, r#""keys":"commander","view":"list""#, None);
    land(&shell, cx, "/files", home(), 1);
    settle(cx);
    let mut sent = spy(&shell, 0, cx);

    for (key, expect_moving) in [("f5", false), ("f6", true)] {
        cx.simulate_keystrokes(key);
        frame(cx);
        let id = snapshot_id(&sent());
        snapshot_ok(&shell, 0, id, cx);
        assert_copy_card(&shell, 0, (id, expect_moving, "/files"), cx);
        cx.simulate_keystrokes("escape");
        frame(cx);
        assert!(card(&shell, 0, cx).is_none(), "Escape closes {key} card");
        let _ = sent();
    }
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn commander_f7_f8_ctrl_r_and_default_f5_reload(cx: &mut TestAppContext) {
    let (shell, cx) = open_root_with(cx, r#""keys":"commander","view":"list""#, None);
    land(&shell, cx, "/files", home(), 1);
    settle(cx);
    let mut sent = spy(&shell, 0, cx);

    for (key, cmd) in [("f7", "mkdir"), ("f8", "trash"), ("ctrl-r", "list")] {
        cx.simulate_keystrokes(key);
        frame(cx);
        let lines = sent();
        assert!(
            lines
                .iter()
                .any(|l| field_str(l, "c").as_deref() == Some(cmd)),
            "Commander {key} must send {cmd}: {lines:?}"
        );
    }
    shell.update(cx, |shell, _| shell.stop_for_app_quit());

    // Default preset keeps F5 = reload.
    let (shell, cx) = open_root_with(cx, r#""keys":"default","view":"list""#, None);
    land(&shell, cx, "/files", home(), 1);
    settle(cx);
    let mut sent = spy(&shell, 0, cx);
    cx.simulate_keystrokes("f5");
    frame(cx);
    let lines = sent();
    assert!(
        lines
            .iter()
            .any(|l| field_str(l, "c").as_deref() == Some("list")),
        "Default F5 still reloads: {lines:?}"
    );
    assert!(
        !lines
            .iter()
            .any(|l| field_str(l, "c").as_deref() == Some("menuaction")),
        "Default F5 must not open Copy To"
    );
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn copy_to_other_refuses_empty_folder_and_drops_stale_snapshot(cx: &mut TestAppContext) {
    let (shell, cx) = open_root_with(cx, r#""keys":"commander","view":"list""#, None);
    land(&shell, cx, "/files", Vec::new(), 1);
    settle(cx);
    let mut sent = spy(&shell, 0, cx);

    cx.simulate_keystrokes("f5");
    frame(cx);
    assert!(sent().is_empty(), "empty folder sends no snapshot");
    assert!(card(&shell, 0, cx).is_none());

    // Open a populated folder, start F5 snapshot, then navigate to another folder before reply.
    open_folder(&shell, cx, 0, "/populated", home());
    settle(cx);
    let _ = sent();
    cx.simulate_keystrokes("f5");
    frame(cx);
    let id = snapshot_id(&sent());
    open_folder(&shell, cx, 0, "/other", home());
    settle(cx);
    let _ = sent();
    snapshot_ok(&shell, 0, id, cx);
    assert!(
        card(&shell, 0, cx).is_none(),
        "stale snapshot must not open card"
    );
    let closed = sent();
    assert!(
        closed_snapshot(&closed, id),
        "stale snapshot must close itself: {closed:?}"
    );
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn copy_to_other_drops_reply_while_busy_or_quick_look_open(cx: &mut TestAppContext) {
    let (shell, cx) = open_root_with(cx, r#""keys":"commander","view":"list""#, None);
    land(&shell, cx, "/files", home(), 1);
    settle(cx);
    let mut sent = spy(&shell, 0, cx);

    // Mid-navigation: pane becomes busy before the snapshot reply lands.
    cx.simulate_keystrokes("f5");
    frame(cx);
    let busy_id = snapshot_id(&sent());
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell
                .step(0, Step::Open("/next".into()), window, cx)
                .expect("start navigation");
        })
    });
    assert!(
        shell.read_with(cx, |s, _| s.panes[0].as_ref().unwrap().pane.busy()),
        "pane must be busy while awaiting /next"
    );
    let _ = sent();
    snapshot_ok(&shell, 0, busy_id, cx);
    assert!(card(&shell, 0, cx).is_none(), "busy pane drops late reply");
    let closed = sent();
    assert!(
        closed_snapshot(&closed, busy_id),
        "busy pane closes late snapshot: {closed:?}"
    );

    // Land /next, put cursor on notes.txt, start F5, then open Quick Look before reply.
    open_folder(&shell, cx, 0, "/next", home());
    set_cursor(&shell, cx, 2);
    settle(cx);
    let _ = sent();
    cx.simulate_keystrokes("f5");
    frame(cx);
    let ql_id = snapshot_id(&sent());
    cx.simulate_keystrokes("space");
    frame(cx);
    assert!(
        shell.read_with(cx, |s, cx| s.quick_look_open(cx)),
        "Space opens Quick Look on notes.txt"
    );
    let closed = sent();
    assert!(
        closed_snapshot(&closed, ql_id),
        "Quick Look closes the pending snapshot: {closed:?}"
    );
    snapshot_ok(&shell, 0, ql_id, cx);
    assert!(
        card(&shell, 0, cx).is_none(),
        "Quick Look blocks late Copy To card"
    );
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn copy_to_other_drops_reply_after_tab_switches_pane_in_dual(cx: &mut TestAppContext) {
    let (shell, cx) = open_root_with(cx, r#""keys":"commander","view":"dual""#, None);
    land(&shell, cx, "/files", home(), 1);
    let right_start = asked_on(&shell, cx, 1);
    land_on(&shell, cx, 1, &right_start, home(), 4, 1);
    open_folder(&shell, cx, 0, "/left", home());
    open_folder(&shell, cx, 1, "/right", home());
    settle(cx);

    let mut left_sent = spy(&shell, 0, cx);
    cx.simulate_keystrokes("f5");
    frame(cx);
    let id = snapshot_id(&left_sent());

    // Tab switches focus to the right pane before the left snapshot reply arrives.
    cx.simulate_keystrokes("tab");
    frame(cx);
    assert_eq!(shell.read_with(cx, |s, _| s.focus_side), 1);

    snapshot_ok(&shell, 0, id, cx);
    assert!(card(&shell, 0, cx).is_none(), "left Copy To must not open");
    assert!(
        card(&shell, 1, cx).is_none(),
        "right pane must have no card"
    );
    assert_eq!(shell.read_with(cx, |s, _| s.focus_side), 1);
    assert!(shell.read_with(cx, |s, cx| !s.modal_card_holds_keyboard(cx)));
    let closed = left_sent();
    assert!(
        closed_snapshot(&closed, id),
        "dropped snapshot must close itself: {closed:?}"
    );
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[path = "fileops_copy_other_input_tests.rs"]
mod input;
