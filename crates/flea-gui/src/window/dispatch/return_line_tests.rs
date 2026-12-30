//! Back and Up put the row they return to on the screen line it held when its folder was left.
use super::{name, place, receive, serve, TOTAL};
use crate::{
    backend::{Backend, Event as BackendEvent, Located},
    grid::Shown,
    state::Shell,
    window::{
        dispatch::test_shell::{asked_on, open_in, row},
        navigate::Step,
    },
};
use flea::protocol::{Reply, RowFacts};
use gpui::{px, size, Entity, TestAppContext, VisualTestContext};

#[path = "return_swap_tests.rs"]
mod dual_swap;
#[path = "return_order_tests.rs"]
mod order;
#[path = "return_view_tests.rs"]
mod own_view;
#[path = "return_scroll_tests.rs"]
mod scrolled;

const VIEWS: [&str; 3] = ["list", "grid", "columns"];
const DEEP: usize = 601;

fn folders(total: usize) -> Vec<RowFacts> {
    (0..total).map(|index| row(&name(index), true)).collect()
}

fn step(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize, step: Step) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            assert_eq!(shell.step(side, step, window, cx), Ok(true));
        })
    });
}

// The cursor on `cursor`, its row `offset` below the viewport's top, drawn once.
fn stand(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    side: usize,
    cursor: usize,
    offset: f32,
) {
    // The first pass brings the rows there, the second sets the line the row is left on.
    for _ in 0..2 {
        shell.update(cx, |shell, cx| {
            let host = shell.panes[side].as_mut().unwrap();
            host.pane.cursor = cursor;
            let top = cursor as f32 * host.pane.row_height();
            host.pane.scroll_to(top - offset);
            if let Some(grid) = host.grid.as_mut().filter(|grid| grid.view.visible) {
                let layout = grid.view.layout(Shown::All(host.pane.held.total));
                grid.view.scroll = layout.clamp(layout.row_top(cursor / layout.columns) - offset);
            }
            cx.notify();
        });
        let path = asked_on(shell, cx, side);
        serve(shell, cx, side, &path, &folders(TOTAL));
    }
}

fn stood(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize) -> (String, f32) {
    let place = place(shell, cx, side);
    (place.cursor, place.offset)
}

fn open_deep(
    cx: &mut TestAppContext,
    view: &str,
    offset: f32,
) -> (Entity<Shell>, VisualTestContext, (String, f32)) {
    let (shell, mut cx) = open_in(cx, "default", view);
    serve(&shell, &mut cx, 0, "/files", &folders(TOTAL));
    stand(&shell, &mut cx, 0, DEEP, offset);
    let before = stood(&shell, &mut cx, 0);
    assert_eq!(before, (name(DEEP), offset), "{view}");
    (shell, cx, before)
}

fn child() -> Vec<RowFacts> {
    vec![row("inner", true)]
}

fn close(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

// The listing out answers with its first pair only, the window the backend starts at `start`.
fn first_pair(shell: &Entity<Shell>, cx: &mut VisualTestContext, start: usize) {
    let (path, first, listing) = shell.read_with(cx, |shell, _| {
        let pane = &shell.panes[0].as_ref().unwrap().pane;
        let pending = pane.swap.pending.as_ref().unwrap();
        (
            pending.path.clone(),
            pending.first,
            pane.greatest_listing + 1,
        )
    });
    for reply in [
        Reply::Listed { path, total: TOTAL },
        Reply::Rows {
            start,
            rows: folders(TOTAL)[start..start + first].to_vec(),
            listing,
        },
    ] {
        receive(shell, cx, 0, BackendEvent::Reply(reply));
    }
}

// Up's answer leaves the child outside its first window; the reply to the locate that asks where it is.
fn unheld_landing(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> BackendEvent {
    first_pair(shell, cx, 0);
    cx.advance_clock(std::time::Duration::from_millis(400));
    cx.run_until_parked();
    let id = shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.pane.held.row(DEEP).is_none());
        host.nav.select_locate.expect("the row is being located").1
    });
    BackendEvent::Located(Located {
        directory: "/files".into(),
        path: String::new(),
        index: -1,
        id: Some(id),
        transfer: 0,
        ok: true,
        matches: vec![(format!("/files/{}", name(DEEP)), DEEP)],
    })
}

#[gpui::test]
fn back_up_and_forward_keep_the_line_in_every_view(cx: &mut TestAppContext) {
    // Mid viewport, and one the plain reveal's three rows of context would move.
    for view in VIEWS {
        for offset in [217., 5.] {
            let (shell, mut cx, before) = open_deep(cx, view, offset);
            let inside = format!("/files/{}", name(DEEP));
            for back in [Step::Back, Step::Up, Step::MouseBack] {
                cx.simulate_keystrokes("enter");
                assert_eq!(asked_on(&shell, &mut cx, 0), inside);
                serve(&shell, &mut cx, 0, &inside, &child());
                step(&shell, &mut cx, 0, back.clone());
                serve(&shell, &mut cx, 0, "/files", &folders(TOTAL));
                assert_eq!(
                    stood(&shell, &mut cx, 0),
                    before,
                    "{view} {back:?} {offset}"
                );
            }
            step(&shell, &mut cx, 0, Step::Open("/other".into()));
            serve(&shell, &mut cx, 0, "/other", &child());
            step(&shell, &mut cx, 0, Step::Back);
            serve(&shell, &mut cx, 0, "/files", &folders(TOTAL));
            step(&shell, &mut cx, 0, Step::Forward);
            serve(&shell, &mut cx, 0, "/other", &child());
            step(&shell, &mut cx, 0, Step::Back);
            serve(&shell, &mut cx, 0, "/files", &folders(TOTAL));
            assert_eq!(stood(&shell, &mut cx, 0), before, "{view} after Forward");
            close(&shell, &mut cx);
        }
    }
}

#[gpui::test]
fn right_and_left_keep_the_line_in_columns(cx: &mut TestAppContext) {
    let (shell, mut cx, before) = open_deep(cx, "columns", 217.);
    let inside = format!("/files/{}", name(DEEP));
    cx.simulate_keystrokes("right");
    serve(&shell, &mut cx, 0, &inside, &child());
    cx.simulate_keystrokes("left");
    serve(&shell, &mut cx, 0, "/files", &folders(TOTAL));
    assert_eq!(stood(&shell, &mut cx, 0), before);
    close(&shell, &mut cx);
}

// The space under the last row is part of the scroll, so a list left at its very end returns to it.
#[gpui::test]
fn a_view_left_at_its_end_returns_to_its_end(cx: &mut TestAppContext) {
    for view in VIEWS {
        let (shell, mut cx) = open_in(cx, "default", view);
        serve(&shell, &mut cx, 0, "/files", &folders(TOTAL));
        // A negative offset asks past the end, so both scrolls clamp to it.
        stand(&shell, &mut cx, 0, TOTAL - 1, -5000.);
        let before = stood(&shell, &mut cx, 0);
        let inside = format!("/files/{}", name(TOTAL - 1));
        for back in [Step::Back, Step::Up] {
            step(&shell, &mut cx, 0, Step::OpenCursor);
            serve(&shell, &mut cx, 0, &inside, &child());
            step(&shell, &mut cx, 0, back.clone());
            serve(&shell, &mut cx, 0, "/files", &folders(TOTAL));
            assert_eq!(stood(&shell, &mut cx, 0), before, "{view} {back:?}");
        }
        close(&shell, &mut cx);
    }
}

#[gpui::test]
fn a_changed_folder_keeps_the_line_and_clamps_to_its_new_bounds(cx: &mut TestAppContext) {
    for view in VIEWS {
        let (shell, mut cx, before) = open_deep(cx, view, 217.);
        let inside = format!("/files/{}", name(DEEP));
        let mut rows = folders(TOTAL);
        let visit = |cx: &mut VisualTestContext, back: Step, rows: &[RowFacts]| {
            step(&shell, cx, 0, Step::OpenCursor);
            let inside = asked_on(&shell, cx, 0);
            serve(&shell, cx, 0, &inside, &child());
            step(&shell, cx, 0, back);
            serve(&shell, cx, 0, "/files", rows);
            stood(&shell, cx, 0)
        };
        rows.drain(100..140);
        assert_eq!(
            visit(&mut cx, Step::Back, &rows),
            before,
            "{view} files left"
        );
        for at in 0..60 {
            rows.insert(0, row(&format!("a{at:02}"), true));
        }
        assert_eq!(
            visit(&mut cx, Step::Up, &rows),
            before,
            "{view} files arrived"
        );
        rows.retain(|row| !inside.ends_with(&row.name));
        let next = (name(DEEP + 1), before.1);
        assert_eq!(
            visit(&mut cx, Step::Back, &rows),
            next,
            "{view} the row left"
        );
        // Too few rows to scroll: the view stands at its top and the row stays drawn.
        let few = vec![row(&name(0), true), row(&name(DEEP + 1), true)];
        let (cursor, offset) = visit(&mut cx, Step::Up, &few);
        assert_eq!(cursor, name(DEEP + 1), "{view}");
        assert!((0. ..217.).contains(&offset), "{view} {offset}");
        close(&shell, &mut cx);
    }
}

#[gpui::test]
fn a_smaller_window_returns_the_row_whole(cx: &mut TestAppContext) {
    for view in VIEWS {
        let (shell, mut cx, _) = open_deep(cx, view, 400.);
        let inside = format!("/files/{}", name(DEEP));
        step(&shell, &mut cx, 0, Step::OpenCursor);
        serve(&shell, &mut cx, 0, &inside, &child());
        cx.simulate_resize(size(px(1100.), px(420.)));
        cx.run_until_parked();
        step(&shell, &mut cx, 0, Step::Back);
        serve(&shell, &mut cx, 0, "/files", &folders(TOTAL));
        let (cursor, offset) = stood(&shell, &mut cx, 0);
        assert_eq!(cursor, name(DEEP), "{view}");
        let (height, row) = shell.read_with(&cx, |shell, _| {
            let host = shell.panes[0].as_ref().unwrap();
            match host.grid.as_ref().filter(|grid| grid.view.visible) {
                Some(grid) => {
                    let layout = grid.view.layout(Shown::All(TOTAL));
                    (layout.height, layout.cell_height)
                }
                None => (host.pane.viewport_height(), host.pane.row_height()),
            }
        });
        assert!(height < 400., "{view} the viewport shrank to {height}");
        assert!(
            offset >= 0. && offset + row <= height + 0.01,
            "{view} the row is whole: {offset} + {row} in {height}"
        );
        close(&shell, &mut cx);
    }
}

#[gpui::test]
fn dual_panes_keep_their_own_lines(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_in(cx, "default", "dual");
    serve(&shell, &mut cx, 0, "/files", &folders(TOTAL));
    let right = asked_on(&shell, &mut cx, 1);
    serve(&shell, &mut cx, 1, &right, &folders(TOTAL));
    if right != "/files" {
        step(&shell, &mut cx, 1, Step::Open("/files".into()));
        serve(&shell, &mut cx, 1, "/files", &folders(TOTAL));
    }
    // The same folder and row on both sides, on different lines.
    stand(&shell, &mut cx, 0, DEEP, 120.);
    stand(&shell, &mut cx, 1, DEEP, 260.);
    let inside = format!("/files/{}", name(DEEP));
    for side in [0, 1] {
        step(&shell, &mut cx, side, Step::OpenCursor);
        serve(&shell, &mut cx, side, &inside, &child());
    }
    for (side, back) in [(1, Step::Up), (0, Step::Back)] {
        step(&shell, &mut cx, side, back);
        serve(&shell, &mut cx, side, "/files", &folders(TOTAL));
    }
    assert_eq!(stood(&shell, &mut cx, 0), (name(DEEP), 120.));
    assert_eq!(stood(&shell, &mut cx, 1), (name(DEEP), 260.));
    close(&shell, &mut cx);
}

// Two steps before either listing lands: the last one asked for lands on its own folder's line.
#[gpui::test]
fn rapid_returns_land_on_the_last_folders_line(cx: &mut TestAppContext) {
    for view in VIEWS {
        for back in [Step::Back, Step::Up] {
            let (shell, mut cx, before) = open_deep(cx, view, 217.);
            let inside = format!("/files/{}", name(DEEP));
            step(&shell, &mut cx, 0, Step::OpenCursor);
            serve(&shell, &mut cx, 0, &inside, &folders(TOTAL));
            stand(&shell, &mut cx, 0, 300, 90.);
            step(&shell, &mut cx, 0, Step::OpenCursor);
            serve(
                &shell,
                &mut cx,
                0,
                &format!("{inside}/{}", name(300)),
                &child(),
            );
            step(&shell, &mut cx, 0, back.clone());
            step(&shell, &mut cx, 0, back.clone());
            serve(&shell, &mut cx, 0, "/files", &folders(TOTAL));
            assert_eq!(stood(&shell, &mut cx, 0), before, "{view} {back:?}");
            close(&shell, &mut cx);
        }
    }
}

// The answer to Up leaves the child outside its first window, so the row is located before it is held.
#[gpui::test]
fn a_located_row_keeps_the_line(cx: &mut TestAppContext) {
    for view in VIEWS {
        let (shell, mut cx, before) = open_deep(cx, view, 217.);
        let inside = format!("/files/{}", name(DEEP));
        step(&shell, &mut cx, 0, Step::OpenCursor);
        serve(&shell, &mut cx, 0, &inside, &child());
        step(&shell, &mut cx, 0, Step::Up);
        let located = unheld_landing(&shell, &mut cx);
        receive(&shell, &mut cx, 0, located);
        serve(&shell, &mut cx, 0, "/files", &folders(TOTAL));
        assert_eq!(stood(&shell, &mut cx, 0), before, "{view}");
        close(&shell, &mut cx);
    }
}

// A filter draws its rows closer together; the row returns to the line it was drawn on.
#[gpui::test]
fn a_row_opened_under_a_filter_returns_to_its_drawn_line(cx: &mut TestAppContext) {
    for view in VIEWS {
        let (shell, mut cx) = open_in(cx, "default", view);
        serve(&shell, &mut cx, 0, "/files", &folders(TOTAL));
        let listing = shell.read_with(&cx, |shell, _| {
            shell.panes[0].as_ref().unwrap().pane.held.listing
        });
        cx.simulate_keystrokes("/ 9");
        let rows: Vec<_> = (0..TOTAL)
            .filter(|&index| name(index).contains('9'))
            .collect();
        let answer = format!(
            r#"{{"t":"filtered","id":1,"query":"9","n":{TOTAL},"rows":{rows:?},"listing":{listing}}}"#
        );
        receive(&shell, &mut cx, 0, Backend::test_reply_line(&answer));
        serve(&shell, &mut cx, 0, "/files", &folders(TOTAL));
        let (cursor, line) = cx.update(|_, cx| {
            shell.update(cx, |shell, _| {
                let host = shell.panes[0].as_mut().unwrap();
                let shown = host.filter.shown.clone().expect("the filter stands");
                host.pane.cursor = shown[3];
                host.prepare_grid_anchor();
                (host.pane.cursor, host.nav.line.expect("a drawn row"))
            })
        });
        step(&shell, &mut cx, 0, Step::OpenCursor);
        serve(
            &shell,
            &mut cx,
            0,
            &format!("/files/{}", name(cursor)),
            &child(),
        );
        step(&shell, &mut cx, 0, Step::Back);
        serve(&shell, &mut cx, 0, "/files", &folders(TOTAL));
        shell.read_with(&cx, |shell, _| {
            let host = shell.panes[0].as_ref().unwrap();
            assert!(host.filter.shown.is_none(), "{view} the filter is gone");
        });
        assert_eq!(stood(&shell, &mut cx, 0), (name(cursor), line), "{view}");
        close(&shell, &mut cx);
    }
}
