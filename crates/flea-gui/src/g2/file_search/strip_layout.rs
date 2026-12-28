//! Where the search strip puts its parts, and which of them gives way first in a narrow pane.
use super::{CARET_GAP, CARET_W, GAP, MARK, MIN_QUERY, PAD_X};

/// Where each part starts, left to right, with the scope's room after the count and the way out are placed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Boxes {
    pub mark_x: f32,
    pub query_x: f32,
    pub query_w: f32,
    pub caret_x: f32,
    pub scope_x: f32,
    pub scope_w: f32,
    pub note_x: f32,
    pub note_w: f32,
    pub way_x: f32,
    pub way_w: f32,
}

/// SearchStrip.qml's anchors: the scope gives way first, then a long query, then the count, and the way out last.
pub fn layout(width: f32, query_w: f32, scope_w: f32, note_w: f32, way_w: f32) -> Boxes {
    let mark_x = PAD_X;
    let query_x = mark_x + MARK + GAP;
    let caret = CARET_GAP + CARET_W;
    let way_w = way_w.min((width - PAD_X - GAP - query_x - MIN_QUERY - caret).max(0.));
    let way_x = width - PAD_X - way_w;
    let room = room(width, way_w);
    let query_w = query_w.min((room - note_w).max(MIN_QUERY.min(room)));
    let note_w = note_w.min(room - query_w);
    let scope_w = scope_w.min(room - query_w - note_w);
    let caret_x = query_x + query_w + CARET_GAP;
    let scope_x = caret_x + CARET_W + GAP;
    let note_x = scope_x + scope_w + GAP;
    Boxes {
        mark_x,
        query_x,
        query_w,
        caret_x,
        scope_x,
        scope_w,
        note_x,
        note_w,
        way_x,
        way_w,
    }
}

/// What the query, the scope and the count share once the mark, the caret, the gaps and the way out have theirs.
pub(super) fn room(width: f32, way_w: f32) -> f32 {
    let taken = 2. * PAD_X + MARK + CARET_GAP + CARET_W + 4. * GAP + way_w;
    (width - taken).max(0.)
}
