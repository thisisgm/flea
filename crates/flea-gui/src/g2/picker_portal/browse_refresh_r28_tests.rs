//! Round 28 controls: a short Grid run keeps its loaded tiles in view when the top margin draws one row less.
use super::r25::{Case, Scroll};
use super::r27::r27_resized;
use crate::grid::{
    geometry::{Density, Metrics, ThumbSize},
    layout::Layout,
};
use crate::list::{pane::Held, Reveal};
use gpui::TestAppContext;
use std::ops::Range;

// 15 columns. Offset 0 draws 45 tiles and every other row position draws 60.
fn r28_grid(total: usize) -> Layout {
    let grid = Layout::new(
        Metrics::board(),
        (2230., 406.),
        ThumbSize::MEDIUM,
        Density::Compact,
        total,
        (0., 0.),
    );
    assert_eq!((grid.columns, grid.visible_rows()), (15, 4));
    assert_eq!(grid.drawn(0.), 0..45);
    assert_eq!(grid.drawn(grid.row_top(1)).len(), 60);
    grid
}

// Files 300 to 427 are loaded. Settles a refused switch of the ranked files, then answers the drawn and the loaded ranks.
fn r28_settled(
    shown: &[Range<usize>],
    rank: usize,
    prior: (usize, usize),
) -> (Range<usize>, Vec<usize>) {
    let shown: Vec<_> = shown.iter().cloned().flatten().collect();
    let held = Held {
        listing: 1,
        total: 1000,
        start: 300,
        rows: vec![Default::default(); 128],
    };
    let grid = r28_grid(shown.len());
    let reveal = Some(Reveal::Refused { rank, prior });
    let scroll = grid.settle(0., reveal, &held, Some(&shown));
    assert_eq!(grid.settle(scroll, reveal, &held, Some(&shown)), scroll);
    let drawn = grid.drawn(scroll);
    let mut loaded = Vec::from_iter(drawn.clone());
    loaded.retain(|&rank| held.row(shown[rank]).is_some());
    (drawn, loaded)
}

#[test]
fn r28_fallback_view_never_misses_its_run() {
    let (drawn, loaded) = r28_settled(&[0..60, 300..313, 500..667], 0, (60, 73));
    assert!(drawn.start <= 72 && drawn.end > 60, "{drawn:?}");
    assert_eq!(loaded, Vec::from_iter(60..73), "{drawn:?}");
}

#[test]
fn r28_fallback_view_keeps_a_run_the_top_rows_cut() {
    let (drawn, loaded) = r28_settled(&[0..44, 300..311, 500..685], 0, (44, 55));
    assert_eq!(loaded, Vec::from_iter(44..55), "{drawn:?}");
}

#[test]
fn r28_focus_view_keeps_a_run_the_top_rows_cut() {
    let (drawn, loaded) = r28_settled(&[0..44, 300..311, 500..685], 44, (44, 55));
    assert_eq!(loaded, Vec::from_iter(44..55), "{drawn:?}");
}

#[test]
fn r28_lone_loaded_tile_above_never_hides_a_longer_run() {
    let shown = [0..5, 320..321, 5..59, 300..313, 500..667];
    let (drawn, loaded) = r28_settled(&shown, 0, (60, 73));
    assert_eq!(loaded, Vec::from_iter(60..73), "{drawn:?}");
}

// The focus view has 28 of 45 tiles loading and the view of the longer run has 30 of 60.
#[test]
fn r28_focus_stays_when_the_other_view_has_more_loading_tiles() {
    let shown = [300..317, 0..88, 317..347, 500..605];
    let (drawn, loaded) = r28_settled(&shown, 0, (105, 135));
    assert_eq!(drawn, 0..45);
    assert_eq!(loaded, Vec::from_iter(0..17));
}

// Ranks 0 to 42 and 44 to 54 are loaded, so the top rows have one loading tile.
#[test]
fn r28_loaded_neighbor_run_still_wins_the_top_rows() {
    let shown = [300..343, 0..1, 343..354, 500..685];
    let (drawn, loaded) = r28_settled(&shown, 43, (44, 55));
    assert_eq!(drawn, 0..45);
    assert_eq!(loaded.len(), 44, "{loaded:?}");
}

// The focus is file 40 and its loaded run is ranks 0 to 44, so the List must reveal it from the height it draws in.
#[gpui::test]
fn r28_resize_with_a_refused_switch_to_the_list_keeps_loaded_rows(cx: &mut TestAppContext) {
    let case = Case {
        from: "grid",
        thumb: "medium",
        close: &[0..45, 500..560, 45..100, 560..600],
        cursor: 40,
        scroll: Scroll::Top,
        held: 0..128,
    };
    for late in [false, true] {
        r27_resized(cx, &case, late, (1180., 1000.), &[]);
    }
}
