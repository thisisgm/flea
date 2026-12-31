use super::{close, editing, ready, receive, sent, set_cursor};
use crate::backend::Event;
use crate::window::u07_tests::read;
use gpui::{EntityInputHandler as _, TestAppContext};

#[path = "rename_wording_tests.rs"]
mod wording;

fn row_identity(shell: &mut crate::state::Shell, source: Option<&str>) {
    let host = shell.panes[0].as_mut().unwrap();
    let held = &host.pane.held;
    let mut rows = held.rows.clone();
    rows[2].source = source.map(str::to_owned);
    host.pane.held = std::rc::Rc::new(crate::list::pane::Held {
        listing: held.listing,
        total: held.total,
        start: held.start,
        rows,
    });
}

#[gpui::test]
fn inline_rename_keeps_the_identity_of_the_row_that_opened_the_editor(cx: &mut TestAppContext) {
    let (shell, mut cx, mut lines) = ready(cx, "default");
    shell.update(&mut cx, |shell, _| row_identity(shell, Some("7:77:32768")));
    cx.simulate_keystrokes("r");
    shell.update(&mut cx, |shell, _| {
        row_identity(shell, Some("9:99:32768"));
    });
    cx.simulate_input("draft");
    cx.simulate_keystrokes("enter");
    let requests = sent(&mut lines);
    assert_eq!(requests.len(), 1);
    assert_eq!(
        flea::json::field_str(&requests[0], "source").as_deref(),
        Some("7:77:32768")
    );
    close(&shell, &mut cx);
}

#[gpui::test]
fn a_row_without_identity_waits_for_the_snapshot_before_its_editor_opens(cx: &mut TestAppContext) {
    let (shell, mut cx, mut lines) = ready(cx, "default");
    shell.update(&mut cx, |shell, _| row_identity(shell, None));
    cx.simulate_keystrokes("f2");
    assert!(editing(&shell, &mut cx).is_none());
    cx.simulate_keystrokes("enter");
    let requests = sent(&mut lines);
    assert_eq!(requests.len(), 1);
    assert_eq!(
        flea::json::field_str(&requests[0], "op").as_deref(),
        Some("snapshot")
    );
    let id = flea::json::field_usize(&requests[0], "id").unwrap();
    receive(
        &shell,
        &mut cx,
        Event::Operations(format!(
            r#"{{"t":"menuaction","id":{id},"op":"snapshot","ok":true}}"#
        )),
    );
    assert!(editing(&shell, &mut cx).is_some());
    cx.simulate_input("draft");
    cx.simulate_keystrokes("enter");
    let requests = sent(&mut lines);
    assert_eq!(flea::json::field_usize(&requests[0], "menuId"), Some(id));
    receive(
        &shell,
        &mut cx,
        Event::Refused {
            operation: "rename".into(),
            path: "/files/notes.txt".into(),
            message: "Selected item changed; reopen the menu.".into(),
            mode: 0,
        },
    );
    let error = shell.read_with(&cx, |shell, _| {
        shell.rename.edit.as_ref().unwrap().error.clone()
    });
    assert_eq!(error, "Item changed; reopen Rename.");
    cx.simulate_keystrokes("escape");
    assert!(sent(&mut lines)
        .iter()
        .any(|line| flea::json::field_str(line, "op").as_deref() == Some("close")));
    close(&shell, &mut cx);
}

#[gpui::test]
fn a_cancelled_identity_snapshot_cannot_open_a_late_editor(cx: &mut TestAppContext) {
    let (shell, mut cx, mut lines) = super::ready_root(cx, "default");
    shell.update(&mut cx, |shell, _| row_identity(shell, None));
    cx.simulate_keystrokes("f2");
    let requests = sent(&mut lines);
    let id = flea::json::field_usize(&requests[0], "id").unwrap();
    cx.simulate_keystrokes("d r");
    cx.simulate_keystrokes("escape");
    receive(
        &shell,
        &mut cx,
        Event::Operations(format!(
            r#"{{"t":"menuaction","id":{id},"op":"snapshot","ok":true}}"#
        )),
    );
    assert!(editing(&shell, &mut cx).is_none());
    assert!(sent(&mut lines)
        .iter()
        .any(|line| flea::json::field_str(line, "op").as_deref() == Some("close")));
    close(&shell, &mut cx);
}

// Opens F2 on the identity-less cursor row and returns the snapshot id it asked for.
fn snapshot_pending(
    shell: &gpui::Entity<crate::state::Shell>,
    cx: &mut gpui::VisualTestContext,
    lines: &mut super::Lines,
) -> usize {
    shell.update(cx, |shell, _| row_identity(shell, None));
    cx.simulate_keystrokes("f2");
    let requests = sent(lines);
    assert_eq!(
        flea::json::field_str(&requests[0], "op").as_deref(),
        Some("snapshot")
    );
    flea::json::field_usize(&requests[0], "id").unwrap()
}

fn closed(lines: &mut super::Lines, id: usize) -> bool {
    sent(lines).iter().any(|line| {
        flea::json::field_str(line, "op").as_deref() == Some("close")
            && flea::json::field_usize(line, "id") == Some(id)
    })
}

#[gpui::test]
fn a_refused_identity_snapshot_says_why_and_opens_no_editor(cx: &mut TestAppContext) {
    let (shell, mut cx, mut lines) = super::ready_root(cx, "default");
    let id = snapshot_pending(&shell, &mut cx, &mut lines);
    cx.simulate_keystrokes("d r");
    receive(
        &shell,
        &mut cx,
        Event::Operations(format!(
            r#"{{"t":"menuaction","id":{id},"op":"snapshot","ok":false,"error":"Selected items changed; reopen the menu."}}"#
        )),
    );
    assert!(editing(&shell, &mut cx).is_none());
    assert_eq!(
        read(&shell, &mut cx, "lastMessage", &[]),
        "Item changed; reopen Rename."
    );
    assert!(closed(&mut lines, id));
    close(&shell, &mut cx);
}

#[gpui::test]
fn a_snapshot_answered_after_the_cursor_moved_opens_no_editor(cx: &mut TestAppContext) {
    let (shell, mut cx, mut lines) = super::ready_root(cx, "default");
    let id = snapshot_pending(&shell, &mut cx, &mut lines);
    cx.simulate_keystrokes("d r");
    set_cursor(&shell, &mut cx, 1);
    receive(
        &shell,
        &mut cx,
        Event::Operations(format!(
            r#"{{"t":"menuaction","id":{id},"op":"snapshot","ok":true}}"#
        )),
    );
    assert!(editing(&shell, &mut cx).is_none());
    assert_eq!(read(&shell, &mut cx, "lastMessage", &[]), "");
    assert!(closed(&mut lines, id));
    close(&shell, &mut cx);
}

#[gpui::test]
fn a_drained_backend_cancels_the_identity_snapshot(cx: &mut TestAppContext) {
    let (shell, mut cx, mut lines) = ready(cx, "default");
    let id = snapshot_pending(&shell, &mut cx, &mut lines);
    receive(&shell, &mut cx, Event::Drained);
    assert!(shell.read_with(&cx, |shell, _| !shell.panes[0]
        .as_ref()
        .unwrap()
        .nav
        .gate
        .rename_pending));
    receive(
        &shell,
        &mut cx,
        Event::Operations(format!(
            r#"{{"t":"menuaction","id":{id},"op":"snapshot","ok":true}}"#
        )),
    );
    assert!(editing(&shell, &mut cx).is_none());
    close(&shell, &mut cx);
}

#[gpui::test]
fn typing_while_identity_is_pending_replaces_the_stem(cx: &mut TestAppContext) {
    let (shell, mut cx, mut lines) = super::ready_root(cx, "default");
    let id = snapshot_pending(&shell, &mut cx, &mut lines);
    cx.simulate_keystrokes("d r enter");
    assert!(editing(&shell, &mut cx).is_none());
    assert!(sent(&mut lines).is_empty(), "waiting Enter never submits");

    receive(
        &shell,
        &mut cx,
        Event::Operations(format!(
            r#"{{"t":"menuaction","id":{id},"op":"snapshot","ok":true}}"#
        )),
    );
    super::draw(&mut cx);
    assert_eq!(editing(&shell, &mut cx).unwrap().1, "dr.txt");
    assert!(sent(&mut lines).is_empty(), "waiting Enter is not replayed");
    cx.simulate_keystrokes("a f t enter");
    assert_eq!(editing(&shell, &mut cx).unwrap().1, "draft.txt");
    let requests = sent(&mut lines);
    assert_eq!(flea::json::field_usize(&requests[0], "menuId"), Some(id));
    close(&shell, &mut cx);
}

// The snapshot answers while an input method composes after "d"; `end` finishes that composition, before or after a frame.
fn composed_across_the_snapshot(
    cx: &mut TestAppContext,
    drawn: bool,
    end: impl FnOnce(
        &mut crate::state::Shell,
        &mut gpui::Window,
        &mut gpui::Context<crate::state::Shell>,
    ),
) -> String {
    let (shell, mut cx, mut lines) = super::ready_root(cx, "default");
    let id = snapshot_pending(&shell, &mut cx, &mut lines);
    cx.simulate_keystrokes("d");
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.replace_and_mark_text_in_range(None, "にほ", Some(1..1), window, cx);
        });
    });
    receive(
        &shell,
        &mut cx,
        Event::Operations(format!(
            r#"{{"t":"menuaction","id":{id},"op":"snapshot","ok":true}}"#
        )),
    );
    if drawn {
        super::draw(&mut cx);
    }
    shell.read_with(&cx, |shell, _| {
        let entry = &shell.rename.edit.as_ref().unwrap().entry;
        assert_eq!(entry.text, "dにほ.txt");
        assert_eq!(
            (entry.marked.clone(), entry.selected.clone()),
            (Some(1..7), 4..4)
        );
    });
    cx.update(|window, cx| shell.update(cx, |shell, cx| end(shell, window, cx)));
    super::draw(&mut cx);
    let text = shell.read_with(&cx, |shell, _| {
        let entry = &shell.rename.edit.as_ref().unwrap().entry;
        assert_eq!(entry.marked, None);
        entry.text.clone()
    });
    close(&shell, &mut cx);
    text
}

#[gpui::test]
fn a_composition_that_ends_unmarked_after_the_snapshot_keeps_its_text(cx: &mut TestAppContext) {
    for drawn in [false, true] {
        let text = composed_across_the_snapshot(cx, drawn, |shell, window, cx| {
            shell.unmark_text(window, cx);
        });
        assert_eq!(text, "dにほ.txt", "drawn {drawn}");
    }
}

#[gpui::test]
fn a_commit_after_the_snapshot_replaces_the_composition(cx: &mut TestAppContext) {
    for drawn in [false, true] {
        let text = composed_across_the_snapshot(cx, drawn, |shell, window, cx| {
            shell.replace_text_in_range(None, "日本", window, cx);
        });
        assert_eq!(text, "d日本.txt", "drawn {drawn}");
    }
}

#[gpui::test]
fn loop4_refresh_pending_rename_applies_both_erase_keys(cx: &mut TestAppContext) {
    let (shell, mut cx, mut lines) = super::ready_root(cx, "default");
    let id = snapshot_pending(&shell, &mut cx, &mut lines);
    cx.simulate_keystrokes("d x backspace r delete enter");
    assert!(editing(&shell, &mut cx).is_none());
    assert!(sent(&mut lines).is_empty());
    receive(
        &shell,
        &mut cx,
        Event::Operations(format!(
            r#"{{"t":"menuaction","id":{id},"op":"snapshot","ok":true}}"#
        )),
    );
    super::draw(&mut cx);
    cx.simulate_keystrokes("a f t");
    assert_eq!(editing(&shell, &mut cx).unwrap().1, "drafttxt");
    close(&shell, &mut cx);
}

#[gpui::test]
fn loop4_refresh_pending_rename_escape_first_cancels_marked_text(cx: &mut TestAppContext) {
    let (shell, mut cx, mut lines) = super::ready_root(cx, "default");
    let id = snapshot_pending(&shell, &mut cx, &mut lines);
    cx.simulate_keystrokes("d r");
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.replace_and_mark_text_in_range(None, "\u{306b}\u{307b}", Some(1..1), window, cx);
        });
    });
    cx.simulate_keystrokes("escape");
    assert!(!closed(&mut lines, id));
    receive(
        &shell,
        &mut cx,
        Event::Operations(format!(
            r#"{{"t":"menuaction","id":{id},"op":"snapshot","ok":true}}"#
        )),
    );
    super::draw(&mut cx);
    assert_eq!(editing(&shell, &mut cx).unwrap().1, "dr.txt");
    cx.simulate_keystrokes("escape");
    assert!(editing(&shell, &mut cx).is_none());
    close(&shell, &mut cx);
}
