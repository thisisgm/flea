//! Up reads the folder's latest visit, and a superseded step never costs the final folder its line.
use super::{
    child, close, folders, name, open_deep, receive, serve, stand, step, stood, DEEP, TOTAL, VIEWS,
};
use crate::{
    backend::{Backend, Event as BackendEvent},
    pane::Kind,
    state::Shell,
    window::{navigate::Step, startup::LISTING_WAIT_MS},
};
use flea::{
    json::{field_str, field_usize},
    protocol::{Reply, RowFacts},
};
use gpui::{Entity, TestAppContext, VisualTestContext};

#[path = "fresh_order_tests.rs"]
mod fresh_order;
#[path = "fresh_sort_tests.rs"]
mod fresh_sort;

#[gpui::test]
fn fresh_ignores_a_superseded_deep_listing(cx: &mut TestAppContext) {
    fresh_order::check_superseded(cx, fresh_order::Original::Deep);
}

#[gpui::test]
fn fresh_ignores_a_superseded_listing_at_the_top(cx: &mut TestAppContext) {
    fresh_order::check_superseded(cx, fresh_order::Original::AtTop);
}

// Back leaves the parent for the child it was entered from, so the newer visit is on Forward.
#[gpui::test]
fn up_after_back_reads_the_latest_visit(cx: &mut TestAppContext) {
    for view in VIEWS {
        for (left_from, deeper) in [(DEEP, false), (DEEP, true), (300, false), (300, true)] {
            let (shell, mut cx, first) = open_deep(cx, view, 217.);
            let inside = format!("/files/{}", name(DEEP));
            step(&shell, &mut cx, 0, Step::OpenCursor);
            serve(&shell, &mut cx, 0, &inside, &child());
            step(&shell, &mut cx, 0, Step::Up);
            serve(&shell, &mut cx, 0, "/files", &folders(TOTAL));
            assert_eq!(stood(&shell, &mut cx, 0), first, "{view}");

            stand(&shell, &mut cx, 0, left_from, 90.);
            step(&shell, &mut cx, 0, Step::Back);
            serve(&shell, &mut cx, 0, &inside, &child());
            if deeper {
                // A new destination clears Forward and the latest visit with it; the older one stays stale.
                step(&shell, &mut cx, 0, Step::OpenCursor);
                serve(&shell, &mut cx, 0, &format!("{inside}/inner"), &child());
                step(&shell, &mut cx, 0, Step::Up);
                serve(&shell, &mut cx, 0, &inside, &child());
            }
            step(&shell, &mut cx, 0, Step::Up);
            serve(&shell, &mut cx, 0, "/files", &folders(TOTAL));
            let (cursor, offset) = stood(&shell, &mut cx, 0);
            assert_eq!(cursor, name(DEEP), "{view}");
            if left_from == DEEP && !deeper {
                assert_eq!(offset, 90., "{view}");
            } else {
                assert_ne!(offset, 217., "{view} deeper {deeper}: an older visit");
            }
            close(&shell, &mut cx);
        }
    }
}

// Up, Back, Back before any listing answers: the last Back owns the cursor and the line.
#[gpui::test]
fn a_superseded_up_leaves_the_final_back_its_row_and_line(cx: &mut TestAppContext) {
    for view in VIEWS {
        for (row, line) in [(DEEP, 217.), (DEEP, 5.), (300, 90.)] {
            let (shell, mut cx, _) = open_deep(cx, view, 217.);
            stand(&shell, &mut cx, 0, row, line);
            let inside = format!("/files/{}", name(DEEP));
            step(&shell, &mut cx, 0, Step::Open(inside.clone()));
            serve(&shell, &mut cx, 0, &inside, &child());
            for rapid in [Step::Up, Step::Back, Step::Back] {
                step(&shell, &mut cx, 0, rapid);
            }
            serve(&shell, &mut cx, 0, "/files", &folders(TOTAL));
            assert_eq!(stood(&shell, &mut cx, 0), (name(row), line), "{view}");
            close(&shell, &mut cx);
        }
    }
}

// Forward returns to an Up that never landed, on the row and line that Up asked for.
#[gpui::test]
fn forward_returns_to_the_row_a_superseded_up_owed(cx: &mut TestAppContext) {
    for view in VIEWS {
        let (shell, mut cx, before) = open_deep(cx, view, 217.);
        let inside = format!("/files/{}", name(DEEP));
        step(&shell, &mut cx, 0, Step::OpenCursor);
        serve(&shell, &mut cx, 0, &inside, &child());
        for rapid in [Step::Up, Step::Back, Step::Forward] {
            step(&shell, &mut cx, 0, rapid);
        }
        serve(&shell, &mut cx, 0, "/files", &folders(TOTAL));
        assert_eq!(stood(&shell, &mut cx, 0), before, "{view}");
        close(&shell, &mut cx);
    }
}

// The listing out never answers, so the Waiting screen takes the pane and publishes the folder asked for.
fn wait_out(shell: &Entity<Shell>, cx: &mut VisualTestContext, path: &str) {
    cx.advance_clock(std::time::Duration::from_millis(LISTING_WAIT_MS + 1));
    cx.run_until_parked();
    shell.read_with(cx, |shell, _| {
        let pane = &shell.panes[0].as_ref().unwrap().pane;
        assert_eq!((pane.state.kind, pane.path()), (Kind::Waiting, path));
    });
}

// The Waiting screen draws no rows, so leaving it must not trade the owed row for a blank one.
#[gpui::test]
fn a_step_off_the_waiting_screen_keeps_the_row_it_owed(cx: &mut TestAppContext) {
    for view in VIEWS {
        for up in [Step::Up, Step::Back] {
            // Each way off the Waiting screen, and the way back to the folder it waited for.
            for (off, again) in [
                (Step::Back, Step::Forward),
                (Step::Forward, Step::Back),
                (Step::Open("/other".into()), Step::Back),
            ] {
                // Up leaves Forward empty, and Back leaves nothing further back here.
                if matches!(
                    (&up, &off),
                    (Step::Up, Step::Forward) | (Step::Back, Step::Back)
                ) {
                    continue;
                }
                let (shell, mut cx, before) = open_deep(cx, view, 217.);
                let inside = format!("/files/{}", name(DEEP));
                step(&shell, &mut cx, 0, Step::OpenCursor);
                serve(&shell, &mut cx, 0, &inside, &child());
                step(&shell, &mut cx, 0, up.clone());
                wait_out(&shell, &mut cx, "/files");
                step(&shell, &mut cx, 0, off.clone());
                let place = match &off {
                    Step::Open(path) => path.clone(),
                    _ => inside.clone(),
                };
                serve(&shell, &mut cx, 0, &place, &child());
                step(&shell, &mut cx, 0, again);
                serve(&shell, &mut cx, 0, "/files", &folders(TOTAL));
                assert_eq!(stood(&shell, &mut cx, 0), before, "{view} {up:?} {off:?}");
                close(&shell, &mut cx);
            }
        }
    }
}

// The folder waited for is also the last one listed: the child never answered either.
#[gpui::test]
fn forward_keeps_an_up_that_waited_after_its_child_did(cx: &mut TestAppContext) {
    for view in VIEWS {
        let (shell, mut cx, before) = open_deep(cx, view, 217.);
        let inside = format!("/files/{}", name(DEEP));
        step(&shell, &mut cx, 0, Step::OpenCursor);
        wait_out(&shell, &mut cx, &inside);
        step(&shell, &mut cx, 0, Step::Up);
        wait_out(&shell, &mut cx, "/files");
        step(&shell, &mut cx, 0, Step::Back);
        serve(&shell, &mut cx, 0, &inside, &child());
        step(&shell, &mut cx, 0, Step::Forward);
        serve(&shell, &mut cx, 0, "/files", &folders(TOTAL));
        assert_eq!(stood(&shell, &mut cx, 0), before, "{view}");
        close(&shell, &mut cx);
    }
}

// A re-read of the folder on screen owes nothing, so the row left is the one the cursor stands on.
#[gpui::test]
fn a_reread_while_the_row_is_located_leaves_the_drawn_row(cx: &mut TestAppContext) {
    let (shell, mut cx, _) = open_deep(cx, "list", 217.);
    let inside = format!("/files/{}", name(DEEP));
    step(&shell, &mut cx, 0, Step::OpenCursor);
    serve(&shell, &mut cx, 0, &inside, &child());
    step(&shell, &mut cx, 0, Step::Up);
    super::unheld_landing(&shell, &mut cx);
    shell.update(&mut cx, |shell, _| {
        shell.panes[0].as_mut().unwrap().pane.cursor = 4;
    });
    step(&shell, &mut cx, 0, Step::Reread);
    step(&shell, &mut cx, 0, Step::Back);
    shell.read_with(&cx, |shell, _| {
        let nav = &shell.panes[0].as_ref().unwrap().nav;
        assert_eq!(nav.history.forward.last().unwrap().name, name(4));
    });
    close(&shell, &mut cx);
}

// A refresh's own target is no Up's, so retiring an Up leaves it armed.
#[gpui::test]
fn retiring_an_up_keeps_another_selection(cx: &mut TestAppContext) {
    let (shell, mut cx, _) = open_deep(cx, "list", 217.);
    let inside = format!("/files/{}", name(DEEP));
    step(&shell, &mut cx, 0, Step::OpenCursor);
    serve(&shell, &mut cx, 0, &inside, &child());
    step(&shell, &mut cx, 0, Step::Up);
    let target = format!("/other/{}", name(7));
    shell.update(&mut cx, |shell, _| {
        shell.panes[0].as_mut().unwrap().nav.pending_select = Some(target);
    });
    step(&shell, &mut cx, 0, Step::OpenPlace("/other".into()));
    serve(&shell, &mut cx, 0, "/other", &folders(TOTAL));
    assert_eq!(stood(&shell, &mut cx, 0).0, name(7));
    close(&shell, &mut cx);
}

// Only Grid takes a landing on a later frame; a List or Columns line left behind would move a later Grid.
#[gpui::test]
fn a_located_row_leaves_no_landing_outside_grid(cx: &mut TestAppContext) {
    for view in VIEWS {
        let (shell, mut cx, _) = open_deep(cx, view, 217.);
        let inside = format!("/files/{}", name(DEEP));
        step(&shell, &mut cx, 0, Step::OpenCursor);
        serve(&shell, &mut cx, 0, &inside, &child());
        step(&shell, &mut cx, 0, Step::Up);
        let located = super::unheld_landing(&shell, &mut cx);
        // The window holding the row is still out here.
        receive(&shell, &mut cx, 0, located);
        shell.read_with(&cx, |shell, _| {
            let host = shell.panes[0].as_ref().unwrap();
            assert!(host.pane.held.row(DEEP).is_none(), "{view}");
            assert_eq!(host.nav.grid_landing.is_some(), view == "grid", "{view}");
        });
        close(&shell, &mut cx);
    }
}

// The result lists the folder a Back is already out for, and starts at the top all the same.
#[gpui::test]
fn an_archive_result_takes_over_a_back_still_out(cx: &mut TestAppContext) {
    for view in VIEWS {
        for replies in [BackReplies::Direct, BackReplies::RetryOnly] {
            check_archive_result_during_back(cx, view, replies);
        }
    }
}

#[gpui::test]
fn a_late_original_back_at_zero_cannot_land_fresh_before_retry(cx: &mut TestAppContext) {
    for view in VIEWS {
        check_archive_result_during_back(cx, view, BackReplies::OriginalAtTop);
    }
}

#[gpui::test]
fn two_deep_back_replies_ask_for_the_top_window_once(cx: &mut TestAppContext) {
    for view in VIEWS {
        check_archive_result_during_back(cx, view, BackReplies::OriginalDeep);
    }
}

#[derive(Clone, Copy, Debug)]
enum BackReplies {
    Direct,
    RetryOnly,
    OriginalAtTop,
    OriginalDeep,
}

fn take_list(wire: &mut impl FnMut() -> Option<String>) -> String {
    std::iter::from_fn(wire)
        .find(|line| field_str(line, "c").as_deref() == Some("list"))
        .expect("navigation asked for a listing")
}

fn answer_list(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    list: &str,
    all: &[RowFacts],
    start: usize,
    listing: usize,
) {
    let first = field_usize(list, "first").unwrap();
    let request = field_usize(list, "pickerGen");
    for reply in [
        Reply::Listed {
            path: "/files".into(),
            total: all.len(),
        },
        Reply::Rows {
            start,
            rows: all[start..start + first].to_vec(),
            listing,
        },
    ] {
        let event = BackendEvent::Reply(reply);
        let event = match request {
            Some(request) => BackendEvent::Numbered {
                request,
                event: Box::new(event),
            },
            None => event,
        };
        receive(shell, cx, 0, event);
    }
}

fn check_archive_result_during_back(cx: &mut TestAppContext, view: &str, replies: BackReplies) {
    let all = folders(TOTAL);
    let (shell, mut cx, _) = open_deep(cx, view, 217.);
    step(&shell, &mut cx, 0, Step::OpenCursor);
    serve(
        &shell,
        &mut cx,
        0,
        &format!("/files/{}", name(DEEP)),
        &child(),
    );
    let (backend, mut wire) = Backend::test_window_lines();
    shell.update(&mut cx, |shell, _| {
        shell.panes[0].as_mut().unwrap().backend = Some(backend);
    });
    step(&shell, &mut cx, 0, Step::Back);
    let back = take_list(&mut wire);
    wait_out(&shell, &mut cx, "/files");
    let list = if matches!(replies, BackReplies::Direct) {
        &back
    } else {
        step(&shell, &mut cx, 0, Step::Retry);
        &take_list(&mut wire)
    };
    let select = field_str(list, "select");
    let first = field_usize(list, "first").unwrap();
    assert_eq!(select, Some(format!("/files/{}", name(DEEP))));
    assert!(
        (1..=DEEP).contains(&first),
        "Back asked for a deep first window: {list}"
    );
    // Match the backend's Listing::first_start for a selected row past the first window.
    let start = (DEEP - first / 2).min(TOTAL - first);

    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            assert_eq!(shell.step(0, Step::Fresh, window, cx), Ok(false));
        })
    });
    std::iter::from_fn(&mut wire).for_each(drop);
    let last = shell.read_with(&cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().pane.greatest_listing
    });
    let listing = match replies {
        BackReplies::Direct | BackReplies::RetryOnly => last + 1,
        BackReplies::OriginalAtTop => {
            // The selected folder was absent from the original scan and present for Retry.
            let mut original = folders(TOTAL);
            original.remove(DEEP);
            answer_list(&shell, &mut cx, &back, &original, 0, last + 1);
            cx.advance_clock(std::time::Duration::from_millis(LISTING_WAIT_MS + 1));
            cx.run_until_parked();
            last + 2
        }
        BackReplies::OriginalDeep => {
            answer_list(&shell, &mut cx, &back, &all, start, last + 1);
            last + 2
        }
    };
    answer_list(&shell, &mut cx, list, &all, start, listing);
    if matches!(replies, BackReplies::OriginalDeep) {
        let top_reads = std::iter::from_fn(&mut wire)
            .filter(|line| {
                field_str(line, "c").as_deref() == Some("window")
                    && field_usize(line, "start") == Some(0)
            })
            .count();
        assert_eq!(top_reads, 1, "{view} {replies:?}");
    }
    serve(&shell, &mut cx, 0, "/files", &all);
    let cursor = stood(&shell, &mut cx, 0).0;
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        let scroll = host
            .grid
            .as_ref()
            .filter(|grid| grid.view.visible)
            .map_or(host.pane.scroll_y, |grid| grid.view.scroll);
        assert_eq!((cursor, scroll), (name(0), 0.), "{view} {replies:?}");
        assert_eq!(host.pane.held.listing, listing, "{view} {replies:?}");
        assert!(host.selected.is_empty(), "{view} {replies:?}");
    });
    close(&shell, &mut cx);
}
