//! The picture-local matte and passive mode indicator.
use super::{Backdrop, ResolvedBackdrop};
use crate::g2::quick_look_overlay::{card::text, look::Look};
use gpui::{
    div, fill, point, prelude::*, px, quad, size, Bounds, ContentMask, Corners, Div, Edges, Hsla,
    Pixels, Window,
};

impl Backdrop {
    fn colors(&self, look: &Look) -> (Hsla, Option<Hsla>) {
        use ResolvedBackdrop::*;
        match (self.resolved, self.mattes) {
            (Light, Some(mattes)) => (mattes.light, None),
            (Dark, Some(mattes)) => (mattes.dark, None),
            (Checker, Some(mattes)) => (mattes.checker_hi, Some(mattes.checker_lo)),
            _ => (look.background, None),
        }
    }
}

pub(in super::super) fn under(
    picture: Div,
    backdrop: &Backdrop,
    zoom: f64,
    (w, h): (f32, f32),
    look: &Look,
) -> Div {
    use ResolvedBackdrop::*;
    if backdrop.resolved == Theme {
        return picture;
    }
    let (color, other) = backdrop.colors(look);
    let (radius, border_width) = if zoom <= 1. {
        (look.corner.min(px(6.)).min(px(w.min(h) * 0.08)), px(1.))
    } else {
        (px(0.), px(0.))
    };
    let border = super::matte::hairline(backdrop.resolved, look.hair());
    picture.child(
        div()
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .debug_selector(|| "pv1-backdrop".into())
            .child(matte(color, other, radius, border_width, border, px(10.))),
    )
}

fn matte(
    color: Hsla,
    other: Option<Hsla>,
    radius: Pixels,
    border_width: Pixels,
    border: Hsla,
    cell: Pixels,
) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let shown = bounds.intersect(&window.content_mask().bounds);
            if shown.size.width <= px(0.) || shown.size.height <= px(0.) {
                return;
            }
            let mut base = fill(bounds, color);
            base.corner_radii = Corners::all(radius);
            window.paint_quad(base);
            if let Some(other) = other {
                dark_cells(bounds, shown, cell, |tile| {
                    paint_tile(window, bounds, tile, radius, other);
                });
            }
            if border_width > px(0.) {
                window.paint_quad(quad(
                    bounds,
                    Corners::all(radius),
                    color.opacity(0.),
                    Edges::all(border_width),
                    border,
                    gpui::BorderStyle::Solid,
                ));
            }
        },
    )
    .size_full()
}

fn paint_tile(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    tile: Bounds<Pixels>,
    radius: Pixels,
    color: Hsla,
) {
    let crosses_corner = radius > px(0.)
        && (tile.left() < bounds.left() + radius || tile.right() > bounds.right() - radius)
        && (tile.top() < bounds.top() + radius || tile.bottom() > bounds.bottom() - radius);
    if crosses_corner {
        // Mask the rounded picture quad to the tile so partial cells retain the picture's radius.
        window.with_content_mask(Some(ContentMask { bounds: tile }), |window| {
            let mut quad = fill(bounds, color);
            quad.corner_radii = Corners::all(radius);
            window.paint_quad(quad);
        });
    } else {
        window.paint_quad(fill(tile, color));
    }
}

pub(super) fn dark_cells(
    bounds: Bounds<Pixels>,
    shown: Bounds<Pixels>,
    cell: Pixels,
    mut paint: impl FnMut(Bounds<Pixels>),
) {
    if shown.size.width <= px(0.) || shown.size.height <= px(0.) {
        return;
    }
    let first_col = ((shown.left() - bounds.left()) / cell).floor() as i32;
    let first_row = ((shown.top() - bounds.top()) / cell).floor() as i32;
    let end_col = ((shown.right() - bounds.left()) / cell).ceil() as i32;
    let end_row = ((shown.bottom() - bounds.top()) / cell).ceil() as i32;
    for row in first_row..end_row {
        for col in first_col..end_col {
            if (row + col) % 2 != 0 {
                let origin = bounds.origin + point(cell * col as f32, cell * row as f32);
                paint(Bounds::new(origin, size(cell, cell)).intersect(&shown));
            }
        }
    }
}

pub(super) fn pill(
    backdrop: &Backdrop,
    bottom: f32,
    look: &Look,
    caption: f32,
    label: &str,
) -> Div {
    let (color, other) = backdrop.colors(look);
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom(px(bottom + 12.))
        .flex()
        .justify_center()
        .child(
            div()
                .debug_selector(|| "pv1-backdrop-pill".into())
                .h(px(24.))
                .px(px(10.))
                .rounded_full()
                .bg(look.surface.opacity(0.92))
                .border_1()
                .border_color(look.hair())
                .flex()
                .items_center()
                .gap(px(6.))
                .child(div().size(px(10.)).child(matte(
                    color,
                    other,
                    px(5.),
                    px(1.),
                    look.hair(),
                    px(5.),
                )))
                .child(text(label, caption, look.foreground)),
        )
}

#[cfg(test)]
mod tests {
    use super::dark_cells;
    use gpui::{point, px, size, Bounds, Pixels};

    #[test]
    fn backdrop_checker_clips_to_viewport_and_keeps_the_panned_picture_grid() {
        let rect = |x, y, w, h| Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
        let bounds = rect(-401.5, -301.25, 730. * 1.37, 600. * 1.37);
        let shown = rect(5., 5., 35., 22.);
        let mut cells: Vec<Bounds<Pixels>> = Vec::new();
        dark_cells(bounds, shown, px(10.), |cell| cells.push(cell));
        assert!(cells.iter().all(|cell| cell.intersect(&shown) == *cell));
        assert!(cells.contains(&rect(8.5, 5., 10., 3.75)));
        assert!(cells.contains(&rect(5., 8.75, 3.5, 10.)));
        assert_eq!(cells.len(), 7);
        dark_cells(bounds, rect(0., 0., 0., 5.), px(10.), |_| {
            panic!("empty clip")
        });
    }
}
