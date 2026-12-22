//! GPUI keeps an element's opacity to itself, so a test reads it off a quad painted where the picture went.
use gpui::{fill, px, Bounds, Pixels, Window};
use std::cell::Cell;

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
}
// No control rounds a corner this little, so only the probe's quads carry it.
const CORNER: f32 = 0.8125;

pub(crate) fn watch(on: bool) {
    ON.set(on);
}

pub(super) fn mark(bounds: Bounds<Pixels>, window: &mut Window) {
    if ON.get() {
        let mut ink = window.text_style().color;
        ink.a = 1.;
        window.paint_quad(fill(bounds, ink).corner_radii(px(CORNER)));
    }
}

/// The opacity each slotted picture of the last frame was painted at.
pub(crate) fn painted(window: &Window) -> Vec<f32> {
    let corner = px(CORNER).scale(window.scale_factor());
    window
        .painted_quads()
        .iter()
        .filter(|quad| quad.corner_radii.top_left == corner)
        .filter_map(|quad| quad.background.as_solid())
        .map(|ink| ink.a)
        .collect()
}
