//! Round 24 controls: a refused view switch lands where the new view has the fewest loading rows.
use super::r23::{
    r23_assert_held, r23_drawn, r23_filtered_close, r23_frame, r23_list_calls, r23_missing_held,
    r23_refused_window, r23_requested_window, r23_rows,
};
use super::*;
use crate::g2::picker_portal::pointer_tests::notch;
use crate::grid::geometry::ThumbSize;
use gpui::{px, size, TestAppContext};

pub(super) fn r24_open<'a>(
    cx: &'a mut TestAppContext,
    thumb: &str,
    names: &[String],
) -> Fixture<'a> {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    f.listing.say(Line::Reply(
        r#"{"t":"listed","n":1000,"path":"/d","listing":1}"#.into(),
    ));
    r23_rows(&mut f, 0, &names[..128], 1);
    focus_list(&mut f);
    f.cx.simulate_resize(size(px(1280.), px(800.)));
    f.update(|picker, cx| {
        picker.browse.listing.update(cx, |view, _| {
            view.set_thumbnail(ThumbSize::named(thumb));
        });
    });
    f
}

pub(super) fn r24_names() -> Vec<String> {
    (0..1000).map(|i| format!("file-{i:03}.txt")).collect()
}

pub(super) fn r24_supply(f: &mut Fixture, mark: usize, names: &[String]) {
    f.cx.run_until_parked();
    if let Some((start, count)) = r23_requested_window(f, mark) {
        let end = (start + count).min(names.len());
        r23_rows(f, start, &names[start..end], 1);
    }
    draw(f);
}

fn r24_scroll_list(f: &mut Fixture, names: &[String], row: usize) {
    let mark = f.listing.sent().len();
    f.update(|picker, cx| {
        picker.browse.listing.update(cx, |view, cx| {
            let pitch = view.drawn().file_metrics().row;
            view.position((0., f64::from(row as f32 * pitch)), cx);
        });
    });
    r24_supply(f, mark, names);
}

pub(super) fn r24_held(f: &mut Fixture) -> std::ops::Range<usize> {
    f.update(|picker, cx| {
        let held = picker.browse.listing.read(cx).listing().held();
        held.start..held.start + held.rows.len()
    })
}

// One drawn frame, copied before anything that answers it runs.
pub(super) struct Seen {
    pub(super) rows: Vec<usize>,
    pub(super) offset: f32,
    // The top and bottom of each drawn row or tile, from the top of the view.
    cells: Vec<(f32, f32)>,
    height: f32,
}

pub(super) fn r24_seen(picker: &Picker, cx: &gpui::App) -> Seen {
    let rows = r23_drawn(picker, cx);
    let view = picker.browse.listing.read(cx);
    if view.view_mode() == "grid" {
        let state = view.grid_state();
        let state = state.borrow();
        let layout = state.layout.expect("drawn Grid");
        let cell = |view| layout.cell(state.scroll, view);
        return Seen {
            rows,
            offset: state.scroll,
            cells: (state.drawn().iter().map(|tile| cell(tile.view)))
                .map(|cell| (cell.y, cell.y + cell.height))
                .collect(),
            height: layout.height,
        };
    }
    let state = view.drawn();
    let (row, offset) = (state.file_metrics().row, state.drawn.scroll_y);
    Seen {
        rows,
        offset,
        cells: (state.visible().iter().map(|shown| shown.view as f32))
            .map(|at| (at * row - offset, (at + 1.) * row - offset))
            .collect(),
        height: f32::from(state.drawn.bounds.size.height),
    }
}

pub(super) fn r24_frame(f: &mut Fixture) -> Seen {
    let picker = f.picker.clone();
    f.cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        r24_seen(picker.read(cx), cx)
    })
}

// The file's whole row or tile was inside the view of that frame.
pub(super) fn r24_assert_whole(frame: &Seen, file: usize, when: &str) {
    let at = frame.rows.iter().position(|&row| row == file);
    let (top, bottom) = frame.cells[at.expect("drawn file")];
    assert!(
        top >= -0.01 && bottom <= frame.height + 0.01,
        "{when}: {file} spans {top}..{bottom} of {}",
        frame.height
    );
}

// The backend's refusal of the refresh window sent since `after`.
pub(super) fn r24_refusal(f: &Fixture, after: usize) -> String {
    let generation = f.listing.sent()[after..]
        .iter()
        .rev()
        .filter(|line| flea::json::field_str(line, "c").as_deref() == Some("window"))
        .find_map(|line| flea::json::field_usize(line, "pickerGen"))
        .expect("refresh window request");
    r23_refused_window(generation)
}

// Switches the view and refuses the refresh window sent since `after`, then answers with the first and settled frames.
pub(super) fn r24_refuse(f: &mut Fixture, to: &str, late: bool, after: usize) -> [Seen; 2] {
    let reply = r24_refusal(f, after);
    let calls = r23_list_calls(f);
    f.update(|picker, cx| picker.user_set_view(to, cx));
    if late {
        let _ = r23_frame(f);
    }
    f.update(|picker, cx| picker.listing_line(&reply, cx));
    assert!(f.read(|picker| picker.browse.rows_stale()));
    let first = r24_frame(f);
    f.cx.run_until_parked();
    let settled = r24_frame(f);
    assert!(!first.rows.is_empty(), "the switched frame draws rows");
    assert_eq!(
        settled.offset, first.offset,
        "the settled frame never moves"
    );
    assert_eq!(r23_list_calls(f), calls, "a refusal never retries alone");
    [first, settled]
}

pub(super) fn r24_wheel_retries(f: &mut Fixture) {
    let calls = r23_list_calls(f);
    notch(f, -3., false);
    assert_eq!(r23_list_calls(f), calls + 1, "fresh wheel input retries");
}

// The cursor sits on the last held row, in the initial window or in the one a scroll to `row` asks for.
fn r24_trailing(cx: &mut TestAppContext, thumb: &str, row: Option<usize>, held: (usize, usize)) {
    for late in [false, true] {
        let names = r24_names();
        let mut f = r24_open(cx, thumb, &names);
        f.update(|picker, cx| picker.user_set_view("grid", cx));
        draw(&mut f);
        f.update(|picker, cx| picker.user_set_view("list", cx));
        draw(&mut f);
        if let Some(row) = row {
            r24_scroll_list(&mut f, &names, 983);
            r24_scroll_list(&mut f, &names, row);
        }
        assert_eq!(r24_held(&mut f), held.0..held.1, "{thumb} held window");
        let cursor = held.1 - 1;
        f.update(|picker, cx| picker.move_cursor(cursor, cx));
        draw(&mut f);
        r24_scroll_list(&mut f, &names, row.unwrap_or(0));
        assert_eq!(r24_held(&mut f), held.0..held.1, "{thumb} keeps its window");
        changed(&mut f);
        let after = f.listing.sent().len();
        f.listing.say(Line::Reply(
            r#"{"t":"listed","n":1000,"path":"/d","listing":2}"#.into(),
        ));
        r23_rows(&mut f, cursor, &names[cursor..=cursor], 2);
        located(&mut f, &names[cursor], cursor as i64);
        for (frame, when) in r24_refuse(&mut f, "grid", late, after)
            .iter()
            .zip(["first", "settled"])
        {
            let columns = f.update(|picker, cx| {
                let state = picker.browse.listing.read(cx).grid_state();
                let layout = state.borrow().layout;
                layout.expect("drawn Grid").columns
            });
            assert_ne!(held.1 % columns, 0, "{thumb} ends on a partial tile row");
            r24_assert_whole(frame, cursor, when);
            let missing = r23_missing_held(&mut f, &frame.rows);
            let unavoidable: Vec<_> = (held.1..held.1.next_multiple_of(columns)).collect();
            assert_eq!(missing, unavoidable, "{when} {thumb} late={late}");
        }
        assert_eq!(f.read(|picker| picker.listing.cursor), cursor);
        r24_wheel_retries(&mut f);
    }
}

#[gpui::test]
fn r24_trailing_cursor_keeps_held_rows_above_it_small(cx: &mut TestAppContext) {
    r24_trailing(cx, "small", None, (0, 128));
    r24_trailing(cx, "small", Some(0), (0, 144));
}

#[gpui::test]
fn r24_trailing_cursor_keeps_held_rows_above_it_medium(cx: &mut TestAppContext) {
    r24_trailing(cx, "medium", None, (0, 128));
    r24_trailing(cx, "medium", Some(156), (100, 230));
}

#[gpui::test]
fn r24_trailing_cursor_keeps_held_rows_above_it_large(cx: &mut TestAppContext) {
    r24_trailing(cx, "large", None, (0, 128));
}

#[gpui::test]
fn r24_trailing_cursor_keeps_held_rows_above_it_largest(cx: &mut TestAppContext) {
    r24_trailing(cx, "largest", None, (0, 128));
}

// Cursor 0 is unheld; the held ranks are one long run and a short tail the old view covered.
fn r24_ranked(cx: &mut TestAppContext, from: &str, thumb: &str, close: &[usize]) {
    let to = if from == "grid" { "list" } else { "grid" };
    for late in [false, true] {
        let names = r24_names();
        let mut f = r24_open(cx, thumb, &names);
        f.update(|picker, cx| picker.user_set_view(from, cx));
        draw(&mut f);
        begin(&mut f, "f");
        draw(&mut f);
        let after = f.listing.sent().len();
        r23_filtered_close(&mut f, "f", close, 1);
        drain_windows(&mut f, after, &names, 1);
        let mark = f.listing.sent().len();
        drag_scrollbar(&mut f, true);
        r24_supply(&mut f, mark, &names);
        let old = r23_frame(&mut f);
        r23_assert_held(&mut f, &old, "the old view");
        assert!(r24_held(&mut f).start > 0, "cursor 0 is unheld");
        changed(&mut f);
        let after = f.listing.sent().len();
        listed_window(&mut f, &names, 2);
        located(&mut f, &names[0], 0);
        r23_filtered_close(&mut f, "f", close, 2);
        for (frame, when) in r24_refuse(&mut f, to, late, after)
            .iter()
            .zip(["first", "settled"])
        {
            r23_assert_held(&mut f, &frame.rows, &format!("{when} {to} late={late}"));
        }
        assert_eq!(f.read(|picker| picker.listing.cursor), 0);
        r24_wheel_retries(&mut f);
    }
}

#[gpui::test]
fn r24_ranked_list_to_grid_skips_a_tail_that_fills_only_the_list(cx: &mut TestAppContext) {
    let close: Vec<_> = [0..280, 921..981, 280..305, 981..1000, 920..921]
        .into_iter()
        .flatten()
        .collect();
    assert_eq!(close.len(), 385);
    r24_ranked(cx, "list", "medium", &close);
}

#[gpui::test]
fn r24_ranked_grid_to_list_skips_a_tail_that_fills_only_the_grid(cx: &mut TestAppContext) {
    let close: Vec<_> = [0..42, 931..973, 42..351, 992..999, 930..931, 999..1000]
        .into_iter()
        .flatten()
        .collect();
    assert_eq!(close.len(), 402);
    r24_ranked(cx, "grid", "largest", &close);
}

#[gpui::test]
fn r24_ranked_list_to_grid_finds_the_run_before_the_tail(cx: &mut TestAppContext) {
    let close: Vec<_> = [0..42, 931..973, 42..343, 984..999, 930..931, 999..1000]
        .into_iter()
        .flatten()
        .collect();
    assert_eq!(close.len(), 402);
    r24_ranked(cx, "list", "medium", &close);
}

// A cleared sparse filter leaves held rows that name their own indices, with a gap after row 0.
fn r24_sparse_clear(cx: &mut TestAppContext, from: &str, thumb: &str, cursor: usize) {
    let to = if from == "grid" { "list" } else { "grid" };
    for late in [false, true] {
        let matches: Vec<_> = std::iter::once(0).chain(700..760).collect();
        let (mut f, names) = sparse(cx, from == "grid", &matches, false);
        let after = f.listing.sent().len();
        f.cx.simulate_resize(size(px(1280.), px(800.)));
        f.update(|picker, cx| {
            picker.browse.listing.update(cx, |view, _| {
                view.set_thumbnail(ThumbSize::named(thumb));
            });
        });
        draw(&mut f);
        drain_windows(&mut f, after, &names, 2);
        f.update(|picker, cx| picker.move_cursor(cursor, cx));
        draw(&mut f);
        changed(&mut f);
        keys(&mut f, "escape");
        f.update(|picker, cx| {
            let view = picker.browse.listing.read(cx);
            assert!(view.shown().is_none(), "the filter is cleared");
            let held = view.listing().held();
            assert!(held.indexed() && held.row(0).is_some());
            assert!(held.row(1).is_none() && held.row(cursor).is_some());
        });
        let after = f.listing.sent().len();
        f.listing.say(Line::Reply(
            r#"{"t":"listed","n":1000,"path":"/d","listing":3}"#.into(),
        ));
        r23_rows(&mut f, 400, &names[400..401], 3);
        located(&mut f, &names[cursor], cursor as i64);
        for (frame, when) in r24_refuse(&mut f, to, late, after)
            .iter()
            .zip(["first", "settled"])
        {
            r23_assert_held(&mut f, &frame.rows, &format!("{when} {to} cursor={cursor}"));
            if cursor != 0 {
                r24_assert_whole(frame, cursor, when);
            }
        }
        r24_wheel_retries(&mut f);
    }
}

#[gpui::test]
fn r24_cleared_sparse_filter_grid_to_list_draws_held_rows(cx: &mut TestAppContext) {
    r24_sparse_clear(cx, "grid", "medium", 0);
    r24_sparse_clear(cx, "grid", "medium", 705);
}

#[gpui::test]
fn r24_cleared_sparse_filter_list_to_grid_draws_held_tiles(cx: &mut TestAppContext) {
    r24_sparse_clear(cx, "list", "largest", 0);
    r24_sparse_clear(cx, "list", "largest", 705);
}
