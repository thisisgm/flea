//! Match-run accent washes painted behind visible list row names.
use crate::{
    list::{self, columns::Layout, Metrics, Palette, RowState, MATCH_WASH},
    row::cache::Prepared,
};
use flea::protocol::RowFacts;
use gpui::{fill, point, size, Bounds, ContentMask, Hsla, Pixels, Window};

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
    let slot_width = gpui::px((layout.name.width - step).max(0.));
    let height = line.ascent + line.descent;
    let y = top + (gpui::px(row) - height) / 2.;
    let clip = Bounds::new(point(x, y), size(slot_width, height));
    let line_bounds = Bounds::new(point(x, y), size(line.width, height));
    let tint = if state.selected {
        selected_matched
    } else {
        palette.accent.opacity(MATCH_WASH)
    };
    window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
        window.with_unmirrored(line_bounds, |window| {
            for &(run_start, run_end) in &prepared.washes {
                if run_end > run_start {
                    window.paint_quad(fill(
                        Bounds::from_corners(
                            point(x + run_start, y),
                            point(x + run_end, y + height),
                        ),
                        tint,
                    ));
                }
            }
        });
    });
}
