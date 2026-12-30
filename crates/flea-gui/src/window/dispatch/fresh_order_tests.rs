//! Fresh takes over the current scan even when an earlier scan of the same folder still answers.
use super::{
    answer_list, child, close, folders, name, open_deep, receive, serve, step, take_list, wait_out,
    Backend, BackendEvent, Reply, Step, DEEP, TOTAL, VIEWS,
};
use flea::json::{field_str, field_usize};
use gpui::TestAppContext;
use std::time::Duration;

#[derive(Clone, Copy, Debug)]
pub(super) enum Original {
    Deep,
    AtTop,
}

pub(super) fn check_superseded(cx: &mut TestAppContext, original: Original) {
    let mut failures = Vec::new();
    let all = folders(TOTAL);
    let target = format!("/files/{}", name(DEEP));
    for view in VIEWS {
        for (first_step, replacement) in [
            (Step::Up, Step::Retry),
            (Step::Reload, Step::Retry),
            (Step::Reload, Step::Back),
        ] {
            let (shell, mut cx, _) = open_deep(cx, view, 217.);
            if matches!(first_step, Step::Up) {
                step(&shell, &mut cx, 0, Step::OpenCursor);
                serve(&shell, &mut cx, 0, &target, &child());
            }

            let (backend, mut wire) = Backend::test_window_lines();
            shell.update(&mut cx, |shell, _| {
                shell.panes[0].as_mut().unwrap().backend = Some(backend);
            });
            let scenario = format!("{view} {first_step:?} -> {replacement:?} {original:?}");
            let reload_retry = matches!((&first_step, &replacement), (Step::Reload, Step::Retry));
            step(&shell, &mut cx, 0, first_step);
            let first = take_list(&mut wire);
            assert_eq!(
                field_str(&first, "select").as_deref(),
                Some(target.as_str()),
                "{scenario}"
            );
            wait_out(&shell, &mut cx, "/files");

            if matches!(replacement, Step::Back) {
                step(&shell, &mut cx, 0, Step::Open("/other".into()));
                assert_eq!(
                    field_str(&take_list(&mut wire), "path").as_deref(),
                    Some("/other")
                );
            }
            step(&shell, &mut cx, 0, replacement);
            let current = take_list(&mut wire);
            assert_eq!(field_str(&current, "path").as_deref(), Some("/files"));
            let current_select = field_str(&current, "select");
            assert_eq!(
                current_select.as_deref(),
                (!reload_retry).then_some(target.as_str()),
                "{scenario}"
            );
            let current_start = current_select.map_or(0, |_| deep_start(&current));
            cx.update(|window, cx| {
                shell.update(cx, |shell, cx| {
                    assert_eq!(shell.step(0, Step::Fresh, window, cx), Ok(false));
                })
            });
            std::iter::from_fn(&mut wire).for_each(drop);
            let stale = shell.read_with(&cx, |shell, _| {
                shell.panes[0].as_ref().unwrap().pane.greatest_listing + 1
            });
            let listing = stale + 1;
            match original {
                Original::AtTop => {
                    // The selected row was missing from the first scan.
                    let mut missing = all.clone();
                    missing.remove(DEEP);
                    answer_list(&shell, &mut cx, &first, &missing, 0, stale);
                    cx.advance_clock(Duration::from_millis(400));
                    cx.run_until_parked();
                }
                Original::Deep => {
                    answer_list(&shell, &mut cx, &first, &all, deep_start(&first), stale)
                }
            }
            let accepted_original = shell.read_with(&cx, |shell, _| {
                let pane = &shell.panes[0].as_ref().unwrap().pane;
                pane.greatest_listing == stale
                    || pane
                        .swap
                        .pending
                        .as_ref()
                        .is_some_and(|pending| pending.ready.is_some())
            });
            answer_list(&shell, &mut cx, &current, &all, current_start, listing);
            // The backend answers every top-window request from its latest scan.
            let top_count = std::iter::from_fn(&mut wire)
                .find(|line| {
                    field_str(line, "c").as_deref() == Some("window")
                        && field_usize(line, "start") == Some(0)
                })
                .map(|line| field_usize(&line, "count").unwrap());
            if let Some(count) = top_count {
                receive(
                    &shell,
                    &mut cx,
                    0,
                    BackendEvent::Reply(Reply::Rows {
                        start: 0,
                        rows: all[..count.min(TOTAL)].to_vec(),
                        listing,
                    }),
                );
            }
            cx.advance_clock(Duration::from_millis(400));
            cx.run_until_parked();
            // A helper that infers a window's generation from the pane would rescue a stuck swap.
            if !shell.read_with(&cx, |shell, _| shell.panes[0].as_ref().unwrap().pane.busy()) {
                serve(&shell, &mut cx, 0, "/files", &all);
            }
            let actual = shell.read_with(&cx, |shell, _| {
                let host = shell.panes[0].as_ref().unwrap();
                let pane = &host.pane;
                let scroll = host
                    .grid
                    .as_ref()
                    .filter(|grid| grid.view.visible)
                    .map_or(pane.scroll_y, |grid| grid.view.scroll);
                (
                    accepted_original,
                    pane.busy(),
                    pane.held.listing,
                    pane.held.row(pane.cursor).map(|row| row.name.clone()),
                    scroll,
                    host.selected.is_empty(),
                )
            });
            let expected = (false, false, listing, Some(name(0)), 0., true);
            if actual != expected {
                failures.push(format!("{scenario}: {actual:?}, expected {expected:?}"));
            }
            close(&shell, &mut cx);
        }
    }
    assert!(
        failures.is_empty(),
        "(accepted original, busy, listing, cursor, scroll, empty marks)\n{}",
        failures.join("\n")
    );
}

// The wire asks the backend to center the first window around the selected deep row.
fn deep_start(list: &str) -> usize {
    let first = field_usize(list, "first").unwrap();
    assert!((1..=DEEP).contains(&first), "{list}");
    (DEEP - first / 2).min(TOTAL - first)
}
