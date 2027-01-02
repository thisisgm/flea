//! Wave 1 deterministic window-dispatch regression tests: sparse selection parity, menu handoff snapshot reuse, and transport failure resilience.
use super::super::{
    menudeliver_tests::{open, open_menu, select, wire, REG},
    menus_tests::{choose, home, reply, settle, validated},
    test_shell::{land, open_root},
};
use crate::backend::{Backend, Event, Failure};
use flea::protocol::RowFacts;
use gpui::TestAppContext;

fn make_sparse_rows(start: usize, count: usize) -> Vec<RowFacts> {
    (start..start + count)
        .map(|i| RowFacts {
            name: format!("file-{i:04}.txt"),
            mode: 0o100644,
            kind: "Plain text document".into(),
            ..Default::default()
        })
        .collect()
}

fn seed_sparse_listing(
    shell: &gpui::Entity<crate::state::Shell>,
    vcx: &mut gpui::VisualTestContext,
    total: usize,
    slice_start: usize,
    slice_count: usize,
) {
    land(shell, vcx, "/files", make_sparse_rows(0, slice_count), 1);
    shell.update(vcx, |shell, _| {
        let host = shell.panes[0].as_mut().unwrap();
        host.pane.held = std::rc::Rc::new(crate::list::pane::Held {
            listing: 1,
            total,
            start: slice_start,
            rows: make_sparse_rows(slice_start, slice_count),
        });
    });
}

#[gpui::test]
fn gate1_sparse_selection_parity_off_slice_filtered_and_over_512(cx: &mut TestAppContext) {
    // 1. Off-slice + resident marks under Alt+Enter (Windows preset) and Ctrl+I (Mac preset).
    for (preset, shortcut) in [("windows", "alt-enter"), ("mac", "ctrl-i")] {
        let (shell, mut vcx) = open_root(cx, preset);
        let mut sent = wire(&shell, &mut vcx);
        seed_sparse_listing(&shell, &mut vcx, 1000, 890, 20);
        shell.update(&mut vcx, |shell, _| {
            let host = shell.panes[0].as_mut().unwrap();
            *host.selected = vec![2, 900];
            host.pane.cursor = 900;
        });
        sent();
        vcx.simulate_keystrokes(shortcut);
        settle(&mut vcx);
        let lines = sent();
        let snap = lines
            .iter()
            .find(|l| l.contains(r#""op":"snapshot""#))
            .unwrap_or_else(|| panic!("{preset} {shortcut}: no snapshot in {lines:?}"));
        assert!(
            snap.contains(r#""listing":1"#) && snap.contains(r#""rows":[2,900]"#),
            "{preset} {shortcut}: off-slice mark 2 dropped: {snap}"
        );
        assert!(
            !lines.iter().any(|l| l.contains(r#""c":"window""#)),
            "must never fetch whole list into GUI: {lines:?}"
        );
        shell.update(&mut vcx, |shell, _| shell.stop_for_app_quit());
    }

    // 2. Zero resident marks + filter + >512 selection (600 marks, held slice only 890..910).
    let (shell, mut vcx) = open_root(cx, "windows");
    let mut sent = wire(&shell, &mut vcx);
    let wanted: Vec<usize> = (0..600).collect();
    seed_sparse_listing(&shell, &mut vcx, 1000, 890, 20);
    shell.update(&mut vcx, |shell, _| {
        let host = shell.panes[0].as_mut().unwrap();
        *host.selected = (0..605).collect();
        host.filter.shown = Some(std::rc::Rc::from(wanted.clone()));
        host.pane.cursor = 900;
    });
    sent();
    vcx.simulate_keystrokes("alt-enter");
    settle(&mut vcx);
    let lines = sent();
    let snap = lines
        .iter()
        .find(|l| l.contains(r#""op":"snapshot""#))
        .expect("snapshot sent for 600 non-resident filtered rows");
    let doc = flea::jsondoc::parse(snap).unwrap();
    let sent_rows: Vec<usize> = doc
        .get("rows")
        .and_then(|v| v.as_array())
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as usize)
        .collect();
    assert_eq!(
        sent_rows, wanted,
        "exact 600 filtered non-resident indices sent"
    );
    shell.update(&mut vcx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn gate1_context_menu_multiselect_reuses_snapshot_and_closes_once(cx: &mut TestAppContext) {
    let (shell, mut vcx) = open(cx);
    land(&shell, &mut vcx, "/files", home(), 1);
    select(&shell, &mut vcx, &[2, 3]);
    let mut sent = wire(&shell, &mut vcx);

    open_menu(&shell, &mut vcx, &[REG, REG]);
    let opened_lines = sent();
    let snap_lines: Vec<_> = opened_lines
        .iter()
        .filter(|l| l.contains(r#""op":"snapshot""#))
        .collect();
    assert_eq!(
        snap_lines.len(),
        1,
        "menu takes exactly 1 snapshot: {opened_lines:?}"
    );
    let id = flea::json::field_usize(snap_lines[0], "id").unwrap();

    choose(&shell, &mut vcx, "properties");
    sent();
    validated(
        &shell,
        &mut vcx,
        "properties",
        &["/files/notes.txt", "/files/todo.md"],
    );
    let handoff_lines = sent();
    assert!(
        !handoff_lines.iter().any(|l| l.contains(r#""op":"close""#)),
        "menu->Properties handoff must not close snapshot: {handoff_lines:?}"
    );
    assert!(
        !handoff_lines
            .iter()
            .any(|l| l.contains(r#""op":"snapshot""#)),
        "menu->Properties handoff must not take second snapshot: {handoff_lines:?}"
    );
    assert_eq!(
        handoff_lines,
        [format!(
            r#"{{"c":"menuaction","op":"properties","id":{id}}}"#
        )]
    );

    reply(
        &shell,
        &mut vcx,
        &format!(
            r#"{{"t":"menuaction","op":"properties","id":{id},"ok":true,"kindCounts":{{"text":2}},"kinds":"2 texts","parent":"/files","bytes":200,"newestEpoch":1758835200,"oldestEpoch":1750000000,"partial":false,"done":true}}"#
        ),
    );
    settle(&mut vcx);
    assert!(shell.read_with(&vcx, |s, _| s.properties.as_ref().unwrap().ready()));
    sent();

    vcx.simulate_keystrokes("escape");
    settle(&mut vcx);
    let close_lines = sent();
    assert_eq!(
        close_lines,
        [format!(r#"{{"c":"menuaction","op":"close","id":{id}}}"#)],
        "dismissal closes the reused snapshot ID exactly once"
    );
    assert!(shell.read_with(&vcx, |s, _| s.properties.is_none()));
    shell.update(&mut vcx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn gate2_send_failure_and_failed_drained_events_settle_owning_side_only(cx: &mut TestAppContext) {
    // 1. Synchronous send failure (backend = None) settles Properties immediately to localized refusal.
    let (shell, mut vcx) = open_root(cx, "windows");
    land(&shell, &mut vcx, "/files", home(), 1);
    select(&shell, &mut vcx, &[2]);
    shell.update(&mut vcx, |shell, _| {
        shell.panes[0].as_mut().unwrap().backend = None;
    });
    vcx.simulate_keystrokes("alt-enter");
    settle(&mut vcx);
    assert!(
        shell.read_with(&vcx, |s, _| s.properties.as_ref().unwrap().ready()),
        "sync send failure must settle Properties out of Working"
    );
    shell.update(&mut vcx, |shell, _| shell.stop_for_app_quit());

    // 2. Unrelated side Failed/Drained is ignored; owning side Failed/Drained settles active walk partial.
    for event_kind in [0u8, 1u8] {
        let (shell, mut vcx) = open_root(cx, "windows");
        land(&shell, &mut vcx, "/files", home(), 1);
        select(&shell, &mut vcx, &[0]);
        let mut sent = wire(&shell, &mut vcx);
        vcx.simulate_keystrokes("alt-enter");
        settle(&mut vcx);
        let id = sent()
            .iter()
            .find_map(|l| {
                l.contains(r#""op":"snapshot""#)
                    .then(|| flea::json::field_usize(l, "id"))
                    .flatten()
            })
            .unwrap();
        reply(
            &shell,
            &mut vcx,
            &format!(r#"{{"t":"menuaction","op":"snapshot","id":{id},"ok":true}}"#),
        );
        reply(
            &shell,
            &mut vcx,
            &format!(
                r#"{{"t":"menuaction","op":"properties","id":{id},"ok":true,"directory":true,"path":"/files/alpha","bytes":4096}}"#
            ),
        );
        reply(
            &shell,
            &mut vcx,
            &format!(
                r#"{{"t":"menuaction","op":"contents","id":{id},"ok":true,"bytes":1024,"items":3,"done":false,"partial":false}}"#
            ),
        );

        // Unrelated side (1) terminal event must NOT settle side 0's active walk!
        shell.update_in(&mut vcx, |shell, window, cx| {
            let ev = if event_kind == 0 {
                Event::Drained
            } else {
                Event::Failed(Failure {
                    key: "window.backend_stopped",
                    detail: String::new(),
                })
            };
            shell.receive(1, ev, window, cx);
        });
        let still_counting = shell.read_with(&vcx, |s, _| {
            let card = s
                .properties
                .as_ref()
                .unwrap()
                .card()
                .card(&s.locale.catalog);
            format!("{card:?}").contains("counting")
        });
        assert!(still_counting, "unrelated side must not affect side 0 walk");

        // Owning side (0) terminal event settles the active walk at its last partial floor!
        shell.update_in(&mut vcx, |shell, window, cx| {
            let ev = if event_kind == 0 {
                Event::Drained
            } else {
                Event::Failed(Failure {
                    key: "window.backend_stopped",
                    detail: String::new(),
                })
            };
            shell.receive(0, ev, window, cx);
        });
        let settled_after = shell.read_with(&vcx, |s, _| {
            let card = s
                .properties
                .as_ref()
                .unwrap()
                .card()
                .card(&s.locale.catalog);
            let dump = format!("{card:?}");
            !dump.contains("counting") && dump.contains("1,024 bytes")
        });
        assert!(
            settled_after,
            "owning side terminal event settles walk at last partial floor"
        );
        shell.update(&mut vcx, |shell, _| shell.stop_for_app_quit());
    }

    // 3. Busy/stale listing is refused explicitly without opening a dead card.
    let (shell, mut vcx) = open_root(cx, "windows");
    let (backend, _rx) = Backend::test_lines();
    shell.update(&mut vcx, |shell, _| {
        let host = shell.panes[0].as_mut().unwrap();
        host.backend = Some(backend);
        host.pane.state.kind = crate::pane::states::Kind::Loading;
    });
    vcx.simulate_keystrokes("alt-enter");
    settle(&mut vcx);
    assert!(
        shell.read_with(&vcx, |s, _| s.properties.is_none()),
        "busy/stale listing must not open Properties"
    );
    shell.update(&mut vcx, |shell, _| shell.stop_for_app_quit());
}
