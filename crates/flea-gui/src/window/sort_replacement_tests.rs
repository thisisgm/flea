//! Drive the sort's count and rows separately across a replacement listing.
use super::{land, mount, request, Backend, Entity, Event, Json, Reply, RowFacts, Shell, Step};
use crate::{
    navigation::{folder_state::Order, sort::Snapshot},
    pane::Kind,
    window::startup::LISTING_WAIT_MS,
};
use gpui::{TestAppContext, VisualTestContext};
use std::time::Duration;

const DESCENDING: Order = Order {
    key: "name",
    desc: true,
};
const MODIFIED: Order = Order {
    key: "mtime",
    desc: true,
};

fn send(shell: &Entity<Shell>, cx: &mut VisualTestContext, event: Event) {
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.receive(0, event, window, cx)));
    cx.run_until_parked();
}

fn step(shell: &Entity<Shell>, cx: &mut VisualTestContext, action: Step, sent: bool) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            assert_eq!(shell.step(0, action, window, cx), Ok(sent));
        })
    });
}

fn listed(path: &str, total: usize) -> Reply {
    Reply::Listed {
        path: path.into(),
        total,
    }
}

fn rows(listing: usize, start: usize, names: impl IntoIterator<Item = String>) -> Reply {
    Reply::Rows {
        start,
        rows: names
            .into_iter()
            .map(|name| RowFacts {
                name,
                dir: true,
                ..Default::default()
            })
            .collect(),
        listing,
    }
}

fn number(command: &Json, field: &str) -> usize {
    let Some(Json::Num(value)) = command.get(field) else {
        panic!("wire command has no numeric {field}");
    };
    value.parse().unwrap()
}

fn numbered(shell: &Entity<Shell>, cx: &mut VisualTestContext, command: &Json, reply: Reply) {
    send(
        shell,
        cx,
        Event::Numbered {
            request: number(command, "pickerGen"),
            event: Box::new(Event::Reply(reply)),
        },
    );
}

fn global_writes(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> usize {
    shell.read_with(cx, |shell, _| {
        let writer = shell.panes[0].as_ref().unwrap().nav.writer.borrow();
        writer
            .patches
            .iter()
            .filter(|patch| flea::jsondoc::parse(patch).unwrap().get("sort").is_some())
            .count()
    })
}

fn assert_order(list: &Json, path: &str, order: Order) {
    assert_eq!(list.get("path").and_then(Json::as_str), Some(path));
    assert_eq!(list.get("by").and_then(Json::as_str), Some(order.key));
    assert_eq!(list.get("desc").and_then(Json::as_bool), Some(order.desc));
}

fn land_replacement(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    list: &Json,
    path: &str,
    listing: usize,
    order: Order,
) {
    numbered(shell, cx, list, listed(path, 2));
    numbered(
        shell,
        cx,
        list,
        rows(listing, 0, ["Empty".into(), "A".into()]),
    );
    assert_landed(shell, cx, path, listing, order);
}

fn assert_landed(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    path: &str,
    listing: usize,
    order: Order,
) {
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.pane.held.listing, listing);
        assert_eq!(
            host.nav.sort_snapshot(&host.pane).unwrap(),
            Snapshot {
                path: path.into(),
                order
            }
        );
    });
}

#[derive(Clone, Copy)]
enum Replacement {
    Split,
    Retry,
    AskAgain,
}

fn keeps_choice(cx: &mut TestAppContext, replacement: Replacement, remember: bool) {
    let (backend, mut wire) = Backend::test_window_lines();
    let (shell, mut cx) = mount(backend, cx, remember);
    while wire().is_some() {}
    step(&shell, &mut cx, Step::SortReverse, true);
    let sort = request(&mut wire, "sort");
    assert_eq!(sort.get("desc").and_then(Json::as_bool), Some(true));
    request(&mut wire, "window");
    if matches!(replacement, Replacement::Split) {
        send(&shell, &mut cx, Event::Reply(listed("/work", 2)));
        shell.read_with(&cx, |shell, _| {
            let swap = &shell.panes[0].as_ref().unwrap().pane.swap;
            assert!(swap.sorts_out.is_empty());
            assert_eq!(swap.unheld_total, Some(2));
        });
    }
    step(&shell, &mut cx, Step::Reload, true);
    let reload = request(&mut wire, "list");
    assert_order(&reload, "/work", DESCENDING);
    assert_eq!(reload.get("select").and_then(Json::as_str), Some("/work/A"));
    step(&shell, &mut cx, Step::Fresh, false);
    if !matches!(replacement, Replacement::Split) {
        send(&shell, &mut cx, Event::Reply(listed("/work", 2)));
    }
    send(
        &shell,
        &mut cx,
        Event::Reply(rows(4, 0, ["Empty".into(), "A".into()])),
    );
    shell.read_with(&cx, |shell, _| {
        let pane = &shell.panes[0].as_ref().unwrap().pane;
        assert_eq!(pane.held.listing, 3);
        assert!(pane.swap.pending.as_ref().unwrap().total.is_none());
    });

    let first = number(&reload, "first");
    // A stays the reload's anchor after the new directories sort ahead of it.
    let top_rows = || rows(5, 0, (1..=first).rev().map(|index| format!("D{index:04}")));
    let deep_rows = rows(
        5,
        1,
        (1..first)
            .rev()
            .map(|index| format!("D{index:04}"))
            .chain(["A".into()]),
    );
    numbered(&shell, &mut cx, &reload, listed("/work", first + 1));
    numbered(&shell, &mut cx, &reload, deep_rows);
    let top = request(&mut wire, "window");
    assert_eq!(number(&top, "start"), 0);
    assert_eq!(
        global_writes(&shell, &mut cx),
        0,
        "a deep pair must wait for the top window"
    );

    match replacement {
        Replacement::Split => {
            send(&shell, &mut cx, Event::Reply(top_rows()));
            assert_landed(&shell, &mut cx, "/work", 5, DESCENDING);
        }
        Replacement::Retry | Replacement::AskAgain => {
            cx.advance_clock(Duration::from_millis(LISTING_WAIT_MS + 1));
            cx.run_until_parked();
            shell.read_with(&cx, |shell, _| {
                let pane = &shell.panes[0].as_ref().unwrap().pane;
                assert_eq!(pane.state.kind, Kind::Waiting);
                assert!(pane.swap.pending.as_ref().unwrap().ready.is_some());
            });
            if matches!(replacement, Replacement::Retry) {
                step(&shell, &mut cx, Step::Retry, true);
            } else {
                cx.update(|window, cx| {
                    shell.update(cx, |shell, cx| {
                        let host = shell.panes[0].as_mut().unwrap();
                        host.nav.ask_again(&mut host.pane);
                        shell.run_navigation(0, window, cx);
                    })
                });
            }
            let next = request(&mut wire, "list");
            assert_order(&next, "/work", DESCENDING);
            send(&shell, &mut cx, Event::Reply(top_rows()));
            assert_eq!(
                global_writes(&shell, &mut cx),
                0,
                "the abandoned top window cannot commit"
            );
            land_replacement(&shell, &mut cx, &next, "/work", 6, DESCENDING);
        }
    }
    let count = global_writes(&shell, &mut cx);
    if remember {
        shell.read_with(&cx, |shell, _| {
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!(host.nav.folders.borrow().get("/work"), Some(DESCENDING));
        });
    }
    let expected = if remember {
        Order::default()
    } else {
        DESCENDING
    };
    step(&shell, &mut cx, Step::Open("/work/A".into()), true);
    let child = request(&mut wire, "list");
    assert_eq!(
        (count, child.get("desc").and_then(Json::as_bool)),
        (usize::from(!remember), Some(expected.desc)),
        "only the replacement's commit may publish the chosen fallback"
    );
    assert_order(&child, "/work/A", expected);
    land_replacement(&shell, &mut cx, &child, "/work/A", 7, expected);
    assert_eq!(global_writes(&shell, &mut cx), count);
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn sort_split_reload_preserves_the_choice(cx: &mut TestAppContext) {
    keeps_choice(cx, Replacement::Split, false);
}

#[gpui::test]
fn sort_retry_preserves_the_choice(cx: &mut TestAppContext) {
    keeps_choice(cx, Replacement::Retry, false);
}

#[gpui::test]
fn sort_ask_again_preserves_the_choice(cx: &mut TestAppContext) {
    keeps_choice(cx, Replacement::AskAgain, false);
}

#[gpui::test]
fn sort_replacements_leave_the_fallback_alone_with_folder_memory(cx: &mut TestAppContext) {
    for replacement in [
        Replacement::Split,
        Replacement::Retry,
        Replacement::AskAgain,
    ] {
        keeps_choice(cx, replacement, true);
    }
}

#[gpui::test]
fn sort_choice_does_not_follow_a_tab_restore(cx: &mut TestAppContext) {
    let (backend, mut wire) = Backend::test_lines();
    let (shell, mut cx) = mount(backend, cx, false);
    while wire().is_some() {}
    step(&shell, &mut cx, Step::SortReverse, true);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let host = shell.panes[0].as_mut().unwrap();
            let snapshot = Snapshot {
                path: "/work".into(),
                order: DESCENDING,
            };
            assert_eq!(
                host.nav.restore_sort_snapshot(&mut host.pane, &snapshot),
                Ok(true)
            );
            shell.run_navigation(0, window, cx);
        })
    });
    let restored = request(&mut wire, "list");
    assert_order(&restored, "/work", DESCENDING);
    land_replacement(&shell, &mut cx, &restored, "/work", 5, DESCENDING);
    assert_eq!(global_writes(&shell, &mut cx), 0);
}

#[gpui::test]
fn sort_choice_does_not_follow_the_root_into_recent(cx: &mut TestAppContext) {
    let (backend, mut wire) = Backend::test_lines();
    let (shell, mut cx) = mount(backend, cx, false);
    step(&shell, &mut cx, Step::Open("/".into()), true);
    land(&shell, &mut cx, "/", 4, &["work"]);
    while wire().is_some() {}
    step(&shell, &mut cx, Step::SortColumn("mtime".into()), true);
    let sort = request(&mut wire, "sort");
    assert_eq!(sort.get("by").and_then(Json::as_str), Some(MODIFIED.key));
    assert_eq!(
        sort.get("desc").and_then(Json::as_bool),
        Some(MODIFIED.desc)
    );
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.recent_open(0, Vec::new(), window, cx))
    });
    let recent = request(&mut wire, "listpaths");
    numbered(&shell, &mut cx, &recent, listed("/", 0));
    numbered(&shell, &mut cx, &recent, rows(6, 0, []));
    assert_landed(&shell, &mut cx, "/", 6, MODIFIED);
    assert_eq!(global_writes(&shell, &mut cx), 0);
}

#[gpui::test]
fn sort_choice_does_not_follow_a_different_folder_or_order(cx: &mut TestAppContext) {
    let (backend, mut wire) = Backend::test_lines();
    let (shell, mut cx) = mount(backend, cx, false);
    while wire().is_some() {}
    step(&shell, &mut cx, Step::SortReverse, true);
    step(&shell, &mut cx, Step::Open("/work/A".into()), true);
    let child = request(&mut wire, "list");
    assert_order(&child, "/work/A", Order::default());
    land_replacement(&shell, &mut cx, &child, "/work/A", 5, Order::default());
    assert_eq!(global_writes(&shell, &mut cx), 0);

    step(&shell, &mut cx, Step::SortReverse, true);
    shell.update(&mut cx, |shell, _| {
        shell.panes[0].as_mut().unwrap().nav.order = MODIFIED;
    });
    step(&shell, &mut cx, Step::Reload, true);
    let reload = request(&mut wire, "list");
    assert_order(&reload, "/work/A", MODIFIED);
    land_replacement(&shell, &mut cx, &reload, "/work/A", 7, MODIFIED);
    assert_eq!(global_writes(&shell, &mut cx), 0);
}
