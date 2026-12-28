//! Where the search strip puts its parts, and which of them gives way first in a narrow pane.
use super::{CARET_GAP, CARET_W, GAP, MARK, MIN_QUERY, PAD_X};

// The scope shows at least about three of its characters.
const MIN_SCOPE: f32 = 24.;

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

impl Boxes {
    pub(super) fn scaled(self, by: f32) -> Self {
        Self {
            mark_x: self.mark_x * by,
            query_x: self.query_x * by,
            query_w: self.query_w * by,
            caret_x: self.caret_x * by,
            scope_x: self.scope_x * by,
            scope_w: self.scope_w * by,
            note_x: self.note_x * by,
            note_w: self.note_w * by,
            way_x: self.way_x * by,
            way_w: self.way_w * by,
        }
    }
}

/// SearchStrip.qml's anchors: the scope gives way first, then the count's words, then a long query, and the way out last.
pub fn layout(width: f32, query_w: f32, scope_w: f32, note_w: f32, way_w: f32) -> Boxes {
    let mark_x = PAD_X;
    let query_x = mark_x + MARK + GAP;
    let caret = CARET_GAP + CARET_W;
    let way_w = way_w.min((width - PAD_X - GAP - query_x - MIN_QUERY - caret).max(0.));
    let way_x = width - PAD_X - way_w;
    let room = room(width, way_w);
    let query_w = query_w.min((room - note_w).max(MIN_QUERY.min(room)));
    let note_w = note_w.min(room - query_w);
    // The scope brings its own gap, and a stub of it says nothing, so without room both go.
    let left = room - query_w - note_w - GAP;
    let scope_w = if left < scope_w.min(MIN_SCOPE) {
        0.
    } else {
        scope_w.min(left)
    };
    let caret_x = query_x + query_w + CARET_GAP;
    let scope_x = caret_x + CARET_W + GAP;
    let note_x = if scope_w > 0. {
        scope_x + scope_w + GAP
    } else {
        scope_x
    };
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

/// What the query and the count share once the mark, the caret, the gaps and the way out have theirs.
pub(super) fn room(width: f32, way_w: f32) -> f32 {
    let taken = 2. * PAD_X + MARK + CARET_GAP + CARET_W + 3. * GAP + way_w;
    (width - taken).max(0.)
}

/// How much of the count a strip draws: its words only beside a whole query, else its number, and nothing before a cut one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Count {
    Words,
    Number,
    Absent,
}

pub(super) fn count(room: f32, query_w: f32, words_w: f32, number_w: f32) -> Count {
    if query_w + words_w <= room {
        Count::Words
    } else if query_w.min(MIN_QUERY) + number_w <= room {
        Count::Number
    } else {
        Count::Absent
    }
}
