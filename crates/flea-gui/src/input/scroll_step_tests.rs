//! A keyboard step inside the scrolloff margin keeps the view where it is, or scrolls only toward its travel by the step.
use super::{reveal, reveal_step};
use crate::input::Frame;

const ROW: f32 = 30.;
const VIEW: f32 = 600.;
const TOTAL: usize = 100;

// 20 whole rows over 100, so the margin is the full three rows.
fn frame(scroll: f32) -> Frame {
    Frame {
        bounds: gpui::Bounds::new(
            gpui::point(gpui::px(0.), gpui::px(0.)),
            gpui::size(gpui::px(200.), gpui::px(VIEW)),
        ),
        row: ROW,
        lane: 0.,
        content: TOTAL as f32 * ROW,
        scroll,
        listing: 1,
        total: TOTAL,
        columns: 1,
        cell_width: 200.,
        grow: crate::list::pane::Grow::default(),
        cell_origin: (0., 0.),
    }
}

fn row(at: f32) -> f32 {
    at * ROW
}

#[test]
fn b95_down_inside_the_top_margin_keeps_the_view() {
    // Row 10 is the first visible row; the cursor sits on row 11, one inside the margin, and moves down.
    assert_eq!(
        reveal(frame(row(10.)), 12, 3),
        row(9.),
        "the plain reveal pulls the view against the travel"
    );
    assert_eq!(reveal_step(frame(row(10.)), 11, 12, 3), row(10.));
    assert_eq!(reveal_step(frame(row(10.)), 10, 11, 3), row(10.));
}

#[test]
fn b95_up_inside_the_bottom_margin_keeps_the_view() {
    // Rows 10 to 29 are visible; row 28 is inside the bottom margin and moves up.
    assert_eq!(
        reveal(frame(row(10.)), 27, 3),
        row(11.),
        "the plain reveal pushes the view against the travel"
    );
    assert_eq!(reveal_step(frame(row(10.)), 28, 27, 3), row(10.));
    assert_eq!(reveal_step(frame(row(10.)), 29, 28, 3), row(10.));
}

#[test]
fn b95_a_step_toward_the_edge_inside_the_margin_scrolls_by_the_step_only() {
    assert_eq!(
        reveal(frame(row(10.)), 10, 3),
        row(7.),
        "the plain reveal snaps three rows at once"
    );
    assert_eq!(reveal_step(frame(row(10.)), 11, 10, 3), row(9.));
    assert_eq!(reveal_step(frame(row(10.)), 28, 29, 3), row(11.));
    // The cursor keeps its place on screen until the list end stops the view.
    assert_eq!(reveal_step(frame(row(1.)), 2, 1, 3), 0.);
    assert_eq!(reveal_step(frame(row(80.)), 98, 99, 3), row(80.));
}

#[test]
fn b95_pixel_offsets_survive_steps_inside_the_margin() {
    let cut = row(10.) + 7.;
    // Row 10 is cut at the top: a step down inside the margin keeps the offset to the pixel.
    assert_eq!(reveal_step(frame(cut), 11, 12, 3), cut);
    assert_eq!(reveal_step(frame(cut), 15, 16, 3), cut);
    // Toward the top edge the view moves by exactly one row and keeps its offset.
    assert_eq!(reveal_step(frame(cut), 12, 11, 3), cut - ROW);
    // A step up inside the bottom margin moves nothing.
    assert_eq!(reveal_step(frame(cut), 28, 27, 3), cut);
}

#[test]
fn b95_a_cut_cursor_row_never_pulls_the_view_against_the_travel() {
    // Row 10 is cut at the top and row 30 at the bottom; a step away from the cut keeps the view.
    let cut = row(10.) + 7.;
    assert_eq!(
        reveal(frame(cut), 29, 3),
        row(13.),
        "the plain reveal pushes the view down"
    );
    assert_eq!(reveal_step(frame(cut), 30, 29, 3), cut);
    assert_eq!(reveal_step(frame(cut), 10, 11, 3), cut);
    // A step past the cut shows the new row whole, flush on the edge it travels to.
    assert_eq!(reveal_step(frame(cut), 30, 31, 3), row(32.) - VIEW);
    assert_eq!(reveal_step(frame(cut), 10, 9, 3), row(9.));
}

#[test]
fn b95_steps_clear_of_the_margin_keep_the_plain_reveal() {
    // Crossing into the margin from outside scrolls by the margin, row aligned, as before.
    assert_eq!(
        reveal_step(frame(row(10.)), 26, 27, 3),
        reveal(frame(row(10.)), 27, 3)
    );
    assert_eq!(reveal_step(frame(row(10.)), 26, 27, 3), row(11.));
    assert_eq!(reveal_step(frame(row(10.)), 13, 12, 3), row(9.));
    assert_eq!(reveal_step(frame(row(10.)), 15, 16, 3), row(10.));
    // A long step from clear of the margin lands where the plain reveal lands.
    for (from, to, scroll) in [
        (15, 25, row(10.)),
        (15, 99, row(10.)),
        (50, 0, row(40.)),
        (45, 35, row(40.)),
    ] {
        assert_eq!(
            reveal_step(frame(scroll), from, to, 3),
            reveal(frame(scroll), to, 3),
            "{from} to {to}"
        );
    }
}

#[test]
fn b95_a_cursor_off_screen_lands_with_its_context() {
    // After a wheel took the cursor out of view, the next key shows it with its three rows, as before.
    assert_eq!(
        reveal_step(frame(row(40.)), 5, 6, 3),
        reveal(frame(row(40.)), 6, 3)
    );
    assert_eq!(
        reveal_step(frame(row(0.)), 60, 59, 3),
        reveal(frame(row(0.)), 59, 3)
    );
}

#[test]
fn b95_a_step_that_stays_put_keeps_the_view() {
    assert_eq!(reveal_step(frame(row(10.)), 11, 11, 3), row(10.));
}

#[test]
fn b95_a_step_held_at_a_list_end_shows_a_cut_row_whole() {
    // Up on a cut first row and Down on a cut last row bring it in whole, as the plain reveal did.
    assert_eq!(reveal_step(frame(7.), 0, 0, 3), 0.);
    assert_eq!(reveal_step(frame(row(80.) - 7.), 99, 99, 3), row(80.));
    // A row grown taller than the view keeps its top in view, as the up step does.
    let mut tall = frame(0.);
    tall.grow = crate::list::pane::Grow { at: 0, band: VIEW };
    tall.content += VIEW;
    assert_eq!(reveal_step(tall, 0, 0, 3), 0.);
}

#[test]
fn b95_walks_never_scroll_against_the_travel_and_keep_the_cursor_whole() {
    for start in [0., 7., row(10.) + 13., row(80.)] {
        for from in 0..TOTAL {
            let mut scroll = start;
            let top = from as f32 * ROW;
            if top < scroll || top + ROW > scroll + VIEW {
                continue;
            }
            let mut at = from;
            for to in (from + 1..TOTAL).chain((0..TOTAL - 1).rev()) {
                let next = reveal_step(frame(scroll), at, to, 3);
                if to > at {
                    assert!(
                        next >= scroll,
                        "down from {at} pulled {scroll} back to {next}"
                    );
                } else {
                    assert!(next <= scroll, "up from {at} pushed {scroll} on to {next}");
                }
                assert!((next - scroll).abs() <= (to as f32 - at as f32).abs() * ROW + 0.01);
                let top = to as f32 * ROW;
                assert!(
                    top >= next && top + ROW <= next + VIEW,
                    "row {to} hidden at {next}"
                );
                scroll = next;
                at = to;
            }
        }
    }
}
