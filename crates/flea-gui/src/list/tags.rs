//! The folder-wide tag slot after the name, or after Mode while Mode sits beside it, shared by every row in a tagged listing.
use super::{
    columns::{Cell, Column, Layout},
    pane::Held,
    ListState, Metrics,
};
use crate::palette::Theme;
use flea::ui_logic_rail_places::tags::{ROW_SLOT, SWATCH_SIZE};
use gpui::{point, px, Bounds, Pixels, Window};

pub(super) fn reserve(mut layout: Layout, shown: bool, gap: f32) -> Layout {
    if shown {
        layout.reserve(ROW_SLOT + gap);
    }
    layout
}

fn slot(layout: &Layout, metrics: &Metrics, row_width: f32) -> Cell {
    let mode = layout.cell(Column::Mode).filter(|_| layout.mode_leads());
    let left = mode.unwrap_or(layout.name).right() + metrics.gap;
    let right = Column::ALL
        .into_iter()
        .filter(|column| *column != Column::Mode)
        .filter_map(|column| layout.cell(column))
        .map(|cell| cell.x - metrics.gap)
        .fold(row_width - metrics.pad, f32::min);
    Cell {
        x: left,
        width: (right - left).clamp(0., ROW_SLOT),
    }
}

pub(super) fn paint(
    state: &ListState,
    held: &Held,
    bounds: Bounds<Pixels>,
    theme: &Theme,
    window: &mut Window,
) {
    if !state.view.tags_shown {
        return;
    }
    let drawn = &state.drawn;
    let metrics = &drawn.metrics;
    let slot = slot(
        &drawn.layout,
        metrics,
        f32::from(bounds.size.width) - metrics.lane,
    );
    let scroll_y = f32::from(window.pixel_snap(px(drawn.scroll_y)));
    for shown in &state.visible {
        let Some(tags) = held.row(shown.index).and_then(|row| row.tags.as_deref()) else {
            continue;
        };
        let top = bounds.origin.y + px(shown.view as f32 * metrics.row - scroll_y);
        crate::row::tags::paint(
            tags,
            point(
                bounds.origin.x + px(slot.x),
                top + px((metrics.row - SWATCH_SIZE) / 2.),
            ),
            slot.width,
            &theme.tag_listing_inks,
            theme.foreground,
            window,
        );
    }
}
