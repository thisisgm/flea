//! B8 and N5 regression tests: opening search via f / Ctrl+F / Ctrl+G closes a standing jump and preserves search highlights, and listing interaction after Enter drops pending jump moves.
use super::tests::{edit, frame, open, press, reply, Handle};
use crate::backend::Event as BackendEvent;
use flea::{
    protocol::{Reply, RowFacts},
    ui_logic_file_search::Kind,
};
use gpui::TestAppContext;
use std::rc::Rc;

fn sample_rows(names: &[&str]) -> Vec<RowFacts> {
    names
        .iter()
        .map(|name| RowFacts {
            name: (*name).into(),
            ..Default::default()
        })
        .collect()
}

fn open_with_rows(
    cx: &mut TestAppContext,
    names: &[&str],
) -> (Handle, impl FnMut() -> Option<String> + use<>) {
    let (handle, mut read) = open(cx);
    edit(cx, handle, |shell, _, _| {
        shell.panes[0].as_mut().unwrap().pane.held = Rc::new(crate::pane::Held {
            listing: 2,
            total: names.len(),
            start: 0,
            rows: sample_rows(names),
        });
    });
    frame(cx, handle);
    while read().is_some() {}
    (handle, read)
}

fn stand_jump(cx: &mut TestAppContext, handle: Handle) {
    press(cx, handle, ";", Some(";"), false, false);
    press(cx, handle, "t", Some("t"), false, false);
    press(cx, handle, "a", Some("a"), false, false);
    let id = edit(cx, handle, |shell, _, _| {
        shell.panes[0]
            .as_ref()
            .unwrap()
            .jump
            .owner
            .oldest()
            .unwrap()
            + 1
    });
    reply(
        cx,
        handle,
        &format!(
            r#"{{"t":"fuzzyjumped","id":{id},"query":"ta","n":3,"rows":[0,2],"best":0,"listing":2,"ms":0.1}}"#
        ),
    );
    press(cx, handle, "enter", None, false, false);
    frame(cx, handle);
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.jump.owner.standing(), "jump must stand before search");
        assert!(
            shell.slots.strips[0].is_some(),
            "jump strip must be mounted"
        );
    });
}

fn assert_search_closed_jump(
    cx: &mut TestAppContext,
    key: &str,
    text: Option<&str>,
    control: bool,
    want_kind: Kind,
) {
    let (handle, _read) = open_with_rows(cx, &["tango.txt", "sun.txt", "zeta.md"]);
    stand_jump(cx, handle);
    press(cx, handle, key, text, control, false);
    frame(cx, handle);
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.search.owner.active(), "search must open");
        assert_eq!(host.search.owner.session.kind, want_kind);
        assert!(
            !host.jump.owner.up(),
            "opening search must close standing jump"
        );
        assert!(
            shell.slots.strips[0].is_none(),
            "opening search must unmount the stale jump strip"
        );
        assert!(
            host.jump.matches(host.pane.held.listing).is_none(),
            "opening search must clear jump matches"
        );
    });
}

#[gpui::test]
fn standing_jump_closes_on_f_key(cx: &mut TestAppContext) {
    assert_search_closed_jump(cx, "f", Some("f"), false, Kind::Names);
}

#[gpui::test]
fn standing_jump_closes_on_ctrl_f_key(cx: &mut TestAppContext) {
    assert_search_closed_jump(cx, "f", None, true, Kind::Names);
}

#[gpui::test]
fn standing_jump_closes_on_ctrl_g_key(cx: &mut TestAppContext) {
    assert_search_closed_jump(cx, "g", None, true, Kind::Contents);
}

#[gpui::test]
fn search_opened_over_standing_jump_keeps_search_highlights(cx: &mut TestAppContext) {
    let (handle, mut read) = open_with_rows(cx, &["tango.txt", "sun.txt", "zeta.md"]);
    stand_jump(cx, handle);
    while read().is_some() {}

    press(cx, handle, "f", Some("f"), false, false);
    press(cx, handle, "s", Some("s"), false, false);
    frame(cx, handle);

    let generation = edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.search.owner.active(), "search must be active");
        host.search.owner.session.r#gen as usize
    });
    let results = sample_rows(&["sub/sun.txt", "sub/sofa.txt", "sub/sta.txt"]);
    let total = results.len();
    reply(
        cx,
        handle,
        &format!(r#"{{"t":"listed","path":"/files","n":{total},"gen":{generation}}}"#),
    );
    edit(cx, handle, |shell, window, cx| {
        let reply = Reply::Rows {
            start: 0,
            listing: 10 + generation,
            rows: results,
        };
        shell.receive(0, BackendEvent::Session { generation, reply }, window, cx);
    });
    reply(
        cx,
        handle,
        &format!(
            r#"{{"t":"searched","n":{total},"scanned":3,"ms":1,"cancelled":false,"gen":{generation},"walking":false}}"#
        ),
    );
    frame(cx, handle);

    // If a stale jump survived, it would re-ask fuzzyjump over the search results; answer any such request so List renders its stale match set.
    let stale_asks: Vec<String> = std::iter::from_fn(&mut read)
        .filter(|line| line.contains("\"fuzzyjump\""))
        .collect();
    edit(cx, handle, |shell, window, cx| {
        let host = shell.panes[0].as_ref().unwrap();
        if let Some(first) = host.jump.owner.oldest() {
            let listing = host.pane.held.listing;
            let total = host.pane.held.total;
            for id in first..first + 4 {
                let line = format!(
                    r#"{{"t":"fuzzyjumped","id":{id},"query":"ta","n":{total},"rows":[2],"best":0,"ms":1,"listing":{listing}}}"#
                );
                shell.receive(
                    0,
                    crate::backend::Backend::test_reply_line(&line),
                    window,
                    cx,
                );
            }
        }
    });
    frame(cx, handle);

    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        let visible = host.list.borrow();
        let cursor_row = visible
            .visible()
            .iter()
            .find(|row| row.state.cursor)
            .expect("cursor row must be drawn");
        assert_eq!(cursor_row.index, 0, "cursor starts on sub/sun.txt");
        assert!(
            cursor_row.bold_match,
            "search result must keep its search highlight without stale jump masking"
        );
        assert!(
            !host.jump.owner.up() && shell.slots.strips[0].is_none(),
            "jump state and strip must stay closed during search"
        );
        assert!(
            stale_asks.is_empty(),
            "no stale fuzzyjump request may be sent over search results: {stale_asks:?}"
        );
    });
}

#[gpui::test]
fn enter_then_click_or_cursor_key_drops_pending_jump_move(cx: &mut TestAppContext) {
    // Case 1: Enter commits typing, then clicking the same row drops the pending cursor move.
    let (handle, _read) = open_with_rows(cx, &["note-0.txt", "zz-1.bin", "note-2.txt"]);
    press(cx, handle, "down", None, false, false);
    press(cx, handle, ";", Some(";"), false, false);
    press(cx, handle, "n", Some("n"), false, false);
    press(cx, handle, "enter", None, false, false);
    edit(cx, handle, |shell, _, cx| shell.commit_jump_typing(0, cx));
    reply(
        cx,
        handle,
        r#"{"t":"fuzzyjumped","id":1,"query":"n","n":3,"rows":[0,2],"best":0,"listing":2,"ms":0.1}"#,
    );
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(
            host.pane.cursor, 1,
            "click on same row after Enter must keep cursor"
        );
        assert_eq!(host.jump.matches(2).as_deref(), Some(&[0, 2][..]));
    });

    // Case 2: Enter commits typing, then Down + Up back to row 1 drops the pending cursor move.
    let (handle, _read) = open_with_rows(cx, &["note-0.txt", "zz-1.bin", "note-2.txt"]);
    press(cx, handle, "down", None, false, false);
    press(cx, handle, ";", Some(";"), false, false);
    press(cx, handle, "n", Some("n"), false, false);
    press(cx, handle, "enter", None, false, false);
    press(cx, handle, "down", None, false, false);
    press(cx, handle, "up", None, false, false);
    reply(
        cx,
        handle,
        r#"{"t":"fuzzyjumped","id":1,"query":"n","n":3,"rows":[0,2],"best":0,"listing":2,"ms":0.1}"#,
    );
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.pane.cursor, 1, "Down+Up after Enter must keep cursor");
        assert_eq!(host.jump.matches(2).as_deref(), Some(&[0, 2][..]));
    });
}

#[gpui::test]
fn enter_then_n_and_shift_n_back_to_start_drops_pending_jump_move(cx: &mut TestAppContext) {
    let (handle, _read) =
        open_with_rows(cx, &["note-0.txt", "zz-1.bin", "note-2.txt", "nap-3.txt"]);
    press(cx, handle, ";", Some(";"), false, false);
    press(cx, handle, "n", Some("n"), false, false);
    reply(
        cx,
        handle,
        r#"{"t":"fuzzyjumped","id":1,"query":"n","n":4,"rows":[0,2,3],"best":0,"listing":2,"ms":0.1}"#,
    );
    edit(cx, handle, |shell, _, _| {
        assert_eq!(shell.panes[0].as_ref().unwrap().pane.cursor, 0);
    });

    // Edit query, commit with Enter while answer id=2 is still pending, then cycle n -> N back to row 0.
    press(cx, handle, "a", Some("a"), false, false);
    press(cx, handle, "enter", None, false, false);
    press(cx, handle, "n", Some("n"), false, false);
    edit(cx, handle, |shell, _, _| {
        assert_eq!(shell.panes[0].as_ref().unwrap().pane.cursor, 2);
    });
    press(cx, handle, "n", Some("N"), false, true);
    edit(cx, handle, |shell, _, _| {
        assert_eq!(shell.panes[0].as_ref().unwrap().pane.cursor, 0);
    });

    // Late answer arrives: highlights refresh to [3], cursor stays on user-chosen row 0.
    reply(
        cx,
        handle,
        r#"{"t":"fuzzyjumped","id":2,"query":"na","n":4,"rows":[3],"best":0,"listing":2,"ms":0.1}"#,
    );
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(
            host.pane.cursor, 0,
            "n then N back to starting row after Enter must keep cursor when late answer arrives"
        );
        assert_eq!(host.jump.matches(2).as_deref(), Some(&[3][..]));
    });
}

#[gpui::test]
fn list_selected_jump_cursor_match_bolds_while_selected_filter_row_does_not(
    cx: &mut TestAppContext,
) {
    let (handle, _read) = open_with_rows(cx, &["alpha.txt", "note-1.txt", "note-2.txt"]);
    // Establish the normal lone cursor-following selection on row 0 before jumping.
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_mut().unwrap();
        host.input.selection.only(&mut host.selected, 0);
    });
    press(cx, handle, ";", Some(";"), false, false);
    press(cx, handle, "n", Some("n"), false, false);
    reply(
        cx,
        handle,
        r#"{"t":"fuzzyjumped","id":1,"query":"n","n":3,"rows":[1,2],"best":0,"listing":2,"ms":0.1}"#,
    );
    frame(cx, handle);
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.pane.cursor, 1);
        assert_eq!(host.selected, vec![1]);
        let list = host.list.borrow();
        let cursor_row = list
            .visible()
            .iter()
            .find(|row| row.index == 1)
            .expect("jump cursor row must be visible");
        assert!(cursor_row.state.cursor && cursor_row.state.selected);
        assert!(
            cursor_row.bold_match,
            "selected matching cursor row in jump mode must bold its matched characters"
        );
        assert!(
            cursor_row
                .prepared
                .as_ref()
                .and_then(|p| p.bold.get())
                .is_some(),
            "bold glyph run must be shaped for selected matching jump cursor row"
        );
    });

    // Move onto a non-matching selected row while jump stands: must not bold.
    press(cx, handle, "enter", None, false, false);
    press(cx, handle, "up", None, false, false);
    frame(cx, handle);
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        let list = host.list.borrow();
        let row0 = list
            .visible()
            .iter()
            .find(|row| row.index == 0)
            .expect("row 0 visible");
        assert!(row0.state.cursor && row0.state.selected);
        assert!(
            !row0.bold_match,
            "non-matching jump cursor row must not bold"
        );
    });

    // Close jump and switch to filter mode with a selected cursor row: filter stays unbolded.
    press(cx, handle, "escape", None, false, false);
    press(cx, handle, "/", Some("/"), false, false);
    press(cx, handle, "n", Some("n"), false, false);
    let filter_id = edit(cx, handle, |shell, _, _| {
        shell.panes[0]
            .as_ref()
            .unwrap()
            .filter
            .owner
            .oldest()
            .unwrap()
    });
    reply(
        cx,
        handle,
        &format!(
            r#"{{"t":"filtered","id":{filter_id},"query":"n","n":3,"rows":[1,2],"ms":0.01,"listing":2}}"#
        ),
    );
    press(cx, handle, "enter", None, false, false);
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_mut().unwrap();
        host.selected.clear();
        host.selected.push(1);
        host.input.selection.sync(&host.selected);
    });
    frame(cx, handle);
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        let list = host.list.borrow();
        let cursor_row = list
            .visible()
            .iter()
            .find(|row| row.state.cursor)
            .expect("filter cursor row visible");
        assert!(cursor_row.state.selected);
        assert!(
            !cursor_row.bold_match,
            "selected cursor row under filter mode must stay unbolded"
        );
    });
}
