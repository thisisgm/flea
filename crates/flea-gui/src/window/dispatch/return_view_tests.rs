//! A folder that remembers its own view returns to the line it held in that view's own viewport.
use super::{
    child, close, first_pair, folders, name, serve, stand, step, stood, DEEP, TOTAL, VIEWS,
};
use crate::{
    backend::Event as BackendEvent,
    grid::Shown,
    state::Shell,
    window::{
        dispatch::test_shell::{open_with, row},
        navigate::Step,
        startup::View,
    },
};
use flea::protocol::Reply;
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::time::Duration;

fn view(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    shell.read_with(cx, |shell, _| format!("{:?}", shell.view).to_lowercase())
}

// Columns draws the List until its neighbour columns answer or their wait ends.
fn settle(shell: &Entity<Shell>, cx: &mut VisualTestContext, path: &str) {
    cx.advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    serve(shell, cx, 0, path, &folders(TOTAL));
    shell.read_with(cx, |shell, _| {
        assert_eq!(shell.view, shell.shown_view(), "the entry ended");
    });
}

// The last line a whole row stands on: against the viewport's bottom edge.
fn bottom(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> f32 {
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        match host.grid.as_ref().filter(|grid| grid.view.visible) {
            Some(grid) => {
                let layout = grid.view.layout(Shown::All(TOTAL));
                layout.height - layout.cell_height
            }
            None => host.pane.viewport_height() - host.pane.row_height(),
        }
    })
}

#[gpui::test]
fn a_folder_with_its_own_view_returns_to_the_line(cx: &mut TestAppContext) {
    #[derive(Clone, Copy, Debug)]
    enum At {
        Middle,
        Bottom,
        End,
    }
    for own in VIEWS {
        for other in VIEWS.into_iter().filter(|other| *other != own) {
            for at in [At::Middle, At::Bottom, At::End] {
                let (shell, mut cx) = open_own(cx, own, other);
                assert_eq!(view(&shell, &mut cx), own);
                let (cursor, offset) = match at {
                    At::Middle => (DEEP, 217.),
                    At::Bottom => (DEEP, bottom(&shell, &mut cx)),
                    // A negative offset asks past the end, so the scroll clamps to it.
                    At::End => (TOTAL - 1, -5000.),
                };
                stand(&shell, &mut cx, 0, cursor, offset);
                let before = stood(&shell, &mut cx, 0);
                let inside = format!("/files/{}", name(cursor));
                for back in [Step::Back, Step::Up] {
                    step(&shell, &mut cx, 0, Step::OpenCursor);
                    serve(&shell, &mut cx, 0, &inside, &child());
                    cx.advance_clock(Duration::from_secs(2));
                    cx.run_until_parked();
                    assert_eq!(view(&shell, &mut cx), other);
                    step(&shell, &mut cx, 0, back.clone());
                    serve(&shell, &mut cx, 0, "/files", &folders(TOTAL));
                    settle(&shell, &mut cx, "/files");
                    assert_eq!(view(&shell, &mut cx), own);
                    let after = stood(&shell, &mut cx, 0);
                    assert_eq!(after.0, before.0, "{other} to {own} {at:?} {back:?}");
                    assert!(
                        (after.1 - before.1).abs() < 0.01,
                        "{other} to {own} {at:?} {back:?}: {} became {}",
                        before.1,
                        after.1
                    );
                }
                close(&shell, &mut cx);
            }
        }
    }
}

fn open_own(cx: &mut TestAppContext, own: &str, other: &str) -> (Entity<Shell>, VisualTestContext) {
    let settings = format!(
        r#""keys":"default","view":"{other}","rememberViewPerFolder":true,"folderViews":{{"/files":"{own}"}}"#
    );
    let (shell, mut cx) = open_with(cx, &settings, None);
    serve(&shell, &mut cx, 0, "/files", &folders(TOTAL));
    settle(&shell, &mut cx, "/files");
    (shell, cx)
}

// Back lands and the row is opened again before any frame draws the return, as two quick keys do.
fn return_and_leave_undrawn(shell: &Entity<Shell>, cx: &mut VisualTestContext, inside: &str) {
    step(shell, cx, 0, Step::OpenCursor);
    serve(shell, cx, 0, inside, &child());
    step(shell, cx, 0, Step::Back);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let pane = &shell.panes[0].as_ref().unwrap().pane;
            let count = pane.swap.pending.as_ref().unwrap().first;
            let start = DEEP - count / 2;
            let replies = [
                Reply::Listed {
                    path: "/files".into(),
                    total: TOTAL,
                },
                Reply::Rows {
                    start,
                    rows: folders(TOTAL)[start..start + count].to_vec(),
                    listing: pane.greatest_listing + 1,
                },
            ];
            for reply in replies {
                shell.receive(0, BackendEvent::Reply(reply), window, cx);
            }
            assert_eq!(shell.step(0, Step::OpenCursor, window, cx), Ok(true));
        })
    });
}

#[gpui::test]
fn a_row_left_before_it_is_drawn_keeps_its_line(cx: &mut TestAppContext) {
    for own in VIEWS {
        for other in VIEWS {
            let (shell, mut cx) = open_own(cx, own, other);
            let line = bottom(&shell, &mut cx);
            stand(&shell, &mut cx, 0, DEEP, line);
            let before = stood(&shell, &mut cx, 0);
            let inside = format!("/files/{}", name(DEEP));
            return_and_leave_undrawn(&shell, &mut cx, &inside);
            serve(&shell, &mut cx, 0, &inside, &child());
            step(&shell, &mut cx, 0, Step::Back);
            serve(&shell, &mut cx, 0, "/files", &folders(TOTAL));
            settle(&shell, &mut cx, "/files");
            let after = stood(&shell, &mut cx, 0);
            assert_eq!(after.0, before.0, "{other} to {own}");
            assert!(
                (after.1 - before.1).abs() < 0.01,
                "{other} to {own}: {} became {}",
                before.1,
                after.1
            );
            close(&shell, &mut cx);
        }
    }
}

#[gpui::test]
fn a_new_folder_takes_no_line_from_a_return_never_drawn(cx: &mut TestAppContext) {
    for own in VIEWS {
        for other in VIEWS {
            let (shell, mut cx) = open_own(cx, own, other);
            stand(&shell, &mut cx, 0, DEEP, 217.);
            let inside = format!("/files/{}", name(DEEP));
            return_and_leave_undrawn(&shell, &mut cx, &inside);
            serve(&shell, &mut cx, 0, &inside, &folders(TOTAL));
            let host_at = shell.read_with(&cx, |shell, _| {
                let host = shell.panes[0].as_ref().unwrap();
                assert_eq!(host.nav.landing, None, "{other} to {own}");
                assert_eq!(host.nav.grid_landing, None, "{other} to {own}");
                (host.pane.cursor, host.pane.scroll_y)
            });
            assert_eq!(host_at, (0, 0.), "{other} to {own}");
            close(&shell, &mut cx);
        }
    }
}

// The Grid child of a saved List or Columns parent, left by a Back whose exit from Grid is still staged.
fn staged_exit(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (String, (String, f32)) {
    // The backend answers the last row of the Grid's first window from the top, short of the rows a List needs under it.
    step(shell, cx, 0, Step::Open("/probe".into()));
    serve(shell, cx, 0, "/probe", &child());
    settle(shell, cx, "/probe");
    assert_eq!(view(shell, cx), "grid");
    let last = shell.read_with(cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().pane.first_count() - 1
    });
    step(shell, cx, 0, Step::Back);
    serve(shell, cx, 0, "/files", &folders(TOTAL));
    settle(shell, cx, "/files");
    stand(shell, cx, 0, last, 217.);
    let inside = format!("/files/{}", name(last));
    step(shell, cx, 0, Step::OpenCursor);
    serve(shell, cx, 0, &inside, &folders(TOTAL));
    settle(shell, cx, &inside);
    assert_eq!(view(shell, cx), "grid");
    stand(shell, cx, 0, DEEP, 90.);
    let before = stood(shell, cx, 0);
    step(shell, cx, 0, Step::Back);
    first_pair(shell, cx, 0);
    (inside, before)
}

fn staged(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<View> {
    shell.read_with(cx, |shell, _| {
        assert_eq!(shell.view, View::Grid);
        shell.panes[0].as_ref().unwrap().staged_view()
    })
}

#[gpui::test]
fn a_folders_own_grid_ends_the_exit_its_parent_staged(cx: &mut TestAppContext) {
    for (own, exit) in [("list", View::List), ("columns", View::Columns)] {
        let (shell, mut cx) = open_own(cx, own, "grid");
        let (inside, before) = staged_exit(&shell, &mut cx);
        assert_eq!(staged(&shell, &mut cx), Some(exit));
        // Files arrived above the row, so the scroll the Grid still holds is not the line's.
        let mut rows = folders(TOTAL);
        rows.splice(0..0, (0..60).map(|at| row(&format!("a{at:02}"), true)));
        step(&shell, &mut cx, 0, Step::Forward);
        serve(&shell, &mut cx, 0, &inside, &rows);
        cx.advance_clock(Duration::from_secs(2));
        cx.run_until_parked();
        assert_eq!(view(&shell, &mut cx), "grid", "{own}");
        assert_eq!(staged(&shell, &mut cx), None, "{own}");
        assert_eq!(stood(&shell, &mut cx, 0), before, "{own}");
        close(&shell, &mut cx);
    }
}

// No folder remembers a view here, so the view the user chose still lands on the next folder.
#[gpui::test]
fn a_chosen_view_outlives_the_folder_it_was_staged_in(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_with(cx, r#""keys":"default","view":"grid""#, None);
    serve(&shell, &mut cx, 0, "/files", &folders(TOTAL));
    let (inside, before) = staged_exit(&shell, &mut cx);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.set_view(View::List, window, cx));
    });
    assert_eq!(staged(&shell, &mut cx), Some(View::List));
    step(&shell, &mut cx, 0, Step::Forward);
    serve(&shell, &mut cx, 0, &inside, &folders(TOTAL));
    settle(&shell, &mut cx, &inside);
    assert_eq!(view(&shell, &mut cx), "list");
    assert_eq!(stood(&shell, &mut cx, 0), before);
    close(&shell, &mut cx);
}

// Dual takes no folder's own view, so the next folder leaves a Dual still staged alone.
#[gpui::test]
fn a_staged_dual_takes_no_folders_view(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_own(cx, "list", "grid");
    staged_exit(&shell, &mut cx);
    let arriving = |cx: &mut VisualTestContext| {
        shell.update(cx, |shell, _| {
            shell.settings.listed_paths[0].clear();
            shell.arriving_view()
        })
    };
    assert_eq!(arriving(&mut cx), Some(View::List));
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.set_view(View::Dual, window, cx));
    });
    assert_eq!(staged(&shell, &mut cx), Some(View::Dual));
    assert_eq!(arriving(&mut cx), None);
    close(&shell, &mut cx);
}
