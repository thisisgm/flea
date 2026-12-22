//! A folder target takes the same accent rung and leading edge as the List target.
use super::Ink;
use gpui::{fill, px, size, Bounds, Pixels, Window};

/// The drop a drag would make on a folder tile, DragOps.label's three words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropKind {
    Move,
    Copy,
    Link,
}

pub(super) fn paint(bounds: Bounds<Pixels>, ink: &Ink, selected: bool, window: &mut Window) {
    if !selected {
        window.paint_quad(fill(bounds, ink.accent.opacity(crate::list::CURSOR_WASH)));
    }
    window.paint_quad(fill(
        Bounds::new(bounds.origin, size(px(2.), bounds.size.height)),
        ink.accent_frame,
    ));
}
