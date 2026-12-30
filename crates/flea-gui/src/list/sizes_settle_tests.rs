use super::*;
use crate::{backend::Event, navigation::anchor::Anchor, window::navigate::Step};
use flea::jsondoc::Json;
use std::rc::Rc;

pub(super) fn commands(lines: &mut impl FnMut() -> Option<String>, kind: &str) -> Vec<Json> {
    std::iter::from_fn(lines)
        .map(|wire| flea::jsondoc::parse(&wire).unwrap())
        .filter(|line| line.get("c").and_then(Json::as_str) == Some(kind))
        .collect()
}

pub(super) fn paths_before_sort(lines: &mut impl FnMut() -> Option<String>) -> Vec<Json> {
    let wire: Vec<_> = std::iter::from_fn(lines).collect();
    assert!(!wire.iter().any(|line| line.contains(r#""c":"sort""#)));
    let mut wire = wire.into_iter();
    commands(&mut || wire.next(), "paths")
}

pub(super) fn set_total(pane: &mut crate::pane::Pane, total: usize) {
    pane.held = Rc::new(Held {
        listing: pane.held.listing,
        start: pane.held.start,
        rows: pane.held.rows.clone(),
        total,
    });
}

pub(super) fn landed(
    shell: &mut Shell,
    listing: usize,
    total: usize,
    rows: Vec<RowFacts>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.receive(
        0,
        Event::Reply(PaneReply::Listed {
            path: PATH.into(),
            total,
        }),
        window,
        cx,
    );
    shell.receive(
        0,
        Event::Reply(PaneReply::Rows {
            listing,
            start: 0,
            rows,
        }),
        window,
        cx,
    );
}

pub(super) fn invert(
    shell: &mut Shell,
    listing: usize,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    sized(shell, listing, 0, 10, window, cx);
    sized(shell, listing, 1, 90, window, cx);
}

fn ordered() -> Vec<RowFacts> {
    vec![row("large", true, 2), row("small", true, 1)]
}

#[gpui::test]
fn cursor_and_marks_changed_during_sort_win_on_landing(cx: &mut TestAppContext) {
    let (backend, mut lines) = Backend::test_lines();
    let mut cx = cx.add_empty_window();
    let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
    cx.update(|window, cx| {
        entity.update(cx, |shell, cx| {
            mount_listing(shell, window, cx);
            *shell.panes[0].as_mut().unwrap().selected = vec![0];
            invert(shell, 3, window, cx);
            let sort = sorts(&mut lines);
            assert_eq!(sort.len(), 1);
            assert_eq!(
                sort[0].get("anchor").and_then(Json::as_str),
                Some("/files/small")
            );
            let host = shell.panes[0].as_mut().unwrap();
            host.pane.cursor = 1;
            *host.selected = vec![1];
            landed(shell, 4, 2, ordered(), window, cx);
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!(host.pane.held.row(host.pane.cursor).unwrap().name, "large");
            assert_eq!(host.selected, [0]);
        })
    });
}

#[gpui::test]
fn user_sort_discards_marks_captured_by_the_silent_sort(cx: &mut TestAppContext) {
    let (backend, mut lines) = Backend::test_lines();
    let mut cx = cx.add_empty_window();
    let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
    cx.update(|window, cx| {
        entity.update(cx, |shell, cx| {
            mount_listing(shell, window, cx);
            *shell.panes[0].as_mut().unwrap().selected = vec![0];
            invert(shell, 3, window, cx);
            assert_eq!(sorts(&mut lines).len(), 1);
            assert_eq!(
                shell.step(0, Step::SortColumn("name".into()), window, cx),
                Ok(true)
            );
            assert!(!shell.panes[0].as_ref().unwrap().nav.has_size_sort());
            let user_sort = sorts(&mut lines);
            assert_eq!(user_sort.len(), 1);
            assert!(user_sort[0].get("settle").is_none());
            landed(shell, 4, 2, ordered(), window, cx);
            landed(shell, 5, 2, ordered(), window, cx);
            let host = shell.panes[0].as_ref().unwrap();
            assert!(host.selected.is_empty());
            assert_eq!(host.pane.held.row(host.pane.cursor).unwrap().name, "large");
        })
    });
}

#[gpui::test]
fn failed_user_sort_leaves_no_paths_gate_after_the_stale_answer(cx: &mut TestAppContext) {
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
            assert!(shell.panes[0].as_ref().unwrap().nav.gate.paths_pending);
            assert_eq!(
                shell.step(0, Step::SortColumn("name".into()), window, cx),
                Ok(true)
            );
            shell.receive(
                0,
                Event::Refused {
                    operation: "sort".into(),
                    path: PATH.into(),
                    message: "refused".into(),
                    mode: 0,
                },
                window,
                cx,
            );
            shell.receive(0, Event::Paths(vec!["/files/away".into()]), window, cx);
            let host = shell.panes[0].as_ref().unwrap();
            assert!(!host.nav.gate.paths_pending);
            assert!(!host.nav.busy(&host.pane));
            assert_eq!(sorts(&mut lines).len(), 1);
        })
    });
}

#[gpui::test]
fn off_window_outline_paths_keep_each_current_mark_by_identity(cx: &mut TestAppContext) {
    let (backend, mut lines) = Backend::test_lines();
    let mut cx = cx.add_empty_window();
    let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
    cx.update(|window, cx| {
        entity.update(cx, |shell, cx| {
            mount_listing(shell, window, cx);
            let host = shell.panes[0].as_mut().unwrap();
            let count = host.pane.first_count();
            let total = count + 3;
            set_total(&mut host.pane, total);
            host.pane.cursor = 0;
            *host.selected = vec![0, count];
            invert(shell, 3, window, cx);
            let requests = paths_before_sort(&mut lines);
            assert_eq!(requests.len(), 1);
            assert_eq!(
                requests[0].get("rows"),
                flea::jsondoc::parse(&format!("[{count}]")).ok().as_ref()
            );
            let host = shell.panes[0].as_mut().unwrap();
            host.pane.cursor = count;
            *host.selected = vec![1, count];
            shell.receive(
                0,
                Event::Paths(vec!["/files/outer/leaf".into()]),
                window,
                cx,
            );
            let sent = sorts(&mut lines);
            assert_eq!(sent.len(), 1);
            assert_eq!(
                sent[0].get("anchor").and_then(Json::as_str),
                Some("/files/outer/leaf")
            );
            assert_eq!(
                sent[0].get("first").and_then(Json::as_f64),
                Some(count as f64)
            );
            let mut rows = vec![row("outer/leaf", false, 8), row("small", true, 1)];
            rows.extend((2..count).map(|index| row(&format!("row-{index}"), false, 0)));
            landed(shell, 4, total, rows, window, cx);
            let locate = commands(&mut lines, "locate");
            assert_eq!(locate.len(), 1);
            assert_eq!(
                locate[0].get("paths"),
                flea::jsondoc::parse(r#"["/files/large"]"#).ok().as_ref()
            );
            let id = locate[0].get("id").and_then(Json::as_f64).unwrap() as u64;
            shell.receive(
                0,
                Event::Located(crate::backend::Located {
                    directory: PATH.into(),
                    path: String::new(),
                    index: -1,
                    id: Some(id),
                    transfer: 0,
                    ok: true,
                    matches: vec![("/files/large".into(), count + 1)],
                }),
                window,
                cx,
            );
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!(
                host.pane.held.row(host.pane.cursor).unwrap().name,
                "outer/leaf"
            );
            assert_eq!(host.selected, [0, count + 1]);
        })
    });
}

#[gpui::test]
fn select_all_during_size_sort_needs_no_paths_or_locate(cx: &mut TestAppContext) {
    for during_sort in [false, true] {
        let (backend, mut lines) = Backend::test_lines();
        let mut cx = cx.add_empty_window();
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
        cx.update(|window, cx| {
            entity.update(cx, |shell, cx| {
                mount_listing(shell, window, cx);
                let total = 100_000;
                let host = shell.panes[0].as_mut().unwrap();
                set_total(&mut host.pane, total);
                if !during_sort {
                    *host.selected = (0..total).collect();
                }
                invert(shell, 3, window, cx);
                let wire: Vec<_> = std::iter::from_fn(&mut lines).collect();
                assert!(wire.iter().any(|line| line.contains(r#""c":"sort""#)));
                assert!(!wire.iter().any(|line| line.contains(r#""c":"paths""#)));
                let host = shell.panes[0].as_mut().unwrap();
                let count = host.pane.first_count();
                shell.keyboard.context = flea::keys::Context::Listing;
                if during_sort {
                    assert!(shell.input_action("selectAll", window, cx));
                }
                assert!(shell.input_action("toggleSelect", window, cx));
                let host = shell.panes[0].as_ref().unwrap();
                assert!(host.input.has_queued());
                assert_eq!(host.selected.len(), total);
                let mut rows = ordered();
                rows.extend((2..count).map(|index| row(&format!("row-{index}"), false, 0)));
                landed(shell, 4, total, rows, window, cx);
                assert!(commands(&mut lines, "locate").is_empty());
                let host = shell.panes[0].as_ref().unwrap();
                assert_eq!(host.pane.held.row(1).unwrap().name, "small");
                assert!(host
                    .selected
                    .iter()
                    .copied()
                    .eq((0..total).filter(|&row| row != 1)));
            })
        });
    }
}

#[test]
fn a_large_sparse_anchor_remaps_exact_ids_with_shuffled_answers() {
    let mut pane = crate::pane::Pane::new(PATH.into(), 620.);
    pane.held = Rc::new(Held {
        total: 20_000,
        listing: 3,
        start: 0,
        rows: vec![row("held", false, 0)],
    });
    let selected: Vec<_> = std::iter::once(0).chain((400..10_400).step_by(2)).collect();
    let mut anchor = Anchor::capture_size_sort(
        &pane,
        &selected,
        crate::navigation::anchor::SizeSort {
            listing: 3,
            order: DESCENDING,
        },
    );
    anchor.need_paths = Some(selected[1..].to_vec());
    let paths: Vec<_> = selected[1..]
        .iter()
        .map(|index| format!("/files/row-{index}"))
        .collect();
    anchor.fill_paths(&paths);
    pane.held = Rc::new(Held {
        total: 20_000,
        listing: 4,
        start: 50,
        rows: vec![row("held", false, 0)],
    });
    let mut remapped = Vec::new();
    assert_eq!(anchor.apply(&mut pane, &mut remapped), Some(paths.clone()));
    let mut matches: Vec<_> = paths
        .into_iter()
        .enumerate()
        .rev()
        .map(|(index, path)| (path, (index * 37 % 5000) * 3 + 100))
        .collect();
    let active = "/files/row-400";
    let removed = matches.iter().position(|(path, _)| path == active).unwrap();
    assert_eq!(matches.remove(removed).1, 100);
    anchor.located(&mut pane, &matches, &mut remapped, None);
    let work = crate::navigation::anchor::merge_work();
    const MAX_WORK_PER_MARK: usize = 12;
    assert!(work > 0 && work <= MAX_WORK_PER_MARK * (matches.len() + 1));
    assert!(remapped
        .iter()
        .copied()
        .eq(std::iter::once(50).chain((103..15_100).step_by(3))));
}
