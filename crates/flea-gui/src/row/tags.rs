//! Solid tag dots shared by listing, column and grid painters, with no text fallback.
use flea::ui_logic_rail_places::tags::{dots_that_fit, index_of, DOT_GAP, DOT_SIZE};
use gpui::{fill, point, px, size, Bounds, Hsla, Pixels, Point, Window};

/// The name a test recorder files each painted dot under.
#[cfg(test)]
pub const SWATCH_MARK: &str = "flea-tag:swatch";

/// Draw only whole dots in the available room, with no counter or per-frame allocation.
pub fn paint(
    names: &[String],
    at: Point<Pixels>,
    room: f32,
    inks: &[Hsla; 7],
    foreground: Hsla,
    window: &mut Window,
) -> usize {
    let count = dots_that_fit(names.len(), room);
    for (slot, name) in names.iter().take(count).enumerate() {
        let mut ink = index_of(name).map_or(foreground, |at| inks[at]);
        ink.a = 1.;
        let dot = Bounds::new(
            point(at.x + px(slot as f32 * (DOT_SIZE + DOT_GAP)), at.y),
            size(px(DOT_SIZE), px(DOT_SIZE)),
        );
        #[cfg(test)]
        crate::bfx_cols_tests::record_mark(SWATCH_MARK, dot);
        window.paint_quad(fill(dot, ink).corner_radii(px(DOT_SIZE / 2.)));
    }
    count
}
