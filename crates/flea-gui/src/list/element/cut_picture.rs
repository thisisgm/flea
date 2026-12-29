//! A cut row's thumbnail: the shared picture painted at the cut opacity, with no dimmed copy of its pixels.
use crate::{
    grid::element::{pictures::paint_in_slot, Thumbnail},
    list::CUT_DIM,
};
use gpui::{
    canvas, div, AnyElement, App, AvailableSpace, Bounds, IntoElement, ParentElement, Pixels,
    Styled, Window,
};
use std::sync::Arc;

pub(super) fn dimmed(
    picture: Arc<Thumbnail>,
    slot: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let mut element = div()
        .w(slot.size.width)
        .h(slot.size.height)
        .opacity(CUT_DIM)
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| paint_in_slot(&picture, bounds, window),
            )
            .size_full(),
        )
        .into_any_element();
    element.prepaint_as_root(
        slot.origin,
        slot.size.map(AvailableSpace::Definite),
        window,
        cx,
    );
    element
}
