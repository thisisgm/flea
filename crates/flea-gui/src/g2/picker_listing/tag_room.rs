//! The chooser's tag latch, settled before a frame or a cursor reveal measures the tiles it grows.
use super::view::ListingView;
use flea::ui_logic_rail_places::tags::DOT_SIZE;

impl ListingView {
    /// Latches the listing on its first tagged row; only a tagged listing grows its tiles, by the room their dots need.
    pub(super) fn settle_tags(&mut self) {
        let held = self.listing().held();
        let latched = self.surface.tagged == Some(held.listing);
        let tagged = latched || held.rows.iter().any(|row| row.tags.is_some());
        if tagged {
            self.surface.tagged = Some(held.listing);
        }
        let tag_mark = if tagged { DOT_SIZE } else { 0. };
        if self.surface.mode == "grid" && self.surface.grid.tag_mark != tag_mark {
            self.with_grid(|grid, shown, _| grid.set_tag_mark(shown, tag_mark));
        }
    }
}

#[cfg(test)]
#[path = "tag_room_tests.rs"]
mod tests;
