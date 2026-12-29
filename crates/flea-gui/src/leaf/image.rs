//! GPUI's `paint_image` has no opacity parameter. Fade just the canvas that paints
//! the image, keeping labels and controls out of the layer and reusing the atlas.
use gpui::{canvas, div, App, Bounds, Div, ParentElement, Pixels, Styled, Window};

pub(crate) fn image_layer(
    opacity: f32,
    paint: impl 'static + FnOnce(Bounds<Pixels>, &mut Window, &mut App),
) -> Div {
    div().opacity(opacity).child(
        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| paint(bounds, window, cx),
        )
        .size_full(),
    )
}
