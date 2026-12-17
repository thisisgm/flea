use super::super::test_shell::{land, open_root, row, sent};
use crate::{backend::Event, state::Shell};
use flea::protocol::RowFacts;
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

#[gpui::test]
fn zero_match_filter_refuses_listing_actions_on_the_held_file(cx: &mut TestAppContext) {
    let (shell, cx) = open_root(cx, "default");
    land(
        &shell,
        cx,
        "/files",
        vec![file("report.pdf"), file("notes.txt")],
        1,
    );
    start_filter(&shell, cx, &[], 2);
    cx.simulate_keystrokes("enter");
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(!host.filter.owner.typing());
        assert_eq!(
            host.pane.held.row(host.pane.cursor).unwrap().name,
            "report.pdf"
        );
    });
    for keys in [
        "alt-enter",
        "ctrl-p",
        "f2",
        "space",
        "shift-f10",
        "c",
        "right",
    ] {
        sent();
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
        shell.read_with(cx, |shell, cx| {
            assert!(shell.properties.is_none(), "{keys}");
            assert!(!shell.output_showing(cx), "{keys}");
            assert!(shell.rename.edit.is_none(), "{keys}");
            assert!(shell.rename.paths.is_none(), "{keys}");
            assert!(!shell.quick_look_open(cx), "{keys}");
            assert!(shell.menu.captured.is_none(), "{keys}");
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
    // Even a selection retained from the old listing has no visible action targets.
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.panes[0].as_mut().unwrap().selected = vec![0, 1];
            assert!(!shell.open_compare(0, window, cx));
            shell.open_menu(0, Some(0), (20., 20.), window, cx);
            assert!(shell.menu.captured.is_none());
        })
    });
    sent();
    cx.simulate_keystrokes("f2");
    assert!(sent().iter().all(|line| !line.contains(r#""c":"paths""#)));
    shell.read_with(cx, |shell, _| {
        assert!(shell.rename.edit.is_none());
        assert!(shell.rename.paths.is_none());
    });
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn page_forward_does_not_enter_a_hidden_folder(cx: &mut TestAppContext) {
    let (shell, cx) = open_root(cx, "default");
    land(&shell, cx, "/files", vec![row("docs", true)], 1);
    start_filter(&shell, cx, &[], 1);
    cx.simulate_keystrokes("enter");
    sent();
    cx.simulate_keystrokes("right");
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.pane.place(), "/files");
        assert_eq!(
            host.status.as_ref(),
            shell.locale.catalog.tr("filter.row_hidden").as_str()
        );
    });
    assert!(sent().iter().all(|line| !line.contains(r#""c":"list""#)));
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn menu_bulk_rename_and_compare_drop_hidden_marks(cx: &mut TestAppContext) {
    let (shell, cx) = open_root(cx, "default");
    land(
        &shell,
        cx,
        "/files",
        vec![file("za.txt"), file("hidden.txt"), file("zb.txt")],
        1,
    );
    start_filter(&shell, cx, &[0, 2], 3);
    cx.simulate_keystrokes("down");
    shell.update(cx, |shell, _| {
        let host = shell.panes[0].as_mut().unwrap();
        assert_eq!(host.filter.shown.as_deref(), Some(&[0, 2][..]));
        host.selected = vec![0, 1, 2];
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
    shell.update(cx, |shell, _| {
        shell.panes[0].as_mut().unwrap().selected = vec![0, 1];
    });
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| assert!(!shell.open_compare(0, window, cx)))
    });
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn typing_filter_copy_path_resolves_the_visible_cursor(cx: &mut TestAppContext) {
    let (shell, cx) = open_root(cx, "default");
    land(&shell, cx, "/files", vec![file("a.txt"), file("z.txt")], 1);
    start_filter(&shell, cx, &[1], 2);
    cx.write_to_clipboard(ClipboardItem::new_string("old".into()));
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
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .as_deref(),
        Some("/files/z.txt")
    );
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}
