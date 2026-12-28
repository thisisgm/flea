//! Round 25 controls: a refused view switch keeps a visible focus and fills the Grid around a short held run.
use super::r23::{r23_assert_held, r23_filtered_close, r23_frame, r23_missing_held, r23_rows};
use super::r24::{
    r24_assert_whole, r24_held, r24_names, r24_open, r24_refuse, r24_supply, r24_wheel_retries,
};
use super::*;
use crate::grid::{
    geometry::{Density, Metrics, ThumbSize},
    layout::Layout,
};
use crate::list::Reveal;
use gpui::TestAppContext;
use std::ops::Range;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Scroll {
    Top,
    // The last page is loaded, then the cursor brings its own row into view.
    Cursor,
    // The cursor is moved off screen again.
    Bottom,
    // The last page is loaded and the cursor never moved from file 0.
    Unmoved,
}

pub(super) struct Case<'a> {
    pub(super) from: &'a str,
    pub(super) thumb: &'a str,
    pub(super) close: &'a [Range<usize>],
    pub(super) cursor: usize,
    pub(super) scroll: Scroll,
    pub(super) held: Range<usize>,
}

fn r25_drag_bottom(f: &mut Fixture, names: &[String]) {
    let mark = f.listing.sent().len();
    drag_scrollbar(f, true);
    r24_supply(f, mark, names);
}

// Lists the changed folder again up to the request for its window, and answers where that request can start.
pub(super) fn r25_relist(f: &mut Fixture, case: &Case, stamp: usize) -> usize {
    let (names, cursor) = (r24_names(), case.cursor);
    let close: Vec<_> = case.close.iter().cloned().flatten().collect();
    let after = f.listing.sent().len();
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"listed","n":1000,"path":"/d","listing":{stamp}}}"#
    )));
    r23_rows(f, 400, &names[400..401], stamp);
    located(f, &names[cursor], cursor as i64);
    r23_filtered_close(f, "f", &close, stamp);
    after
}

type Check = fn(&mut Fixture, &[usize], &str);

fn r25_refused(cx: &mut TestAppContext, case: Case, check: Check) {
    for late in [false, true] {
        r25_refused_once(cx, &case, late, check);
    }
}

// The scrolled and filtered view the case starts from, after its folder changed.
pub(super) fn r25_changed<'a>(cx: &'a mut TestAppContext, case: &Case) -> Fixture<'a> {
    let Case { from, cursor, .. } = *case;
    let close: Vec<_> = case.close.iter().cloned().flatten().collect();
    let names = r24_names();
    let mut f = r24_open(cx, case.thumb, &names);
    f.update(|picker, cx| picker.user_set_view(from, cx));
    draw(&mut f);
    begin(&mut f, "f");
    draw(&mut f);
    let after = f.listing.sent().len();
    r23_filtered_close(&mut f, "f", &close, 1);
    drain_windows(&mut f, after, &names, 1);
    if case.scroll != Scroll::Top {
        r25_drag_bottom(&mut f, &names);
    }
    if case.scroll != Scroll::Unmoved {
        f.update(|picker, cx| picker.move_cursor(cursor, cx));
        draw(&mut f);
    }
    if case.scroll == Scroll::Bottom {
        r25_drag_bottom(&mut f, &names);
    }
    assert_eq!(r24_held(&mut f), case.held, "the held window");
    let old = r23_frame(&mut f);
    r23_assert_held(&mut f, &old, "the old view");
    let visible = matches!(case.scroll, Scroll::Top | Scroll::Cursor);
    assert_eq!(old.contains(&cursor), visible);
    changed(&mut f);
    f
}

// One refusal order: `late` draws a switched frame before the refusal lands.
pub(super) fn r25_refused_once(cx: &mut TestAppContext, case: &Case, late: bool, check: Check) {
    let to = if case.from == "grid" { "list" } else { "grid" };
    let mut f = r25_changed(cx, case);
    let after = r25_relist(&mut f, case, 2);
    for (frame, when) in r24_refuse(&mut f, to, late, after)
        .iter()
        .zip(["first", "settled"])
    {
        check(&mut f, frame, &format!("{when} {to} late={late}"));
    }
    assert_eq!(f.read(|picker| picker.listing.cursor), case.cursor);
    r24_wheel_retries(&mut f);
}

#[gpui::test]
fn r25_visible_focus_stays_when_its_run_covered_the_list(cx: &mut TestAppContext) {
    let case = Case {
        from: "list",
        thumb: "medium",
        close: &[0..20, 500..560, 20..100, 560..600],
        cursor: 0,
        scroll: Scroll::Top,
        held: 0..128,
    };
    r25_refused(cx, case, |f, frame, when| {
        assert!(frame.contains(&0), "{when}: {frame:?}");
        r24_assert_whole(f, 0, when);
    });
}

#[gpui::test]
fn r25_visible_focus_stays_when_its_run_covered_the_grid(cx: &mut TestAppContext) {
    let case = Case {
        from: "grid",
        thumb: "largest",
        close: &[0..12, 500..560, 12..100, 560..600],
        cursor: 0,
        scroll: Scroll::Top,
        held: 0..128,
    };
    r25_refused(cx, case, |_, frame, when| {
        assert!(frame.contains(&0), "{when}: {frame:?}");
    });
}

#[gpui::test]
fn r25_short_run_starts_on_its_leading_partial_row(cx: &mut TestAppContext) {
    let case = Case {
        from: "list",
        thumb: "medium",
        close: &[0..281, 938..972, 281..322, 972..1000, 937..938],
        cursor: 952,
        scroll: Scroll::Cursor,
        held: 937..1000,
    };
    r25_refused(cx, case, |f, frame, when| {
        assert!(frame.contains(&952), "{when}: {frame:?}");
        assert_eq!(r23_missing_held(f, frame), [280], "{when}");
        r24_assert_whole(f, 952, when);
    });
}

#[gpui::test]
fn r25_blanks_off_the_cursor_row_yield_to_a_full_run(cx: &mut TestAppContext) {
    let case = Case {
        from: "list",
        thumb: "medium",
        close: &[0..281, 921..956, 281..305, 956..1000, 920..921],
        cursor: 935,
        scroll: Scroll::Bottom,
        held: 920..1000,
    };
    r25_refused(cx, case, |f, frame, when| {
        assert_eq!(frame.len(), 35, "{when}");
        r23_assert_held(f, frame, when);
    });
}

#[test]
fn r25_grid_runs_show_the_fewest_loading_tiles() {
    for thumb in [ThumbSize::MEDIUM, ThumbSize::named("largest")] {
        let grid = Layout::new(
            Metrics::board(),
            (1000., 611.),
            thumb,
            Density::Compact,
            1000,
            (0., 0.),
        );
        let columns = grid.columns;
        assert!(columns > 1);
        let blanks = |scroll: f32, run: &Range<usize>| {
            grid.drawn(scroll)
                .filter(|rank| !run.contains(rank))
                .count()
        };
        let shows = |scroll: f32, at: usize| {
            let cell = grid.cell(scroll, at);
            cell.y >= -0.01 && cell.y + cell.height <= grid.height + 0.01
        };
        for first in 281..281 + columns {
            for len in 1..(grid.visible_rows() + 3) * columns {
                let run = first..first + len;
                for at in [None, Some(first), Some(first + len / 2), Some(run.end - 1)] {
                    let reveal = Reveal::Within {
                        at,
                        first,
                        last: run.end - 1,
                    };
                    let scroll = grid.scroll_for(0., Some(reveal));
                    assert!(at.is_none_or(|at| shows(scroll, at)), "{run:?} {at:?}");
                    let rows = first / columns - grid.visible_rows()..run.end / columns + 2;
                    let fewest = rows
                        .flat_map(|row| {
                            let top = grid.row_top(row);
                            // A small step clears float rounding at the row edges.
                            [top + 0.005, top + grid.cell_height - grid.height - 0.005]
                        })
                        .filter(|&scroll| at.is_none_or(|at| shows(scroll, at)))
                        .map(|scroll| blanks(scroll, &run))
                        .min()
                        .unwrap();
                    assert_eq!(blanks(scroll, &run), fewest, "{run:?} {at:?}");
                }
            }
        }
    }
}
