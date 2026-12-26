//! Match-run accent washes painted behind visible list row names.
use crate::{
    list::{self, columns::Layout, Metrics, Palette, RowState, MATCH_WASH},
    row::cache::Prepared,
};
use flea::protocol::RowFacts;
use gpui::{fill, point, Bounds, Hsla, Pixels, Window};

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_match_washes(
    prepared: &Prepared,
    facts: Option<&RowFacts>,
    state: RowState,
    origin: (Pixels, Pixels, f32),
    layout: &Layout,
    metrics: &Metrics,
    palette: &Palette,
    selected_matched: Hsla,
    window: &mut Window,
) {
    let (left, top, row) = origin;
    let line = prepared.name.line();
    let step = facts.map_or(0., |row| list::outline::indent(row, metrics));
    let x = left + gpui::px(layout.name.x + step);
    let limit = left + gpui::px(layout.name.x + layout.name.width);
    let height = line.ascent + line.descent;
    let y = top + (gpui::px(row) - height) / 2.;
    for &(run_start, run_end) in &prepared.washes {
        let from = (x + run_start).min(limit);
        let to = (x + run_end).min(limit);
        window.paint_quad(fill(
            Bounds::from_corners(point(from, y), point(to, y + height)),
            if state.selected {
                selected_matched
            } else {
                palette.accent.opacity(MATCH_WASH)
            },
        ));
    }
}
