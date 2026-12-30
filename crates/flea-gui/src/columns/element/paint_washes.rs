//! Unmirrored match highlight washes for Columns view rows.
use super::Palette;
use crate::g2::file_search::run::RUN_WASH;
use gpui::{fill, point, size, Bounds, LineLayout, Pixels, Window};

pub(super) fn paint_name_washes(
    washes: &[(Pixels, Pixels)],
    line: &LineLayout,
    x: Pixels,
    y: Pixels,
    selected: bool,
    palette: &Palette,
    window: &mut Window,
) {
    let height = line.ascent + line.descent;
    let tint = if selected {
        palette.selection.matched
    } else {
        palette.accent.opacity(RUN_WASH)
    };
    window.with_unmirrored(
        Bounds::new(point(x, y), size(line.width, height)),
        |window| {
            for &(from, to) in washes {
                window.paint_quad(fill(
                    Bounds::new(point(x + from, y), size(to - from, height)),
                    tint,
                ));
            }
        },
    );
}
