use super::view::ListingView;
use crate::grid::Shown;
#[cfg(test)]
use crate::list::pane::Held;
use flea::ui_logic_listing_filter as filter;
use std::ops::Range;

impl ListingView {
    pub(crate) fn drawn_cursor_rank(&self) -> Option<usize> {
        let cursor = self.listing().cursor();
        if let Some((row, rank)) = self.cursor_rank.get()
            && row == cursor
        {
            return rank;
        }
        let rank = cursor_rank(self.shown(), cursor);
        self.cursor_rank.set(Some((cursor, rank)));
        rank
    }

    pub(crate) fn visible_cursor_offset(&self) -> Option<f32> {
        let at = self.drawn_cursor_rank()?;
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

    #[cfg(test)]
    pub(crate) fn refreshed_viewport(
        &self,
        held: &Held,
        shown: Option<&[usize]>,
        cursor: usize,
        offset: Option<f32>,
        reveal: bool,
        tagged: bool,
    ) -> (f32, Range<usize>) {
        self.viewport_at(
            filter::shown_total(shown, held.total),
            filter::view_of(shown, cursor).unwrap_or(0),
            offset,
            reveal,
            tagged,
        )
    }

    pub(crate) fn viewport_at(
        &self,
        total: usize,
        at: usize,
        offset: Option<f32>,
        reveal: bool,
        tagged: bool,
    ) -> (f32, Range<usize>) {
        self.viewport_layout(total, tagged)
            .drawn(self.scroll_y(), at, offset, reveal)
    }

    pub(crate) fn viewport_layout(&self, total: usize, tagged: bool) -> ViewportLayout {
        if self.view_mode() == "grid" {
            let mut grid = self.grid_view();
            grid.tag_mark = if tagged {
                flea::ui_logic_rail_places::tags::DOT_SIZE
            } else {
                0.
            };
            ViewportLayout::Grid(grid.layout(Shown::All(total)))
        } else {
            let state = self.drawn();
            ViewportLayout::List {
                row: state.file_metrics().row,
                height: f32::from(state.drawn.bounds.size.height),
                total,
            }
        }
    }

    pub(crate) fn land_refresh_scroll(&mut self, scroll: f32, tagged: bool) {
        if tagged {
            self.surface.tagged = Some(self.listing().held().listing);
        }
        self.settle_tags();
        self.set_scroll(scroll);
        self.surface.reveal_after_layout = None;
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum ViewportLayout {
    List { row: f32, height: f32, total: usize },
    Grid(crate::grid::layout::Layout),
}

impl ViewportLayout {
    pub(crate) fn drawn(
        self,
        current: f32,
        at: usize,
        offset: Option<f32>,
        reveal: bool,
    ) -> (f32, Range<usize>) {
        let (row, height, total) = match self {
            Self::Grid(layout) => {
                let scroll = if reveal {
                    layout.reveal(current, at)
                } else {
                    layout
                        .clamp(offset.map_or(current, |y| layout.row_top(at / layout.columns) - y))
                };
                return (scroll, layout.drawn(scroll));
            }
            Self::List { row, height, total } => (row, height, total),
        };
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
}

#[cfg(test)]
thread_local! {
    pub(crate) static CURSOR_SCAN_STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn cursor_rank(shown: Option<&[usize]>, cursor: usize) -> Option<usize> {
    let rank = filter::view_of(shown, cursor);
    #[cfg(test)]
    if let Some(rows) = shown
        && rows.binary_search(&cursor).is_err()
    {
        CURSOR_SCAN_STEPS.with(|steps| steps.set(steps.get() + rank.map_or(rows.len(), |i| i + 1)));
    }
    rank
}
