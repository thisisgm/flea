//! GridTile's solid tag dots, below the full caption box and inside the tile's own plate.
use super::Drawn;
use crate::grid::layout::Layout;
use flea::{
    protocol::RowFacts,
    ui_logic_rail_places::tags::{dots_that_fit, dots_width, tile_mark_top, DOT_SIZE},
};
use gpui::{point, px, App, Pixels, Point, Window};

pub(super) fn paint(
    row: Option<&RowFacts>,
    (layout, drawn): (&Layout, &Drawn),
    origin: Point<Pixels>,
    window: &mut Window,
    cx: &App,
) {
    // A drop target's verb takes the line under its name, so its dots stand aside until the drag leaves.
    let Some(tags) = row
        .filter(|_| drawn.drop.is_none())
        .and_then(|row| row.tags.as_deref())
    else {
        return;
    };
    let width = dots_width(dots_that_fit(tags.len(), drawn.caption.width));
    let foot = drawn.caption.bottom();
    let room = layout.frame(drawn.cell).bottom() - foot;
    let theme = cx
        .try_global::<crate::palette::Theme>()
        .copied()
        .unwrap_or_default();
    crate::row::tags::paint(
        tags,
        point(
            origin.x + px(drawn.caption.x + (drawn.caption.width - width) / 2.),
            origin.y + px(foot + tile_mark_top(room, DOT_SIZE)),
        ),
        drawn.caption.width,
        &theme.tag_listing_inks,
        theme.foreground,
        window,
    );
}
