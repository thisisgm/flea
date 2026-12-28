//! The grid's placement in one pass: tile rows, the scroll extent, tile boxes, and the Contain reveal with its last-row gap.
use super::geometry::{
    cell_height_for, cell_width_for, centred_x, columns_for, grid_pad_y, loading_order, Density,
    Metrics, Rect, ThumbSize, GLYPH_CAP,
};
use super::{GridView, Shown};
use crate::list::Reveal;
use flea::ui_logic_rail_places::tags::tile_mark_reserve;
use std::ops::Range;

#[test]
fn large_text_keeps_the_fourth_home_caption_above_the_footer() {
    let metrics = Metrics {
        gap: 13.,
        pad_x: 20.,
        min_cell: 208.,
        caption_line: 17. * 15. / 11.,
        ..Metrics::board()
    };
    let grid = Layout::new(
        metrics,
        (708., 614.),
        ThumbSize::MEDIUM,
        Density::Compact,
        13,
        (0., 0.),
    );
    assert_eq!(grid.columns, 3);
    for (view, scroll) in [(11, 0.), (12, grid.reveal(0., 12))] {
        let label = grid.caption(grid.cell(scroll, view), false, 2);
        assert!(label.y >= 0. && label.y + label.height <= grid.height);
    }
}

impl GridView {
    pub fn layout(&self, shown: Shown) -> Layout {
        self.layout_in(self.size, shown.total())
    }
    /// The same tiles in the box a frame gives them.
    pub(super) fn layout_in(&self, size: (f32, f32), total: usize) -> Layout {
        Layout::new(
            self.metrics,
            size,
            self.thumb,
            self.density,
            total,
            (self.rename_extra, self.tag_mark),
        )
    }
}

/// One grid's geometry at one size; scroll is the content y at the view top, content y 0 being the top of the top margin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub metrics: Metrics,
    pub width: f32,
    pub height: f32,
    pub thumb: f32,
    pub pad_y: f32,
    pub columns: usize,
    pub cell_width: f32,
    pub cell_height: f32,
    pub total: usize,
}

impl Layout {
    /// GridArea.qml's columns, cellWidth and cellHeightPx: the scroll lane is one row pad, and a rename or a tagged folder's mark grows every cell alike.
    pub fn new(
        metrics: Metrics,
        size: (f32, f32),
        thumb: ThumbSize,
        density: Density,
        total: usize,
        (rename_extra, tag_mark): (f32, f32),
    ) -> Self {
        let (width, height) = size;
        let pad_y = grid_pad_y(metrics.pad_x, density);
        let marks = if tag_mark > 0. {
            tile_mark_reserve(pad_y - metrics.hairline, metrics.caption_line, tag_mark)
        } else {
            0.
        };
        let thumb = thumb.pixels();
        let columns = columns_for(
            width,
            metrics.min_cell,
            thumb,
            metrics.pad_x,
            metrics.gap,
            metrics.pad_x,
        );
        Self {
            metrics,
            width,
            height,
            thumb,
            pad_y,
            columns,
            cell_width: cell_width_for(width, columns, metrics.gap, metrics.pad_x),
            cell_height: cell_height_for(
                thumb,
                metrics.gap,
                metrics.caption_height().ceil(),
                pad_y,
            ) + rename_extra.max(0.)
                + marks,
            total,
        }
    }

    /// Tile rows the shown items fill, the partial last row counted whole.
    pub fn rows(&self) -> usize {
        self.total.div_ceil(self.columns)
    }
    /// GridArea.qml tileRows: never under one, so an empty grid still has a row to measure.
    pub fn tile_rows(&self) -> usize {
        self.rows().max(1)
    }
    /// GridArea.qml visibleTileRows: the rows a view height straddles at most.
    pub fn visible_rows(&self) -> usize {
        ((self.height / self.cell_height).ceil() as usize).max(1)
    }
    /// The pane already excludes the status bar. Only the two margins and rows scroll.
    pub fn extent(&self) -> f32 {
        2. * self.metrics.gap + self.rows() as f32 * self.cell_height
    }
    pub fn max_scroll(&self) -> f32 {
        (self.extent() - self.height).max(0.)
    }
    pub fn clamp(&self, scroll: f32) -> f32 {
        scroll.clamp(0., self.max_scroll())
    }
    pub fn scroll_for(&self, scroll: f32, reveal: Option<Reveal>) -> f32 {
        match reveal {
            None | Some(Reveal::Clamp) => self.clamp(scroll),
            Some(Reveal::Contain(view) | Reveal::Refused { rank: view, .. }) => {
                self.reveal(scroll, view)
            }
            Some(Reveal::Within { at, first, last }) => {
                self.clamp(self.within(scroll, at, (first, last)))
            }
        }
    }

    /// Keep the view over the held run. A cursor on a partly held row at either end stays beside the held rows.
    fn within(&self, scroll: f32, at: Option<usize>, run: (usize, usize)) -> f32 {
        let own = |drawn: Range<usize>| {
            let end = drawn.end.min(run.1 + 1);
            end.saturating_sub(drawn.start.max(run.0))
        };
        // One run is best at its own edges, so no other row needs a try.
        if let Some(short) = self.place_short(at, run, 0..0, own) {
            return short;
        }
        let Some((first_full, last_full)) = self.full_rows(run) else {
            return scroll;
        };
        let min_scroll = self.top_aligned(first_full);
        match at.map(|at| (at, at / self.columns)) {
            Some((_, row)) if row < first_full => self.top_aligned(row),
            Some((_, row)) if row > last_full => self.bottom_aligned(row, min_scroll),
            Some((at, _)) => self
                .reveal(scroll, at)
                .clamp(min_scroll, self.bottom_aligned(last_full, min_scroll)),
            None => min_scroll,
        }
    }

    /// The first and last tile rows a run holds whole, the short last row of the listing counted whole.
    fn full_rows(&self, (first, last): (usize, usize)) -> Option<(usize, usize)> {
        let first_full = first.div_ceil(self.columns);
        let last_full = if last + 1 >= self.total {
            last / self.columns
        } else {
            ((last + 1) / self.columns).checked_sub(1)?
        };
        (first_full <= last_full).then_some((first_full, last_full))
    }

    /// Full rows that leave the view short let the run's partial end rows compete: least share of loading tiles, then most held.
    /// `held` counts the held ranks of a drawn span, so other runs in view count too, and `nearby` adds top rows to try for them.
    /// A tie keeps the run's own edges, then the earliest row. None when the full rows fill the view.
    pub fn place_short(
        &self,
        at: Option<usize>,
        (first, last): (usize, usize),
        nearby: Range<usize>,
        held: impl Fn(Range<usize>) -> usize,
    ) -> Option<f32> {
        let leading = first / self.columns;
        let full = self.full_rows((first, last)).map(|(row, _)| row);
        if let Some(row) = full {
            let drawn = self.drawn(self.clamp(self.top_aligned(row)));
            if first <= drawn.start && drawn.end <= last + 1 {
                return None;
            }
        }
        // The cursor's row is whole in every try, so its own loading tiles count against none.
        let own_row = at.map_or(0, |at| {
            let start = at / self.columns * self.columns;
            let row = start..(start + self.columns).min(self.total);
            row.len() - held(row)
        });
        [
            (full.unwrap_or(leading), false),
            (leading, false),
            (last / self.columns, true),
        ]
        .into_iter()
        .chain(nearby.map(|row| (row, false)))
        .map(|(row, bottom)| {
            let scroll = self.clamp(if bottom {
                self.bottom_aligned(row, 0.)
            } else {
                self.top_aligned(row)
            });
            self.clamp(at.map_or(scroll, |at| self.containing(scroll, at / self.columns)))
        })
        .filter_map(|scroll| {
            let drawn = self.drawn(scroll);
            let total = drawn.len();
            // The top margin can draw a row less, so a view past the run could win on size alone.
            (drawn.start <= last && drawn.end > first)
                .then(|| (scroll, (total.saturating_sub(held(drawn) + own_row), total)))
        })
        .min_by(|(_, a), (_, b)| loading_order(*a, *b).then(b.1.cmp(&a.1)))
        .map(|(scroll, _)| scroll)
    }

    /// The least move that brings a whole tile row into view, on the aligned offsets so no extra row is drawn.
    fn containing(&self, scroll: f32, row: usize) -> f32 {
        if self.row_top(row) < scroll {
            self.top_aligned(row)
        } else if self.row_bottom(row) > scroll + self.height {
            self.bottom_aligned(row, 0.)
        } else {
            scroll
        }
    }

    /// The offset with a tile row at the view top, one float step on when rounding would draw the row above it.
    fn top_aligned(&self, row: usize) -> f32 {
        if row == 0 {
            return 0.;
        }
        let top = self.row_top(row);
        if self.drawn(top).start < row * self.columns {
            top.next_up()
        } else {
            top
        }
    }

    /// The offset with a tile row at the view bottom, never above `min_scroll`, one float step back when rounding would draw the row below it.
    fn bottom_aligned(&self, row: usize, min_scroll: f32) -> f32 {
        let target = (self.row_bottom(row) - self.height)
            .min(self.row_top(row))
            .max(min_scroll);
        if target > min_scroll && self.drawn(target).end > (row + 1) * self.columns {
            target.next_down().max(min_scroll)
        } else {
            target
        }
    }

    pub fn row_top(&self, row: usize) -> f32 {
        self.metrics.gap + row as f32 * self.cell_height
    }

    /// The last row keeps its bottom margin.
    fn row_bottom(&self, row: usize) -> f32 {
        if row == self.tile_rows() - 1 {
            self.extent()
        } else {
            self.row_top(row) + self.cell_height
        }
    }

    /// GridView.Contain then keepLastRowClear in the same pass, so a cursor landing on the last row is lifted before any frame draws it flush.
    pub fn reveal(&self, scroll: f32, view: usize) -> f32 {
        let top = self.row_top(view / self.columns);
        let mut next = scroll;
        if top + self.cell_height > next + self.height {
            next = top + self.cell_height - self.height;
        }
        if top < next {
            next = top;
        }
        self.keep_last_row_clear(self.clamp(next), view)
    }

    /// Contain parks a last-row tile flush on the view bottom, so keep one gap below it; a row already clear stays put.
    pub fn keep_last_row_clear(&self, scroll: f32, view: usize) -> f32 {
        if self.extent() <= self.height || view / self.columns != self.tile_rows() - 1 {
            return scroll;
        }
        self.max_scroll()
    }

    /// GridArea.qml coversCursor: the tile overlaps the viewport.
    pub fn covers(&self, scroll: f32, view: usize) -> bool {
        let top = self.row_top(view / self.columns);
        top < scroll + self.height && top + self.cell_height > scroll
    }

    /// Thumbs.viewport over tile rows, in items: the first may lie one row above 0 while the top margin shows, as Qt's view top does.
    pub fn viewport(&self, scroll: f32) -> (i64, i64) {
        let top = scroll - self.metrics.gap;
        let first = (top / self.cell_height).floor() as i64;
        let bottom = top + self.visible_rows() as f32 * self.cell_height;
        let last = (self.tile_rows() as i64 - 1).min((bottom / self.cell_height).ceil() as i64 - 1);
        let columns = self.columns as i64;
        (
            first * columns,
            (self.total as i64 - 1).min((last + 1) * columns - 1),
        )
    }

    /// The view indices whose cells meet the viewport, the partial row at either edge included.
    pub fn drawn(&self, scroll: f32) -> Range<usize> {
        if self.total == 0 {
            return 0..0;
        }
        let top = scroll - self.metrics.gap;
        let first = (top / self.cell_height).floor().max(0.) as usize;
        let last = ((top + self.height) / self.cell_height).ceil().max(0.) as usize;
        (first * self.columns).min(self.total)..(last * self.columns).min(self.total)
    }

    /// The cell of a view index, in view pixels from the grid's own top left.
    pub fn cell(&self, scroll: f32, view: usize) -> Rect {
        Rect {
            x: self.metrics.gap + (view % self.columns) as f32 * self.cell_width,
            y: self.row_top(view / self.columns) - scroll,
            width: self.cell_width,
            height: self.cell_height,
        }
    }
    /// The plate and cursor frame, inset one hairline so neighbours never share an edge.
    pub fn frame(&self, cell: Rect) -> Rect {
        let inset = self.metrics.hairline;
        Rect {
            x: cell.x + inset,
            y: cell.y + inset,
            width: cell.width - 2. * inset,
            height: cell.height - 2. * inset,
        }
    }
    /// The thumbnail slot, centred across the cell on GridTile.qml's whole pixel under the density's top pad.
    pub fn slot(&self, cell: Rect) -> Rect {
        Rect {
            x: cell.x + centred_x(cell.width, self.thumb),
            y: cell.y + self.pad_y,
            width: self.thumb,
            height: self.thumb,
        }
    }
    /// A mark never grows past the glyph cap, centred in the larger slots.
    pub fn mark(&self, slot: Rect) -> Rect {
        let side = slot.width.min(GLYPH_CAP);
        Rect {
            x: slot.x + (slot.width - side) / 2.,
            y: slot.y + (slot.height - side) / 2.,
            width: side,
            height: side,
        }
    }
    /// The caption label: one gap under the slot, a gap in from each side, and a clip mark's strip off the right.
    pub fn caption(&self, cell: Rect, clipped: bool, lines: usize) -> Rect {
        let gap = self.metrics.gap;
        let strip = if clipped {
            gap + self.metrics.clip_mark
        } else {
            0.
        };
        let line = self.metrics.caption_line;
        let height = if lines == 1 {
            line
        } else {
            self.metrics.caption_height()
        };
        Rect {
            x: cell.x + gap,
            y: cell.y + self.pad_y + self.thumb + gap,
            width: (cell.width - 2. * gap - strip).max(0.),
            height,
        }
    }

    /// The view index whose cell holds a grid point, None past the tiles or between the margins.
    pub fn index_at(&self, scroll: f32, x: f32, y: f32) -> Option<usize> {
        let (cx, cy) = (x - self.metrics.gap, y + scroll - self.metrics.gap);
        if cx < 0. || cy < 0. {
            return None;
        }
        let column = (cx / self.cell_width) as usize;
        let index = (cy / self.cell_height) as usize * self.columns + column;
        (column < self.columns && index < self.total).then_some(index)
    }
}
