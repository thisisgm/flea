//! A folder's first tag grows its tiles under a view nobody moved, so the rows on screen stay where they are.
use super::{Glide, GridView, Shown};

impl GridView {
    /// The room every tile keeps for its tag mark: the first drawn row and its offset stay put, a running glide keeps the motion it has left, and no cursor is revealed.
    pub fn set_tag_mark(&mut self, shown: Shown, tag_mark: f32) {
        let before = self.layout(shown);
        let (drawn, end) = (self.drawn_scroll(), self.scroll);
        self.tag_mark = tag_mark;
        let after = self.layout(shown);
        if after.cell_height == before.cell_height {
            return;
        }
        // The offset into the row comes first: two sums far down a large folder would round a pixel away.
        let row = before.drawn(drawn).start / before.columns;
        let at = after.clamp(after.row_top(row) + (drawn - before.row_top(row)));
        // The end moves with the drawn row, so no row between them adds motion; a glide to the top still ends there.
        let left = end - drawn;
        let to = if end == 0. {
            0.
        } else {
            after.clamp(at + left)
        };
        self.scroll = to;
        self.glide = self.glide.filter(|glide| glide.to == end).map(|glide| {
            // An end held at a limit shares its change with the start, so the curve still passes through here now.
            let share = if left == 0. { 1. } else { (to - at) / left };
            Glide {
                from: at - (drawn - glide.from) * share,
                to,
                at,
                ..glide
            }
        });
    }
}

#[cfg(test)]
#[path = "tag_room_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "tag_room_edge_tests.rs"]
mod edge_tests;
