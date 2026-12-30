//! Up reads the folder's latest visit, and a superseded step never costs the final folder its line.
use super::{
    child, close, first_pair, folders, name, open_deep, receive, serve, stand, step, stood, DEEP,
    TOTAL, VIEWS,
};
use crate::{
    backend::Event as BackendEvent,
    pane::Kind,
    state::Shell,
    window::{dispatch::test_shell::sent, navigate::Step, startup::LISTING_WAIT_MS},
};
use flea::protocol::Reply;
use gpui::{Entity, TestAppContext, VisualTestContext};

// Back leaves the parent for the child it was entered from, so the newer visit is on Forward.
#[gpui::test]
fn up_after_back_reads_the_latest_visit(cx: &mut TestAppContext) {
    for view in VIEWS {
        for (left_from, deeper) in [(DEEP, false), (DEEP, true), (300, false), (300, true)] {
            let (shell, cx, first) = open_deep(cx, view, 217.);
            let inside = format!("/files/{}", name(DEEP));
            step(&shell, cx, 0, Step::OpenCursor);
            serve(&shell, cx, 0, &inside, &child());
            step(&shell, cx, 0, Step::Up);
            serve(&shell, cx, 0, "/files", &folders(TOTAL));
            assert_eq!(stood(&shell, cx, 0), first, "{view}");

            stand(&shell, cx, 0, left_from, 90.);
            step(&shell, cx, 0, Step::Back);
            serve(&shell, cx, 0, &inside, &child());
            if deeper {
                // A new destination clears Forward and the latest visit with it; the older one stays stale.
                step(&shell, cx, 0, Step::OpenCursor);
                serve(&shell, cx, 0, &format!("{inside}/inner"), &child());
                step(&shell, cx, 0, Step::Up);
                serve(&shell, cx, 0, &inside, &child());
            }
            step(&shell, cx, 0, Step::Up);
            serve(&shell, cx, 0, "/files", &folders(TOTAL));
            let (cursor, offset) = stood(&shell, cx, 0);
            assert_eq!(cursor, name(DEEP), "{view}");
            if left_from == DEEP && !deeper {
                assert_eq!(offset, 90., "{view}");
            } else {
                assert_ne!(offset, 217., "{view} deeper {deeper}: an older visit");
            }
            close(&shell, cx);
        }
    }
}

// Up, Back, Back before any listing answers: the last Back owns the cursor and the line.
#[gpui::test]
fn a_superseded_up_leaves_the_final_back_its_row_and_line(cx: &mut TestAppContext) {
    for view in VIEWS {
        for (row, line) in [(DEEP, 217.), (DEEP, 5.), (300, 90.)] {
            let (shell, cx, _) = open_deep(cx, view, 217.);
            stand(&shell, cx, 0, row, line);
            let inside = format!("/files/{}", name(DEEP));
            step(&shell, cx, 0, Step::Open(inside.clone()));
            serve(&shell, cx, 0, &inside, &child());
            for rapid in [Step::Up, Step::Back, Step::Back] {
                step(&shell, cx, 0, rapid);
            }
            serve(&shell, cx, 0, "/files", &folders(TOTAL));
            assert_eq!(stood(&shell, cx, 0), (name(row), line), "{view}");
            close(&shell, cx);
        }
    }
}

// Forward returns to an Up that never landed, on the row and line that Up asked for.
#[gpui::test]
fn forward_returns_to_the_row_a_superseded_up_owed(cx: &mut TestAppContext) {
    for view in VIEWS {
        let (shell, cx, before) = open_deep(cx, view, 217.);
        let inside = format!("/files/{}", name(DEEP));
        step(&shell, cx, 0, Step::OpenCursor);
        serve(&shell, cx, 0, &inside, &child());
        for rapid in [Step::Up, Step::Back, Step::Forward] {
            step(&shell, cx, 0, rapid);
        }
        serve(&shell, cx, 0, "/files", &folders(TOTAL));
        assert_eq!(stood(&shell, cx, 0), before, "{view}");
        close(&shell, cx);
    }
}

// The listing out never answers, so the Waiting screen takes the pane and publishes the folder asked for.
fn wait_out(shell: &Entity<Shell>, cx: &mut VisualTestContext, path: &str) {
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(LISTING_WAIT_MS + 1));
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
                let (shell, cx, before) = open_deep(cx, view, 217.);
                let inside = format!("/files/{}", name(DEEP));
                step(&shell, cx, 0, Step::OpenCursor);
                serve(&shell, cx, 0, &inside, &child());
                step(&shell, cx, 0, up.clone());
                wait_out(&shell, cx, "/files");
                step(&shell, cx, 0, off.clone());
                let place = match &off {
                    Step::Open(path) => path.clone(),
                    _ => inside.clone(),
                };
                serve(&shell, cx, 0, &place, &child());
                step(&shell, cx, 0, again);
                serve(&shell, cx, 0, "/files", &folders(TOTAL));
                assert_eq!(stood(&shell, cx, 0), before, "{view} {up:?} {off:?}");
                close(&shell, cx);
            }
        }
    }
}

// The folder waited for is also the last one listed: the child never answered either.
#[gpui::test]
fn forward_keeps_an_up_that_waited_after_its_child_did(cx: &mut TestAppContext) {
    for view in VIEWS {
        let (shell, cx, before) = open_deep(cx, view, 217.);
        let inside = format!("/files/{}", name(DEEP));
        step(&shell, cx, 0, Step::OpenCursor);
        wait_out(&shell, cx, &inside);
        step(&shell, cx, 0, Step::Up);
        wait_out(&shell, cx, "/files");
        step(&shell, cx, 0, Step::Back);
        serve(&shell, cx, 0, &inside, &child());
        step(&shell, cx, 0, Step::Forward);
        serve(&shell, cx, 0, "/files", &folders(TOTAL));
        assert_eq!(stood(&shell, cx, 0), before, "{view}");
        close(&shell, cx);
    }
}

// A re-read of the folder on screen owes nothing, so the row left is the one the cursor stands on.
#[gpui::test]
fn a_reread_while_the_row_is_located_leaves_the_drawn_row(cx: &mut TestAppContext) {
    let (shell, cx, _) = open_deep(cx, "list", 217.);
    let inside = format!("/files/{}", name(DEEP));
    step(&shell, cx, 0, Step::OpenCursor);
    serve(&shell, cx, 0, &inside, &child());
    step(&shell, cx, 0, Step::Up);
    super::unheld_landing(&shell, cx);
    shell.update(cx, |shell, _| {
        shell.panes[0].as_mut().unwrap().pane.cursor = 4;
    });
    step(&shell, cx, 0, Step::Reread);
    step(&shell, cx, 0, Step::Back);
    shell.read_with(cx, |shell, _| {
        let nav = &shell.panes[0].as_ref().unwrap().nav;
        assert_eq!(nav.history.forward.last().unwrap().name, name(4));
    });
    close(&shell, cx);
}

// A refresh's own target is no Up's, so retiring an Up leaves it armed.
#[gpui::test]
fn retiring_an_up_keeps_another_selection(cx: &mut TestAppContext) {
    let (shell, cx, _) = open_deep(cx, "list", 217.);
    let inside = format!("/files/{}", name(DEEP));
    step(&shell, cx, 0, Step::OpenCursor);
    serve(&shell, cx, 0, &inside, &child());
    step(&shell, cx, 0, Step::Up);
    let target = format!("/other/{}", name(7));
    shell.update(cx, |shell, _| {
        shell.panes[0].as_mut().unwrap().nav.pending_select = Some(target);
    });
    step(&shell, cx, 0, Step::OpenPlace("/other".into()));
    serve(&shell, cx, 0, "/other", &folders(TOTAL));
    assert_eq!(stood(&shell, cx, 0).0, name(7));
    close(&shell, cx);
}

// Only Grid takes a landing on a later frame; a List or Columns line left behind would move a later Grid.
#[gpui::test]
fn a_located_row_leaves_no_landing_outside_grid(cx: &mut TestAppContext) {
    for view in VIEWS {
        let (shell, cx, _) = open_deep(cx, view, 217.);
        let inside = format!("/files/{}", name(DEEP));
        step(&shell, cx, 0, Step::OpenCursor);
        serve(&shell, cx, 0, &inside, &child());
        step(&shell, cx, 0, Step::Up);
        let located = super::unheld_landing(&shell, cx);
        // The window holding the row is still out here.
        receive(&shell, cx, 0, located);
        shell.read_with(cx, |shell, _| {
            let host = shell.panes[0].as_ref().unwrap();
            assert!(host.pane.held.row(DEEP).is_none(), "{view}");
            assert_eq!(host.nav.grid_landing.is_some(), view == "grid", "{view}");
        });
        close(&shell, cx);
    }
}

// The result lists the folder a Back is already out for, and starts at the top all the same.
#[gpui::test]
fn an_archive_result_takes_over_a_back_still_out(cx: &mut TestAppContext) {
    let all = folders(TOTAL);
    for (retried, earlier_reply) in [(true, false), (false, false), (true, true)] {
        let (shell, cx, _) = open_deep(cx, "list", 217.);
        step(&shell, cx, 0, Step::OpenCursor);
        serve(&shell, cx, 0, &format!("/files/{}", name(DEEP)), &child());
        sent();
        step(&shell, cx, 0, Step::Back);
        wait_out(&shell, cx, "/files");
        if retried {
            sent();
            step(&shell, cx, 0, Step::Retry);
        }
        let list = sent()
            .into_iter()
            .find(|line| flea::json::field_str(line, "c").as_deref() == Some("list"))
            .expect("Back asked for a listing");
        let select = flea::json::field_str(&list, "select");
        let first = flea::json::field_usize(&list, "first").unwrap();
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
        let last = shell.read_with(cx, |shell, _| {
            shell.panes[0].as_ref().unwrap().pane.greatest_listing
        });
        first_pair(&shell, cx, start);
        if earlier_reply {
            // The original Back answered first. The pending top read will run over the retry.
            for reply in [
                Reply::Listed {
                    path: "/files".into(),
                    total: TOTAL,
                },
                Reply::Rows {
                    start,
                    rows: all[start..start + first].to_vec(),
                    listing: last + 2,
                },
            ] {
                receive(&shell, cx, 0, BackendEvent::Reply(reply));
            }
        }
        serve(&shell, cx, 0, "/files", &all);
        assert_eq!(
            stood(&shell, cx, 0),
            (name(0), 0.),
            "retried={retried}, earlier_reply={earlier_reply}"
        );
        close(&shell, cx);
    }
}
