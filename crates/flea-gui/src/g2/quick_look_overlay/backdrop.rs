//! Quick Look's picture backdrop: theme, white, black or checker under a transparent picture.
use gpui::{div, fill, point, prelude::*, px, size, Bounds, Div, Hsla, Pixels};

/// The backdrops are fixed colours on purpose: they show a transparent picture the same way on every theme.
const BACKDROP_WHITE: u32 = 0xffffff;
const BACKDROP_BLACK: u32 = 0x000000;
/// The checker's cell edge in logical pixels, and its darker shade over the white.
const CHECKER_CELL: f32 = 10.;
const CHECKER_DARK: u32 = 0xbfbfbf;
/// Theme, white, black, checker.
const BACKDROPS: u8 = 4;

impl super::QuickLook {
    /// The picture's backdrop, 0 theme to 3 checker, test support for the backdrop cycle.
    #[doc(hidden)]
    pub fn backdrop(&self) -> u8 {
        self.backdrop
    }
}

/// The backdrop after `backdrop` in the cycle, back to the theme after the checker.
pub(super) fn next(backdrop: u8) -> u8 {
    (backdrop + 1) % BACKDROPS
}

/// `picture` with `backdrop` under its own rect, never the whole surface; 0 leaves it on the theme.
pub(super) fn under(picture: Div, backdrop: u8) -> Div {
    match backdrop {
        1 => picture.bg(gpui::rgb(BACKDROP_WHITE)),
        2 => picture.bg(gpui::rgb(BACKDROP_BLACK)),
        3 => picture.child(
            div()
                .absolute()
                .size_full()
                .debug_selector(|| "pv1-backdrop".into())
                .child(checker()),
        ),
        _ => picture,
    }
}

/// A checker under the picture, painted only where the content mask shows it so a zoomed picture stays cheap.
fn checker() -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        |bounds, _, window, _| {
            let shown = bounds.intersect(&window.content_mask().bounds);
            if shown.size.width <= px(0.) || shown.size.height <= px(0.) {
                return;
            }
            let light: Hsla = gpui::rgb(BACKDROP_WHITE).into();
            let dark: Hsla = gpui::rgb(CHECKER_DARK).into();
            window.paint_quad(fill(shown, light));
            for square in dark_cells(bounds, shown) {
                window.paint_quad(fill(square, dark));
            }
        },
    )
    .size_full()
}

/// The dark cells of a checker laid on `bounds`' grid, clipped to `shown`; empty when `shown` is.
fn dark_cells(bounds: Bounds<Pixels>, shown: Bounds<Pixels>) -> Vec<Bounds<Pixels>> {
    let mut cells = Vec::new();
    if shown.size.width <= px(0.) || shown.size.height <= px(0.) {
        return cells;
    }
    let cell = px(CHECKER_CELL);
    let first_col = ((shown.origin.x - bounds.origin.x) / cell).floor() as i64;
    let first_row = ((shown.origin.y - bounds.origin.y) / cell).floor() as i64;
    let cols = (shown.size.width / cell).ceil() as i64 + 1;
    let rows = (shown.size.height / cell).ceil() as i64 + 1;
    for row in first_row..first_row + rows {
        for col in first_col..first_col + cols {
            if (row + col) % 2 == 0 {
                continue;
            }
            let origin = bounds.origin + point(cell * col as f32, cell * row as f32);
            let square = Bounds::new(origin, size(cell, cell)).intersect(&shown);
            if square.size.width > px(0.) && square.size.height > px(0.) {
                cells.push(square);
            }
        }
    }
    cells
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    #[test]
    fn a_zoomed_checker_paints_only_the_shown_window_on_the_picture_grid() {
        // A picture zoomed to 1000x1000 starting off screen, of which a 35x22 window shows.
        let picture = rect(-400., -300., 1000., 1000.);
        let shown = rect(5., 5., 35., 22.);
        let cells = dark_cells(picture, shown);
        assert!(!cells.is_empty());
        for cell in &cells {
            assert_eq!(
                cell.intersect(&shown),
                *cell,
                "{cell:?} stays inside the shown window"
            );
        }
        // The window starts at x 5, y 5: grid column 40 and row 30 of the picture, a light cell, so the first dark one is trimmed at x 10.
        assert!(
            cells.contains(&rect(10., 5., 10., 5.)),
            "a cell keeps the picture's grid and is trimmed at the edge"
        );
        assert!(
            !cells
                .iter()
                .any(|c| c.origin.x < px(10.) && c.origin.y < px(10.)),
            "the light corner cell stays light"
        );
        let area: f32 = cells
            .iter()
            .map(|c| f32::from(c.size.width) * f32::from(c.size.height))
            .sum();
        assert!(
            (area - 35. * 22. / 2.).abs() <= 50.,
            "about half the window is dark: {area}"
        );
    }

    #[test]
    fn an_empty_window_paints_no_cells() {
        assert!(dark_cells(rect(0., 0., 100., 100.), rect(10., 10., 0., 20.)).is_empty());
    }
}
