//! Swapping the Dual panes leaves each folder on its row's line, and an undone swap leaves no trace in either history.
use super::{child, close, folders, name, place, receive, serve, stand, step, stood, DEEP, TOTAL};
use crate::{
    backend::Event as BackendEvent,
    navigation::history::{Entry, History},
    pane::Kind,
    state::Shell,
    window::{
        dispatch::test_shell::{asked_on, open_in, sent},
        navigate::Step,
        startup::LISTING_WAIT_MS,
    },
};
use flea::{json::field_str, protocol::Reply};
use gpui::{Entity, TestAppContext, VisualTestContext};

#[path = "return_swap_retry_tests.rs"]
mod retried;

const OWN: [&str; 2] = ["/files", "/right"];
const LINES: [f32; 2] = [120., 260.];

fn inside(folder: &str) -> String {
    format!("{folder}/{}", name(DEEP))
}

fn histories(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> [History; 2] {
    shell.read_with(cx, |shell, _| {
        [0, 1].map(|side| shell.panes[side].as_ref().unwrap().nav.history.clone())
    })
}

fn swap(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.swap_panes(window, cx)));
    cx.run_until_parked();
}

fn refuses(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize) {
    let event = BackendEvent::Refused {
        operation: "scan".into(),
        path: asked_on(shell, cx, side),
        message: "No such file or directory".into(),
        mode: 0,
    };
    receive(shell, cx, side, event);
}

// Each side's folder was left once from the same row on another line, and is stood in again on its own line.
fn twice_visited(cx: &mut TestAppContext) -> (Entity<Shell>, VisualTestContext) {
    let (shell, mut cx) = open_in(cx, "default", "dual");
    serve(&shell, &mut cx, 0, OWN[0], &folders(TOTAL));
    let start = asked_on(&shell, &mut cx, 1);
    serve(&shell, &mut cx, 1, &start, &folders(TOTAL));
    step(&shell, &mut cx, 1, Step::Open(OWN[1].into()));
    serve(&shell, &mut cx, 1, OWN[1], &folders(TOTAL));
    for side in [0, 1] {
        stand(&shell, &mut cx, side, DEEP, 45.);
        step(&shell, &mut cx, side, Step::OpenCursor);
        serve(&shell, &mut cx, side, &inside(OWN[side]), &child());
        step(&shell, &mut cx, side, Step::Open(OWN[side].into()));
        serve(&shell, &mut cx, side, OWN[side], &folders(TOTAL));
        stand(&shell, &mut cx, side, DEEP, LINES[side]);
    }
    (shell, cx)
}

fn lands(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    serve(shell, cx, 0, OWN[1], &folders(TOTAL));
    serve(shell, cx, 1, OWN[0], &folders(TOTAL));
}

#[gpui::test]
fn back_and_up_after_a_swap_return_to_the_line_the_swap_left(cx: &mut TestAppContext) {
    for up in [false, true] {
        let (shell, mut cx) = twice_visited(cx);
        swap(&shell, &mut cx);
        lands(&shell, &mut cx);
        for side in [0, 1] {
            let own = OWN[side];
            if up {
                step(&shell, &mut cx, side, Step::Open(inside(own)));
                serve(&shell, &mut cx, side, &inside(own), &child());
                step(&shell, &mut cx, side, Step::Up);
            } else {
                step(&shell, &mut cx, side, Step::Back);
            }
            serve(&shell, &mut cx, side, own, &folders(TOTAL));
            let line = (name(DEEP), LINES[side]);
            assert_eq!(stood(&shell, &mut cx, side), line, "side {side}, up {up}");
        }
        close(&shell, &mut cx);
    }
}

#[gpui::test]
fn an_undone_swap_marks_no_visit_and_returns_to_the_line(cx: &mut TestAppContext) {
    for refused in [0, 1] {
        let (shell, mut cx) = twice_visited(cx);
        let before = histories(&shell, &mut cx);
        let shown = [0, 1].map(|side| place(&shell, &mut cx, side));
        for history in &before {
            assert!(history.back.iter().all(|entry| !entry.stale));
        }
        swap(&shell, &mut cx);
        assert_eq!(
            histories(&shell, &mut cx)[1],
            before[1],
            "the right one waits"
        );
        if refused == 1 {
            serve(&shell, &mut cx, 0, OWN[1], &folders(TOTAL));
        }
        refuses(&shell, &mut cx, refused);
        for (side, own) in OWN.into_iter().enumerate().take(refused + 1) {
            assert_eq!(asked_on(&shell, &mut cx, side), own);
            serve(&shell, &mut cx, side, own, &folders(TOTAL));
        }
        assert_eq!(histories(&shell, &mut cx), before, "side {refused} refused");
        assert_eq!([0, 1].map(|side| place(&shell, &mut cx, side)), shown);
        close(&shell, &mut cx);
    }
}

// The left folder is still out: the user scrolls the right pane, or the folder it waited for lands and is stood in.
#[gpui::test]
fn the_right_pane_returns_to_the_line_it_held_at_its_turn(cx: &mut TestAppContext) {
    for out in [false, true] {
        let (shell, mut cx) = twice_visited(cx);
        if out {
            step(&shell, &mut cx, 1, Step::Open(inside(OWN[1])));
            serve(&shell, &mut cx, 1, &inside(OWN[1]), &child());
            step(&shell, &mut cx, 1, Step::Open(OWN[1].into()));
        }
        swap(&shell, &mut cx);
        serve(&shell, &mut cx, 1, OWN[1], &folders(TOTAL));
        stand(&shell, &mut cx, 1, DEEP, 90.);
        lands(&shell, &mut cx);
        step(&shell, &mut cx, 1, Step::Open(inside(OWN[1])));
        serve(&shell, &mut cx, 1, &inside(OWN[1]), &child());
        step(&shell, &mut cx, 1, Step::Up);
        serve(&shell, &mut cx, 1, OWN[1], &folders(TOTAL));
        assert_eq!(
            stood(&shell, &mut cx, 1),
            (name(DEEP), 90.),
            "Up, out {out}"
        );
        for path in [inside(OWN[1]), OWN[0].into(), OWN[1].into()] {
            step(&shell, &mut cx, 1, Step::Back);
            assert_eq!(asked_on(&shell, &mut cx, 1), path);
            serve(&shell, &mut cx, 1, &path, &folders(TOTAL));
        }
        assert_eq!(
            stood(&shell, &mut cx, 1),
            (name(DEEP), 90.),
            "Back, out {out}"
        );
        close(&shell, &mut cx);
    }
}

// A Back still out was owed its line and never landed, so the swap passes that line on and departs nothing.
#[gpui::test]
fn a_return_still_out_keeps_its_line_through_a_swap(cx: &mut TestAppContext) {
    for refused in [false, true] {
        let (shell, mut cx) = twice_visited(cx);
        step(&shell, &mut cx, 0, Step::OpenCursor);
        serve(&shell, &mut cx, 0, &inside(OWN[0]), &child());
        step(&shell, &mut cx, 0, Step::Back);
        let before = histories(&shell, &mut cx);
        swap(&shell, &mut cx);
        if refused {
            refuses(&shell, &mut cx, 0);
            assert_eq!(histories(&shell, &mut cx), before);
        } else {
            lands(&shell, &mut cx);
            step(&shell, &mut cx, 0, Step::Back);
        }
        serve(&shell, &mut cx, 0, OWN[0], &folders(TOTAL));
        let line = (name(DEEP), LINES[0]);
        assert_eq!(stood(&shell, &mut cx, 0), line, "refused {refused}");
        close(&shell, &mut cx);
    }
}

// The one list request for `folder` since the last call, answered as Listing::first_start does: the first window holds
// the row the request named, and starts at the top when it named none.
fn answers_the_request(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    side: usize,
    folder: &str,
) -> Option<String> {
    let asked = |line: &String| {
        field_str(line, "c").as_deref() == Some("list")
            && field_str(line, "path").as_deref() == Some(folder)
    };
    let lists: Vec<String> = sent().into_iter().filter(asked).collect();
    assert_eq!(lists.len(), 1, "{lists:?}");
    let select = field_str(&lists[0], "select");
    let all = folders(TOTAL);
    let at = all
        .iter()
        .position(|row| Some(format!("{folder}/{}", row.name)) == select);
    let (first, listing) = shell.read_with(cx, |shell, _| {
        let pane = &shell.panes[side].as_ref().unwrap().pane;
        let pending = pane.swap.pending.as_ref().unwrap();
        (pending.first, pane.greatest_listing + 1)
    });
    assert!(first <= DEEP, "the row is outside the top window");
    let start = at
        .filter(|&at| at >= first)
        .map_or(0, |at| (at - first / 2).min(TOTAL - first));
    for reply in [
        Reply::Listed {
            path: folder.into(),
            total: TOTAL,
        },
        Reply::Rows {
            start,
            rows: all[start..start + first].to_vec(),
            listing,
        },
    ] {
        receive(shell, cx, side, BackendEvent::Reply(reply));
    }
    select
}

// An Up still out names its row by the child alone, so the request that undoes the swap has to ask for that row.
#[gpui::test]
fn an_undone_swap_asks_for_the_row_an_up_still_out_owed(cx: &mut TestAppContext) {
    for (side, refused) in [(0, 0), (0, 1), (1, 1)] {
        let (shell, mut cx) = twice_visited(cx);
        let own = OWN[side];
        step(&shell, &mut cx, side, Step::OpenCursor);
        serve(&shell, &mut cx, side, &inside(own), &child());
        step(&shell, &mut cx, side, Step::Up);
        let before = histories(&shell, &mut cx);
        swap(&shell, &mut cx);
        if refused == 1 {
            serve(&shell, &mut cx, 0, OWN[1], &folders(TOTAL));
        }
        sent();
        refuses(&shell, &mut cx, refused);
        assert_eq!(asked_on(&shell, &mut cx, side), own);
        let select = answers_the_request(&shell, &mut cx, side, own);
        assert_eq!(select, Some(inside(own)), "side {side}, {refused} refused");
        serve(&shell, &mut cx, side, own, &folders(TOTAL));
        let line = (name(DEEP), LINES[side]);
        assert_eq!(stood(&shell, &mut cx, side), line, "{refused} refused");
        assert_eq!(histories(&shell, &mut cx), before);
        close(&shell, &mut cx);
    }
}

// The listing the right pane is out for never answers, so its Waiting screen publishes the folder asked for.
fn waits(shell: &Entity<Shell>, cx: &mut VisualTestContext, folder: &str) {
    cx.advance_clock(std::time::Duration::from_millis(LISTING_WAIT_MS + 1));
    cx.run_until_parked();
    shell.read_with(cx, |shell, _| {
        let pane = &shell.panes[1].as_ref().unwrap().pane;
        assert!(pane.busy());
        assert_eq!((pane.state.kind, pane.path()), (Kind::Waiting, folder));
    });
}

// The right pane's Back step after a finished swap, and its folder's visits in the order they were left.
fn left_right(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (Entry, Vec<Entry>) {
    lands(shell, cx);
    shell.read_with(cx, |shell, _| {
        assert!(shell.dual_focus.swap.is_none(), "the swap completed");
        assert_eq!(shell.panes[1].as_ref().unwrap().path, OWN[0]);
    });
    let mut back = histories(shell, cx)[1].back.clone();
    let left = back.pop().unwrap();
    back.retain(|entry| entry.path == OWN[1] && entry.line.is_some());
    (left, back)
}

fn up_returns_to_its_line(shell: &Entity<Shell>, cx: &mut VisualTestContext, case: &str) {
    step(shell, cx, 1, Step::Open(inside(OWN[1])));
    serve(shell, cx, 1, &inside(OWN[1]), &child());
    step(shell, cx, 1, Step::Up);
    serve(shell, cx, 1, OWN[1], &folders(TOTAL));
    assert_eq!(stood(shell, cx, 1), (name(DEEP), LINES[1]), "{case}");
}

// How the right pane left its folder and asked for it again without one row of it drawn since.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Undrawn {
    Answered,
    Unanswered,
    Retried,
    Refused,
    Reopened,
    RefusedThenWaited,
}

// Nothing of the folder was drawn since its last visit, so leaving it again leaves that visit the latest one.
#[gpui::test]
fn an_undrawn_right_pane_leaves_its_last_visit_usable(cx: &mut TestAppContext) {
    use Undrawn::*;
    for how in [
        Answered,
        Unanswered,
        Retried,
        Refused,
        Reopened,
        RefusedThenWaited,
    ] {
        let case = format!("{how:?}");
        let (shell, mut cx) = twice_visited(cx);
        let refused = matches!(how, Refused | Reopened | RefusedThenWaited);
        if refused {
            step(&shell, &mut cx, 1, Step::Open("/broken".into()));
            refuses(&shell, &mut cx, 1);
            shell.read_with(&cx, |shell, _| {
                let pane = &shell.panes[1].as_ref().unwrap().pane;
                assert!(!pane.busy());
                assert_eq!((pane.state.kind, pane.path()), (Kind::Error, OWN[1]));
            });
        } else {
            step(&shell, &mut cx, 1, Step::Open(inside(OWN[1])));
            if how == Answered {
                serve(&shell, &mut cx, 1, &inside(OWN[1]), &child());
            } else {
                waits(&shell, &mut cx, &inside(OWN[1]));
            }
        }
        if how != Refused {
            step(&shell, &mut cx, 1, Step::Open(OWN[1].into()));
        }
        if !matches!(how, Refused | Reopened) {
            waits(&shell, &mut cx, OWN[1]);
        }
        if how == Retried {
            step(&shell, &mut cx, 1, Step::Retry);
            waits(&shell, &mut cx, OWN[1]);
        }
        swap(&shell, &mut cx);
        let (left, visits) = left_right(&shell, &mut cx);
        assert_eq!(left, Entry::new(OWN[1], "", 0), "{case}");
        let last = visits.last().unwrap();
        assert_eq!((last.line, last.stale), (Some(LINES[1]), false), "{case}");
        up_returns_to_its_line(&shell, &mut cx, &case);
        close(&shell, &mut cx);
    }
}

// The right pane's Waiting screen can also come up between the press and its turn.

#[path = "return_swap_tests_unpresented_visits.rs"]
mod unpresented_visits;
