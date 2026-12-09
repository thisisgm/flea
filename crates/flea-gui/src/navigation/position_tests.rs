use super::Lines;
use crate::list::pane::{Pane, ROW_HEIGHT};
use flea::protocol::{Reply, RowFacts};

fn listed(rows: usize) -> Pane {
    let mut pane = Pane::new("/files".into(), 620.);
    let path = pane.path().to_owned();
    let facts = (0..rows)
        .map(|i| RowFacts {
            name: format!("{i:06}"),
            ..RowFacts::default()
        })
        .collect();
    pane.receive(Reply::Listed { path, total: rows }).unwrap();
    pane.receive(Reply::Rows {
        start: 0,
        rows: facts,
        listing: 1,
    })
    .unwrap();
    pane
}

#[test]
fn a_filtered_row_is_remembered_on_the_line_it_was_drawn_on() {
    let mut pane = listed(320);
    pane.cursor = 100;
    let mut lines = Lines {
        shown: Some([5, 50, 100, 200].into()),
        ..Lines::default()
    };
    // Third of the drawn rows with the filtered list unscrolled: back unfiltered, row 100 stands third again.
    lines.remember(&pane);
    lines.shown = None;
    lines.restore(&mut pane, "000100");
    assert_eq!(pane.scroll_y, 98. * ROW_HEIGHT);
}

#[test]
fn an_unfiltered_row_keeps_its_line_on_screen() {
    let mut pane = listed(320);
    pane.cursor = 100;
    pane.scroll_to(95. * ROW_HEIGHT);
    let mut lines = Lines::default();
    lines.remember(&pane);
    pane.scroll_to(0.);
    lines.restore(&mut pane, "000100");
    assert_eq!(pane.scroll_y, 95. * ROW_HEIGHT);
}

#[test]
fn a_row_landed_on_under_a_standing_filter_takes_its_line_among_the_drawn_rows() {
    let mut pane = listed(320);
    pane.cursor = 100;
    let mut lines = Lines {
        shown: Some([5, 50, 100, 200].into()),
        ..Lines::default()
    };
    lines.remember(&pane);
    // Same folder, filter still standing: row 100 is the third drawn row, so the scroll stays at the top.
    pane.scroll_to(40. * ROW_HEIGHT);
    lines.restore(&mut pane, "000100");
    assert_eq!(pane.scroll_y, 0.);
    // A row the filter hides is left where it is.
    lines.shown = Some([5, 50].into());
    pane.scroll_to(40. * ROW_HEIGHT);
    lines.restore(&mut pane, "000100");
    assert_eq!(pane.scroll_y, 40. * ROW_HEIGHT);
}

#[test]
fn under_grid_the_tile_rows_offset_is_handed_back() {
    let mut pane = listed(320);
    pane.cursor = 100;
    // Six tiles a row, 120 px each, scrolled so row 16 (tiles 96 to 101) stands 50 px below the top.
    let grid = super::super::anchor::Viewport {
        columns: 6,
        row_height: 120.,
        origin: 0.,
        scroll: 16. * 120. - 50.,
        shown: None,
    };
    let mut lines = Lines {
        grid: Some(grid),
        ..Lines::default()
    };
    lines.remember(&pane);
    assert_eq!(lines.restore(&mut pane, "000100"), Some(50.));
    // Back in List, the same folder keeps its List line rather than Grid's offset.
    lines.grid = None;
    assert_eq!(lines.restore(&mut pane, "000100"), None);
}

#[test]
fn navigator_restore_line_respects_keep_screen_line_flag() {
    let mut pane = listed(320);
    pane.cursor = 100;
    pane.scroll_to(95. * ROW_HEIGHT);
    let mut nav = super::super::Navigator::default();
    nav.lines.remember(&pane);

    pane.scroll_to(0.);
    nav.keep_screen_line = false;
    nav.restore_line(&mut pane, "000100");
    assert_eq!(pane.scroll_y, 0., "off by default: scroll stays unchanged");
    assert!(nav.grid_landing.is_none());

    nav.keep_screen_line = true;
    nav.restore_line(&mut pane, "000100");
    assert_eq!(pane.scroll_y, 95. * ROW_HEIGHT);
}

#[test]
fn navigator_restore_line_sets_grid_landing_and_ignores_mismatched_name() {
    let mut pane = listed(320);
    pane.cursor = 100;
    let grid = super::super::anchor::Viewport {
        columns: 6,
        row_height: 120.,
        origin: 0.,
        scroll: 16. * 120. - 50.,
        shown: None,
    };
    let mut nav = super::super::Navigator::default();
    nav.keep_screen_line = true;
    nav.lines.grid = Some(grid);
    nav.lines.remember(&pane);

    nav.restore_line(&mut pane, "000099");
    assert!(
        nav.grid_landing.is_none(),
        "landing on a different row name does not restore the old offset"
    );

    nav.restore_line(&mut pane, "000100");
    assert_eq!(nav.grid_landing, Some((pane.held.listing, 100, 50.)));
}
