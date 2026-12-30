//! A sort already on the wire cannot answer the listing Fresh takes over.
use super::{
    answer_list, close, folders, name, open_deep, receive, serve, stand, step, take_list, Backend,
    BackendEvent, Reply, RowFacts, Shell, Step, DEEP, TOTAL, VIEWS,
};
use crate::navigation::folder_state::Order;
use flea::json::{field_str, field_usize};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::time::Duration;

#[derive(Clone, Copy)]
enum Sort {
    SizeSettle,
    Reverse,
}

#[gpui::test]
fn fresh_reload_rejects_an_earlier_anchored_sort(cx: &mut TestAppContext) {
    check_reload(cx, Sort::SizeSettle);
}

#[gpui::test]
fn fresh_reload_rejects_an_earlier_row_zero_sort(cx: &mut TestAppContext) {
    check_reload(cx, Sort::Reverse);
}

#[gpui::test]
fn both_sorts_land_without_a_replacement_listing(cx: &mut TestAppContext) {
    let all = folders(TOTAL);
    for view in VIEWS {
        for sort in [Sort::SizeSettle, Sort::Reverse] {
            let (shell, mut cx, _) = open_deep(cx, view, 217.);
            prepare(&shell, &mut cx, sort, &all);
            let mut wire = watch_commands(&shell, &mut cx);
            let (start, first, listing, order) = start_sort(&shell, &mut cx, sort, &mut wire);
            let mut sorted = all.clone();
            if matches!(sort, Sort::Reverse) {
                sorted.reverse();
            } else {
                sorted.swap(DEEP - 2, DEEP - 1);
            }
            answer_sort(&shell, &mut cx, &sorted, start, first, listing);
            settle(&mut cx);
            serve(&shell, &mut cx, 0, "/files", &sorted);
            shell.read_with(&cx, |shell, _| {
                let host = shell.panes[0].as_ref().unwrap();
                assert_eq!(host.pane.held.listing, listing, "{view}");
                assert_eq!(host.nav.drawn_order(), order, "{view}");
                assert_eq!(host.nav.sort_snapshot(&host.pane).unwrap().order, order);
            });
            close(&shell, &mut cx);
        }
    }
}

fn check_reload(cx: &mut TestAppContext, sort: Sort) {
    let all = folders(TOTAL);
    let mut failures = Vec::new();
    for view in VIEWS {
        let (shell, mut cx, _) = open_deep(cx, view, 217.);
        prepare(&shell, &mut cx, sort, &all);
        let mut wire = watch_commands(&shell, &mut cx);
        let (start, first, stale, order) = start_sort(&shell, &mut cx, sort, &mut wire);
        set_first_window(&shell, &mut cx);
        step(&shell, &mut cx, 0, Step::Reload);
        let reload = take_list(&mut wire);
        assert_eq!(
            field_str(&reload, "select"),
            Some(format!("/files/{}", name(DEEP)))
        );
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                assert_eq!(shell.step(0, Step::Fresh, window, cx), Ok(false));
            })
        });
        let mut sorted = all.clone();
        let selected = if matches!(sort, Sort::Reverse) {
            // One folder sorts ahead of descending files. The scan replaced the file at the other end.
            sorted[1..TOTAL - 1].reverse();
            for row in &mut sorted[1..] {
                *row = super::super::row(&row.name, false);
            }
            sorted[TOTAL - 1].name = "m9999".into();
            398
        } else {
            sorted.swap(DEEP - 2, DEEP - 1);
            DEEP
        };
        assert_eq!(sorted[selected].name, name(DEEP));
        answer_sort(&shell, &mut cx, &sorted, start, first, stale);
        if matches!(sort, Sort::Reverse) {
            settle(&mut cx);
        }
        let first = field_usize(&reload, "first").unwrap();
        assert_eq!(first, 320);
        let listing = stale + 1;
        answer_list(
            &shell,
            &mut cx,
            &reload,
            &sorted,
            selected - first / 2,
            listing,
        );
        let top = std::iter::from_fn(&mut wire).find(|line| {
            field_str(line, "c").as_deref() == Some("window")
                && field_usize(line, "start") == Some(0)
        });
        if let Some(top) = &top {
            let count = field_usize(top, "count").unwrap();
            answer_rows(&shell, &mut cx, &sorted, 0, count, listing);
        }
        settle(&mut cx);
        let actual = shell.read_with(&cx, |shell, _| {
            let host = shell.panes[0].as_ref().unwrap();
            let pane = &host.pane;
            let scroll = host
                .grid
                .as_ref()
                .filter(|grid| grid.view.visible)
                .map_or(pane.scroll_y, |grid| grid.view.scroll);
            (
                top.is_some(),
                pane.busy(),
                pane.held.listing,
                pane.cursor,
                pane.held.row(pane.cursor).map(|row| row.name.clone()),
                scroll,
                host.selected.is_empty(),
                host.nav.drawn_order(),
                host.nav.sort_snapshot(pane).map(|snapshot| snapshot.order),
            )
        });
        let expected = (
            true,
            false,
            listing,
            0,
            Some(name(0)),
            0.,
            true,
            order,
            Ok(order),
        );
        if actual != expected {
            failures.push(format!("{view}: {actual:?}, expected {expected:?}"));
        }
        close(&shell, &mut cx);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn prepare(shell: &Entity<Shell>, cx: &mut VisualTestContext, sort: Sort, all: &[RowFacts]) {
    if matches!(sort, Sort::SizeSettle) {
        step(shell, cx, 0, Step::SortColumn("size".into()));
        let (first, listing) = shell.read_with(cx, |shell, _| {
            let pane = &shell.panes[0].as_ref().unwrap().pane;
            (pane.first_count(), pane.greatest_listing + 1)
        });
        answer_sort(shell, cx, all, 0, first, listing);
        stand(shell, cx, 0, DEEP, 217.);
    }
}

fn watch_commands(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> impl FnMut() -> Option<String> + use<> {
    let (backend, wire) = Backend::test_window_lines();
    shell.update(cx, |shell, _| {
        shell.panes[0].as_mut().unwrap().backend = Some(backend)
    });
    wire
}

fn start_sort(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    sort: Sort,
    wire: &mut impl FnMut() -> Option<String>,
) -> (usize, usize, usize, Order) {
    set_first_window(shell, cx);
    match sort {
        Sort::SizeSettle => cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                let host = shell.panes[0].as_mut().unwrap();
                host.nav.settle_size_order(&mut host.pane, &host.selected);
                shell.run_navigation(0, window, cx);
            })
        }),
        Sort::Reverse => step(shell, cx, 0, Step::SortReverse),
    }
    let sort_line = std::iter::from_fn(&mut *wire)
        .find(|line| field_str(line, "c").as_deref() == Some("sort"))
        .expect("sort command");
    assert_eq!(field_usize(&sort_line, "pickerGen"), None);
    let (start, first) = match sort {
        Sort::SizeSettle => {
            assert_eq!(
                field_str(&sort_line, "anchor"),
                Some(format!("/files/{}", name(DEEP)))
            );
            let first = field_usize(&sort_line, "first").unwrap();
            assert_eq!(first, 320);
            (DEEP - first / 2, first)
        }
        Sort::Reverse => {
            let window = std::iter::from_fn(wire)
                .find(|line| field_str(line, "c").as_deref() == Some("window"))
                .expect("sort's window command");
            assert_eq!(field_usize(&window, "start"), Some(0));
            (0, field_usize(&window, "count").unwrap())
        }
    };
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(!host.pane.busy());
        assert!(host.nav.sort_snapshot(&host.pane).is_err());
        (start, first, host.pane.greatest_listing + 1, host.nav.order)
    })
}

fn set_first_window(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update(cx, |shell, _| {
        let pane = &mut shell.panes[0].as_mut().unwrap().pane;
        pane.set_height(20. * pane.row_height());
    });
}

fn answer_sort(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    all: &[RowFacts],
    start: usize,
    count: usize,
    listing: usize,
) {
    receive(
        shell,
        cx,
        0,
        BackendEvent::Reply(Reply::Listed {
            path: "/files".into(),
            total: all.len(),
        }),
    );
    answer_rows(shell, cx, all, start, count, listing);
}

fn answer_rows(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    all: &[RowFacts],
    start: usize,
    count: usize,
    listing: usize,
) {
    receive(
        shell,
        cx,
        0,
        BackendEvent::Reply(Reply::Rows {
            start,
            rows: all[start..start + count].to_vec(),
            listing,
        }),
    );
}

fn settle(cx: &mut VisualTestContext) {
    cx.advance_clock(Duration::from_millis(400));
    cx.run_until_parked();
}
