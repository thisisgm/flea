use super::view::ListingView;
use crate::{grid::Shown, list::pane::Held};
use flea::ui_logic_listing_filter as filter;
use std::ops::Range;

impl ListingView {
    pub(crate) fn visible_cursor_offset(&self) -> Option<f32> {
        let at = filter::view_of(self.shown(), self.listing().cursor())?;
        let held = self.listing().held();
        if at >= filter::shown_total(self.shown(), held.total) {
            return None;
        }
        let (top, height, viewport) = if self.view_mode() == "grid" {
            let layout = self.grid_view().layout(Shown::All(held.total));
            (
                layout.row_top(at / layout.columns),
                layout.cell_height,
                layout.height,
            )
        } else {
            let state = self.drawn();
            let row = state.file_metrics().row;
            (
                at as f32 * row,
                row,
                f32::from(state.drawn.bounds.size.height),
            )
        };
        let offset = top - self.scroll_y();
        (viewport > 0. && offset < viewport && offset + height > 0.).then_some(offset)
    }

    pub(crate) fn refreshed_viewport(
        &self,
        held: &Held,
        shown: Option<&[usize]>,
        cursor: usize,
        offset: Option<f32>,
        reveal: bool,
        tagged: bool,
    ) -> (f32, Range<usize>) {
        let total = filter::shown_total(shown, held.total);
        let at = filter::view_of(shown, cursor).unwrap_or(0);
        let current = self.scroll_y();
        if self.view_mode() == "grid" {
            let mut grid = self.grid_view();
            grid.tag_mark = if tagged {
                flea::ui_logic_rail_places::tags::DOT_SIZE
            } else {
                0.
            };
            let layout = grid.layout(Shown::All(total));
            let scroll = if reveal {
                layout.reveal(current, at)
            } else {
                layout.clamp(offset.map_or(current, |y| layout.row_top(at / layout.columns) - y))
            };
            return (scroll, layout.drawn(scroll));
        }
        let state = self.drawn();
        let row = state.file_metrics().row;
        let height = f32::from(state.drawn.bounds.size.height);
        let top = at as f32 * row;
        let scroll = if reveal && top < current {
            top
        } else if reveal && height > 0. {
            current.max(top + row - height)
        } else {
            offset.map_or(current, |y| top - y)
        };
        let scroll = scroll.clamp(0., (total as f32 * row - height).max(0.));
        let start = (scroll / row).floor() as usize;
        let end = ((scroll + height) / row).ceil() as usize;
        (scroll, start.min(total)..end.min(total))
    }

    pub(crate) fn land_refresh_scroll(&mut self, scroll: f32, tagged: bool) {
        if tagged {
            self.surface.tagged = Some(self.listing().held().listing);
        }
        self.settle_tags();
        self.set_scroll_y(scroll);
    }
}
