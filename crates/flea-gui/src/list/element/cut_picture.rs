//! A cut row's thumbnail: the shared picture painted at the cut opacity, with no dimmed copy of its pixels.
use crate::{
    grid::element::{pictures::paint_in_slot, Thumbnail},
    leaf::image_layer,
    list::CUT_DIM,
};
use gpui::{AnyElement, App, AvailableSpace, Bounds, IntoElement, Pixels, Styled, Window};
use std::sync::Arc;

pub(super) fn dimmed(
    picture: Arc<Thumbnail>,
    slot: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let mut element = image_layer(CUT_DIM, move |bounds, window, _| {
        paint_in_slot(&picture, bounds, window)
    })
    .w(slot.size.width)
    .h(slot.size.height)
    .into_any_element();
    element.prepaint_as_root(
        slot.origin,
        slot.size.map(AvailableSpace::Definite),
        window,
        cx,
    );
    element
}
