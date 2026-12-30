use super::super::{
    test_shell::{land, open_root, row, sent, status},
    Order,
};
use crate::{backend::Event, state::Shell, window::input::ActionEvent};
use flea::{
    keys::{sequence::Seat, Context},
    protocol::RowFacts,
};
use gpui::Platform as _;
use gpui::{ClipboardItem, Entity, TestAppContext, VisualTestContext};

fn filter_answer(shell: &Entity<Shell>, cx: &mut VisualTestContext, rows: &[usize], total: usize) {
    super::super::search_open_tests::line(
        shell,
        cx,
        &format!(
            r#"{{"t":"filtered","id":1,"query":"z","n":{total},"rows":{rows:?},"listing":1}}"#
        ),
    );
    cx.run_until_parked();
}

fn start_filter(shell: &Entity<Shell>, cx: &mut VisualTestContext, rows: &[usize], total: usize) {
    cx.simulate_keystrokes("/ z");
    assert!(sent().iter().any(|line| line.contains(r#""c":"filter""#)));
    filter_answer(shell, cx, rows, total);
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.filter.shown.as_deref(), Some(rows));
    });
}

fn file(name: &str) -> RowFacts {
    RowFacts {
        mode: 0o100644,
        icon: "text-x-generic".into(),
        ..row(name, false)
    }
}

fn assert_hidden_notice(shell: &Entity<Shell>, cx: &mut VisualTestContext, action: &str) {
    shell.update(cx, |shell, cx| {
        let catalog = shell.locale.catalog.clone();
        let notice = shell.status_messages(cx, |messages, _| messages.notice_text(&catalog));
        assert_eq!(notice, catalog.tr("filter.row_hidden"), "{action}");
    });
}

fn destructive_requests() -> Vec<String> {
    sent()
        .into_iter()
        .filter(|line| {
            matches!(
                flea::json::field_str(line, "c").as_deref(),
                Some("trash" | "menuaction")
            )
        })
        .collect()
}

#[gpui::test]
fn zero_match_filter_refuses_listing_actions_on_the_held_file(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "windows");
    land(
        &shell,
        &mut cx,
        "/files",
        vec![file("report.pdf"), file("notes.txt")],
        1,
    );
    start_filter(&shell, &mut cx, &[], 2);
    cx.simulate_keystrokes("enter");
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(!host.filter.owner.typing());
        assert_eq!(
            host.pane.held.row(host.pane.cursor).unwrap().name,
            "report.pdf"
        );
    });
    for keys in ["alt-enter", "ctrl-p", "f2", "space", "ctrl-enter"] {
        sent();
        shell.update(&mut cx, |shell, cx| shell.status_note("Before action", cx));
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
        assert_hidden_notice(&shell, &mut cx, keys);
        shell.read_with(&cx, |shell, cx| {
            assert!(shell.properties.is_none(), "{keys}");
            assert!(!shell.output_showing(cx), "{keys}");
            assert!(shell.rename.edit.is_none(), "{keys}");
            assert!(shell.rename.paths.is_none(), "{keys}");
            assert!(!shell.quick_look_open(cx), "{keys}");
            assert_eq!(shell.strip.tabs[0].count(), 1, "{keys}");
        });
        let lines = sent();
        assert!(
            lines.iter().all(|line| !matches!(
                flea::json::field_str(line, "c").as_deref(),
                Some("menuaction" | "paths" | "printoptions" | "list" | "open")
            )),
            "{keys} resolved a hidden target: {lines:?}"
        );
    }
    shell.update(&mut cx, |shell, _| {
        shell.panes[0].as_mut().unwrap().status = "Before menu".into();
    });
    cx.simulate_keystrokes("shift-f10");
    let hidden = shell.read_with(&cx, |shell, _| shell.locale.catalog.tr("filter.row_hidden"));
    assert_eq!(status(&shell, &mut cx), hidden);
    assert!(shell.read_with(&cx, |shell, _| shell.menu.captured.is_none()));

    // Even a selection retained from the old listing has no visible action targets.
    sent();
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            *shell.panes[0].as_mut().unwrap().selected = vec![0, 1];
            shell.status_note("Before Compare", cx);
            assert!(!shell.open_compare(0, window, cx));
        })
    });
    assert_hidden_notice(&shell, &mut cx, "Compare");
    assert!(sent().is_empty());
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_menu(0, Some(0), (20., 20.), window, cx);
            assert!(shell.menu.captured.is_none());
        })
    });
    sent();
    cx.simulate_keystrokes("f2");
    assert!(sent().iter().all(|line| !line.contains(r#""c":"paths""#)));
    shell.read_with(&cx, |shell, _| {
        assert!(shell.rename.edit.is_none());
        assert!(shell.rename.paths.is_none());
    });
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn zero_match_filter_cannot_mark_or_delete_the_held_file(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", vec![file("report.pdf")], 1);
    start_filter(&shell, &mut cx, &[], 1);
    cx.simulate_keystrokes("enter");
    for keys in ["delete", "shift-delete"] {
        shell.update(&mut cx, |shell, cx| shell.status_note("Before action", cx));
        sent();
        cx.simulate_keystrokes("v");
        assert!(shell.read_with(&cx, |shell, _| {
            shell.panes[0].as_ref().unwrap().selected.is_empty()
        }));
        cx.simulate_keystrokes(keys);
        assert_hidden_notice(&shell, &mut cx, keys);
        assert!(destructive_requests().is_empty(), "{keys}");
    }
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn destructive_actions_use_only_visible_marks_and_never_fall_back_to_the_cursor(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx) = open_root(cx, "default");
    land(
        &shell,
        &mut cx,
        "/files",
        vec![file("za.txt"), file("hidden.txt"), file("zb.txt")],
        1,
    );
    start_filter(&shell, &mut cx, &[0, 2], 3);
    cx.simulate_keystrokes("enter");
    for (keys, request) in [("delete", "trash"), ("shift-delete", "menuaction")] {
        shell.update(&mut cx, |shell, cx| {
            let host = shell.panes[0].as_mut().unwrap();
            assert_eq!(host.pane.cursor, 0);
            *host.selected = vec![1];
            shell.status_note("Before action", cx);
        });
        sent();
        cx.simulate_keystrokes(keys);
        assert_hidden_notice(&shell, &mut cx, keys);
        assert!(destructive_requests().is_empty(), "{keys}");

        shell.update(&mut cx, |shell, _| {
            *shell.panes[0].as_mut().unwrap().selected = vec![1, 2];
        });
        cx.simulate_keystrokes(keys);
        let lines = destructive_requests();
        assert_eq!(lines.len(), 1, "{keys}: {lines:?}");
        assert_eq!(
            flea::json::field_str(&lines[0], "c").as_deref(),
            Some(request)
        );
        if request == "menuaction" {
            assert_eq!(
                flea::json::field_str(&lines[0], "op").as_deref(),
                Some("snapshot")
            );
        }
        assert!(lines[0].contains(r#""rows":[2]"#), "{keys}: {lines:?}");
    }
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn zero_match_filter_refuses_mac_duplicate(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "mac");
    land(&shell, &mut cx, "/files", vec![file("report.pdf")], 1);
    start_filter(&shell, &mut cx, &[], 1);
    cx.simulate_keystrokes("enter");
    sent();
    cx.simulate_keystrokes("super-d");
    assert_hidden_notice(&shell, &mut cx, "super-d");
    assert!(sent()
        .iter()
        .all(|line| !line.contains(r#""c":"duplicate""#)));
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn zero_match_filter_refuses_open_tab_on_the_held_folder(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", vec![row("docs", true)], 1);
    start_filter(&shell, &mut cx, &[], 1);
    cx.simulate_keystrokes("enter");
    sent();
    cx.simulate_keystrokes("ctrl-enter");
    assert_hidden_notice(&shell, &mut cx, "ctrl-enter");
    assert_eq!(
        shell.read_with(&cx, |shell, _| shell.strip.tabs[0].count()),
        1
    );
    assert!(sent().iter().all(|line| !line.contains(r#""c":"list""#)));
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn pointed_open_tab_refuses_the_hidden_row_beside_a_visible_cursor(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(
        &shell,
        &mut cx,
        "/files",
        vec![row("z-folder", true), row("docs", true)],
        1,
    );
    start_filter(&shell, &mut cx, &[0], 2);
    cx.simulate_keystrokes("enter");
    sent();
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!(host.pane.cursor, 0);
            let mut event = ActionEvent::bare("openTab", Context::Listing);
            event.seat = Seat {
                listing: host.pane.held.listing as u64,
                cursor: 1,
                ..Default::default()
            };
            assert!(shell.dispatch_claimed(Order::Action(event), window, cx));
        });
    });
    assert_hidden_notice(&shell, &mut cx, "pointed openTab");
    assert_eq!(
        shell.read_with(&cx, |shell, _| shell.strip.tabs[0].count()),
        1
    );
    assert!(sent().iter().all(|line| !line.contains(r#""c":"list""#)));
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn page_forward_does_not_enter_a_hidden_folder(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", vec![row("docs", true)], 1);
    start_filter(&shell, &mut cx, &[], 1);
    cx.simulate_keystrokes("enter");
    sent();
    cx.simulate_keystrokes("right");
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.pane.place(), "/files");
        assert_eq!(
            host.status.as_ref(),
            shell.locale.catalog.tr("filter.row_hidden").as_str()
        );
    });
    assert!(sent().iter().all(|line| !line.contains(r#""c":"list""#)));
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn menu_bulk_rename_and_compare_drop_hidden_marks(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(
        &shell,
        &mut cx,
        "/files",
        vec![file("za.txt"), file("hidden.txt"), file("zb.txt")],
        1,
    );
    start_filter(&shell, &mut cx, &[0, 2], 3);
    cx.simulate_keystrokes("down");
    shell.update(&mut cx, |shell, _| {
        let host = shell.panes[0].as_mut().unwrap();
        assert_eq!(host.filter.shown.as_deref(), Some(&[0, 2][..]));
        *host.selected = vec![0, 1, 2];
    });
    cx.simulate_keystrokes("shift-f10");
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            assert_eq!(shell.menu.captured.as_ref().unwrap().rows, [0, 2]);
            shell.retire_menu(window, cx);
        })
    });
    sent();
    cx.simulate_keystrokes("f2");
    assert!(sent().iter().any(|line| line.contains(r#""rows":[0,2]"#)));
    shell.update(&mut cx, |shell, _| {
        *shell.panes[0].as_mut().unwrap().selected = vec![0, 1];
    });
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| assert!(!shell.open_compare(0, window, cx)))
    });
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn typing_filter_copy_path_resolves_the_visible_cursor(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(
        &shell,
        &mut cx,
        "/files",
        vec![file("a.txt"), file("z.txt")],
        1,
    );
    start_filter(&shell, &mut cx, &[1], 2);
    cx.platform().write_clipboard(
        gpui::ClipboardKind::Standard,
        ClipboardItem::new_string("old".into()),
    );
    sent();
    cx.simulate_keystrokes("ctrl-shift-c");
    let lines = sent();
    assert!(
        lines.iter().any(|line| line.contains(r#""rows":[1]"#)),
        "{lines:?}"
    );
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.receive(0, Event::Paths(vec!["/files/z.txt".into()]), window, cx);
        })
    });
    assert_eq!(
        cx.platform()
            .read_clipboard(gpui::ClipboardKind::Standard)
            .and_then(|item| item.text())
            .as_deref(),
        Some("/files/z.txt")
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
