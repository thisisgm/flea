//! A folder target takes the same accent rung and leading edge as the List target.
use super::Ink;
use gpui::{fill, px, size, Bounds, Pixels, SharedString, Window};
use std::rc::Rc;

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

/// Per-frame facts other owners set: the query whose run the captions mark, the drop target and the row being renamed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overlay {
    pub query: SharedString,
    pub jump_matches: Option<Rc<[usize]>>,
    pub drop: Option<(usize, DropKind)>,
    pub renaming: Option<usize>,
    /// Rows named by path (the chooser's Recent) caption with their last segment only.
    pub leaf: bool,
    pub focus_blocked: bool,
}
