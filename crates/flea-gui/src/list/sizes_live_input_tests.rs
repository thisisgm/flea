use super::{settle::*, *};
use crate::{
    backend::{Event, Located},
    window::navigate::Step,
};
use flea::{jsondoc::Json, keys};

fn key(shell: &mut Shell, action: &str, chord: &str, window: &mut Window, cx: &mut Context<Shell>) {
    let binding = keys::binding_rows("default", keys::Frontend::Gui)
        .find(|binding| binding.action == action && binding.key == chord)
        .unwrap_or_else(|| panic!("no {action} binding on {chord}"));
    let event = crate::window::dispatch::test_shell::keystroke(binding);
    shell.key(&event, window, cx);
}

fn locate(id: u64, path: &str, index: usize) -> Event {
    Event::Located(Located {
        directory: PATH.into(),
        path: String::new(),
        index: -1,
        id: Some(id),
        transfer: 0,
        ok: true,
        matches: vec![(path.into(), index)],
    })
}

fn id(command: &Json) -> u64 {
    command.get("id").and_then(Json::as_f64).unwrap() as u64
}

fn sorted_window(count: usize) -> Vec<RowFacts> {
    [row("large", true, 90), row("small", true, 10)]
        .into_iter()
        .chain((2..count).map(|index| row(&format!("row-{index}"), false, 0)))
        .collect()
}

#[gpui::test]
fn abandoned_paths_hold_carry_and_rename_until_the_reply_drains(cx: &mut TestAppContext) {
    for refusal in [false, true] {
        let (backend, mut lines) = Backend::test_lines();
        let mut cx = cx.add_empty_window();
        let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
        cx.update(|window, cx| {
            entity.update(cx, |shell, cx| {
                mount_listing(shell, window, cx);
                let host = shell.panes[0].as_mut().unwrap();
                set_total(&mut host.pane, 20);
                *host.selected = vec![9];
                invert(shell, 3, window, cx);
                assert_eq!(paths_before_sort(&mut lines).len(), 1);
                assert_eq!(
                    shell.step(0, Step::SortColumn("name".into()), window, cx),
                    Ok(true)
                );
                assert_eq!(sorts(&mut lines).len(), 1);
                assert!(shell.carry_lift(window, cx));
                assert!(!shell.carry_pending(0, window, cx));
                *shell.panes[0].as_mut().unwrap().selected = vec![0, 1];
                assert!(shell.rename_open(0, 0, window, cx));
                assert_eq!(shell.rename.paths, None);
                assert!(commands(&mut lines, "paths").is_empty());
                let gate = shell.panes[0].as_ref().unwrap().nav.gate;
                assert!(gate.paths_pending);
                assert_eq!(gate.paths_orphans, 1);
                let event = if refusal {
                    Event::Refused {
                        operation: "stale".into(),
                        path: "paths".into(),
                        message: "stale rows".into(),
                        mode: 0,
                    }
                } else {
                    Event::Paths(vec!["/files/wrong".into()])
                };
                shell.receive(0, event, window, cx);
                let gate = shell.panes[0].as_ref().unwrap().nav.gate;
                assert!(!gate.paths_pending);
                assert_eq!(gate.paths_orphans, 0);
                assert!(!shell.carry_pending(0, window, cx));
                assert!(shell.rename.bulk.is_none());
                assert!(shell.rename_open(0, 0, window, cx));
                assert_eq!(commands(&mut lines, "paths").len(), 1);
            })
        });
    }
}

#[gpui::test]
fn reload_keeps_marks_when_it_supersedes_an_outstanding_size_paths(cx: &mut TestAppContext) {
    let (backend, mut lines) = Backend::test_lines();
    let mut cx = cx.add_empty_window();
    let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
    cx.update(|window, cx| {
        entity.update(cx, |shell, cx| {
            mount_listing(shell, window, cx);
            let host = shell.panes[0].as_mut().unwrap();
            let count = host.pane.first_count();
            let total = count + 3;
            let outside = count + 1;
            set_total(&mut host.pane, total);
            *host.selected = vec![0, outside];
            invert(shell, 3, window, cx);
            assert_eq!(paths_before_sort(&mut lines).len(), 1);
            assert_eq!(shell.step(0, Step::Reload, window, cx), Ok(true));
            assert!(!shell.panes[0].as_ref().unwrap().nav.has_size_sort());
            assert_eq!(shell.panes[0].as_ref().unwrap().nav.gate.paths_orphans, 1);
            assert!(lines().is_none());
            shell.receive(0, Event::Paths(vec!["/files/wrong".into()]), window, cx);
            assert_eq!(commands(&mut lines, "paths").len(), 1);
            assert_eq!(shell.panes[0].as_ref().unwrap().nav.gate.paths_orphans, 0);
            shell.receive(0, Event::Paths(vec!["/files/row-2".into()]), window, cx);
            assert_eq!(commands(&mut lines, "list").len(), 1);
            landed(shell, 4, total, sorted_window(count), window, cx);
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!(host.selected, [1, 2]);
            assert!(!host.nav.gate.paths_pending);
            assert!(!host.nav.busy(&host.pane));
        })
    });
}

#[gpui::test]
fn select_all_queries_only_its_off_window_cursor_and_locates_it_after_sort(
    cx: &mut TestAppContext,
) {
    let (backend, mut lines) = Backend::test_lines();
    let mut cx = cx.add_empty_window();
    let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
    cx.update(|window, cx| {
        entity.update(cx, |shell, cx| {
            mount_listing(shell, window, cx);
            let host = shell.panes[0].as_mut().unwrap();
            let count = host.pane.first_count();
            let total = 100_000;
            set_total(&mut host.pane, total);
            host.pane.cursor = 500;
            *host.selected = (0..total).collect();
            invert(shell, 3, window, cx);
            let paths = paths_before_sort(&mut lines);
            assert_eq!(paths.len(), 1);
            assert_eq!(
                paths[0].get("rows").and_then(Json::as_array),
                Some([Json::Num("500".into())].as_slice())
            );
            shell.receive(0, Event::Paths(vec!["/files/cursor".into()]), window, cx);
            let sent = sorts(&mut lines);
            assert_eq!(
                sent[0].get("anchor").and_then(Json::as_str),
                Some("/files/cursor")
            );
            assert_eq!(sent[0].get("settle").and_then(Json::as_bool), Some(true));
            landed(shell, 4, total, sorted_window(count), window, cx);
            let locate_wire = commands(&mut lines, "locate");
            assert_eq!(locate_wire.len(), 1);
            assert_eq!(
                locate_wire[0].get("paths").and_then(Json::as_array),
                Some([Json::Str("/files/cursor".into())].as_slice())
            );
            shell.receive(
                0,
                locate(id(&locate_wire[0]), "/files/cursor", 900),
                window,
                cx,
            );
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!(host.pane.cursor, 900);
            assert!(host.selected.iter().copied().eq(0..total));
        })
    });
}

#[gpui::test]
fn off_window_invert_and_extend_replay_after_sorted_rows_land(cx: &mut TestAppContext) {
    for action in ["invertSelection", "extendDown", "cursorLast"] {
        let (backend, mut lines) = Backend::test_lines();
        let mut cx = cx.add_empty_window();
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
        cx.update(|window, cx| {
            entity.update(cx, |shell, cx| {
                shell.keyboard.context = flea::keys::Context::Listing;
                mount_listing(shell, window, cx);
                let host = shell.panes[0].as_mut().unwrap();
                let count = host.pane.first_count();
                let total = 100_000;
                set_total(&mut host.pane, total);
                let start = usize::from(action == "extendDown");
                host.pane.cursor = start;
                *host.selected = vec![start];
                invert(shell, 3, window, cx);
                assert_eq!(sorts(&mut lines).len(), 1);
                let chord = match action {
                    "invertSelection" => "V",
                    "extendDown" => "Down",
                    _ => "End",
                };
                key(shell, action, chord, window, cx);
                if action == "cursorLast" {
                    key(shell, "toggleSelect", "v", window, cx);
                }
                let host = shell.panes[0].as_ref().unwrap();
                assert_eq!(host.selected, [start]);
                assert_eq!(host.pane.cursor, start);
                assert!(host.input.has_queued());
                landed(shell, 4, total, sorted_window(count), window, cx);
                let host = shell.panes[0].as_ref().unwrap();
                let selected = host.selected.iter().copied();
                assert!(host.input.queued.is_none());
                if action == "invertSelection" {
                    assert!(selected.eq((0..total).filter(|&row| row != 1)));
                    assert_eq!(host.pane.cursor, 1);
                } else if action == "extendDown" {
                    assert!(selected.eq([0, 1]));
                    assert_eq!(host.pane.cursor, 1);
                } else {
                    assert!(selected.eq([1, total - 1]));
                    assert_eq!(host.pane.cursor, total - 1);
                }
            })
        });
    }
}

#[gpui::test]
fn locate_merges_a_live_toggle_and_honors_escape(cx: &mut TestAppContext) {
    for (action, expected) in [
        ("toggleSelect", vec![0, 1, 400]),
        ("remove-visible", vec![400]),
        ("remove-pending", vec![1]),
        ("escape", vec![]),
        ("escape-empty", vec![]),
    ] {
        let (backend, mut lines) = Backend::test_lines();
        let mut cx = cx.add_empty_window();
        let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
        cx.update(|window, cx| {
            entity.update(cx, |shell, cx| {
                shell.keyboard.context = flea::keys::Context::Listing;
                mount_listing(shell, window, cx);
                let host = shell.panes[0].as_mut().unwrap();
                let count = host.pane.first_count();
                set_total(&mut host.pane, 1000);
                *host.selected = if action == "escape-empty" {
                    vec![400]
                } else {
                    vec![0, 400]
                };
                invert(shell, 3, window, cx);
                assert_eq!(paths_before_sort(&mut lines).len(), 1);
                shell.receive(0, Event::Paths(vec!["/files/outside".into()]), window, cx);
                assert_eq!(sorts(&mut lines).len(), 1);
                landed(shell, 4, 1000, sorted_window(count), window, cx);
                let locate_wire = commands(&mut lines, "locate");
                assert_eq!(locate_wire.len(), 1);
                let host = shell.panes[0].as_mut().unwrap();
                if action == "remove-pending" {
                    host.pane.cursor = 400;
                    host.pane.requests.cancel();
                    let request = host.pane.anchor_window(400).unwrap();
                    let mut rows = vec![row("outside", false, 0)];
                    rows.extend(
                        (401..400 + request.count)
                            .map(|index| row(&format!("row-{index}"), false, 0)),
                    );
                    shell.receive(
                        0,
                        Event::Reply(PaneReply::Rows {
                            listing: 4,
                            start: 400,
                            rows,
                        }),
                        window,
                        cx,
                    );
                    let host = shell.panes[0].as_ref().unwrap();
                    assert_eq!(host.pane.held.row(400).unwrap().name, "outside");
                    assert_eq!(host.selected, [1]);
                } else if action == "remove-visible" {
                    host.pane.cursor = 1;
                } else {
                    host.pane.cursor = 0;
                }
                let key = if action.starts_with("escape") {
                    "escape"
                } else {
                    "toggleSelect"
                };
                assert!(shell.input_action(key, window, cx));
                shell.receive(
                    0,
                    locate(id(&locate_wire[0]), "/files/outside", 400),
                    window,
                    cx,
                );
                assert_eq!(shell.panes[0].as_ref().unwrap().selected, expected);
            })
        });
    }
}

#[gpui::test]
fn carry_gate_release_retries_owed_size_order(cx: &mut TestAppContext) {
    let (backend, mut lines) = Backend::test_lines();
    let mut cx = cx.add_empty_window();
    let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
    cx.update(|window, cx| {
        entity.update(cx, |shell, cx| {
            mount_listing(shell, window, cx);
            assert!(shell.carry_lift(window, cx));
            assert_eq!(commands(&mut lines, "paths").len(), 1);
            assert!(shell.panes[0].as_ref().unwrap().nav.gate.clip_pending);
            invert(shell, 3, window, cx);
            assert!(sorts(&mut lines).is_empty());
            shell.receive(0, Event::Paths(vec!["/files/clip".into()]), window, cx);
            assert!(!shell.panes[0].as_ref().unwrap().nav.gate.clip_pending);
            let sent = sorts(&mut lines);
            assert_eq!(sent.len(), 1);
            assert_eq!(
                sent[0].get("anchor").and_then(Json::as_str),
                Some("/files/small")
            );
        })
    });
}

#[path = "sizes_pending_input_tests.rs"]
mod pending;

#[path = "sizes_band_input_tests.rs"]
mod band;
