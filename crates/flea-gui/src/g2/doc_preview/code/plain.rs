//! Index wrapped Columns text once and prepare only the rows near the viewport.
mod source;
#[cfg(test)]
mod tests;

use super::{shape, CodeView, Prepared};
use crate::row::unit_cells;
use source::{copy_row, walk_units, Position, Runs};
use std::{ops::ControlFlow, ops::Range, rc::Rc};
use unicode_segmentation::UnicodeSegmentation;

const CHECKPOINT_ROWS: usize = 32;
const MIN_ROW_BYTES: usize = 64;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Layout {
    cells: usize,
    wrap: bool,
    plain: bool,
}

impl CodeView {
    pub(crate) fn plain_column(&self) -> bool {
        self.slot == "column" && self.wrap && !self.numbered
    }

    pub(super) fn invalidate_plain_reply(&mut self, reply: &super::Reply) {
        if !self.plain_column() || reply.token == 0 || reply.token != self.lines.token {
            return;
        }
        let cached = &mut self.prepared.get_mut().1;
        let mut changed = false;
        for (i, runs) in reply.lines.iter().enumerate() {
            let line = reply.first + i;
            let index = line.saturating_sub(1);
            if cached.peek(&index).is_some() && self.lines.row(line) != Some(runs) {
                cached.remove(&index);
                changed = true;
            }
        }
        if changed {
            self.cache.clear();
        }
    }

    /// The cached preparation for a held line, initially starting at its first row.
    pub fn prepared(&self, line: usize) -> Option<Rc<Prepared>> {
        self.prepare_line(line, None)
    }

    pub(super) fn prepared_from(&self, line: usize, start: usize) -> Option<Rc<Prepared>> {
        self.prepare_line(line, Some(start))
    }

    fn prepare_line(&self, line: usize, start: Option<usize>) -> Option<Rc<Prepared>> {
        let advance = self.advance?;
        let runs = self.lines.row(line + 1)?;
        let key = Layout {
            cells: self.text_cells(advance),
            wrap: self.wrap,
            plain: self.plain_column(),
        };
        let rows = f64::from(self.frame.1) / f64::from(self.metrics.row.max(1.));
        let capacity = (rows.ceil() as usize).max(1).saturating_mul(2);
        let mut prepared = self.prepared.borrow_mut();
        if prepared.0 != Some(key) {
            prepared.1.clear();
            prepared.0 = Some(key);
        }
        if let Some(start) = start {
            let current = prepared.1.peek(&line)?;
            let index = Rc::clone(&current.plain.as_ref()?.index);
            prepared.1.remove(&line);
            return Some(prepared.1.get_or_make(line, || {
                Rc::new(index.window(runs, key.cells, start, capacity))
            }));
        }
        Some(prepared.1.get_or_make(line, || {
            self.wraps.set(self.wraps.get() + 1);
            Rc::new(if key.plain {
                Rc::new(WrapIndex::new(runs, key.cells)).window(runs, key.cells, 0, capacity)
            } else {
                shape::prepare(runs, key.cells, key.wrap)
            })
        }))
    }
}

impl Prepared {
    pub(super) fn covers(&self, rows: Range<usize>) -> bool {
        rows.start >= self.row_offset && rows.end <= self.row_offset + self.rows.len()
    }

    pub(super) fn row_byte_offset(&self, row: usize) -> usize {
        self.plain.as_ref().map_or(self.byte_offset, |window| {
            window.row_starts[row] - self.rows[row].start
        })
    }
}

pub(super) struct PlainWindow {
    index: Rc<WrapIndex>,
    // A clipped row leaves a gap in the expanded source, so each stored row has its own origin.
    row_starts: Vec<usize>,
}

struct WrapIndex {
    checkpoints: Vec<Position>,
    total_rows: usize,
}

impl WrapIndex {
    fn new(runs: &Runs, cells: usize) -> Self {
        let mut index = Self {
            checkpoints: Vec::new(),
            total_rows: 0,
        };
        walk_rows(runs, cells, Position::default(), |row| {
            if index.total_rows.is_multiple_of(CHECKPOINT_ROWS) {
                index.checkpoints.push(row.start);
            }
            index.total_rows += 1;
            ControlFlow::Continue(())
        });
        index
    }

    fn window(
        self: &Rc<Self>,
        runs: &Runs,
        cells: usize,
        start: usize,
        capacity: usize,
    ) -> Prepared {
        let capacity = capacity.max(1);
        let mut spans = Vec::new();
        if let Some(&at) = self.checkpoints.get(start / CHECKPOINT_ROWS) {
            let mut skip = start % CHECKPOINT_ROWS;
            walk_rows(runs, cells, at, |row| {
                if skip > 0 {
                    skip -= 1;
                } else {
                    spans.push(row);
                    if spans.len() == capacity {
                        return ControlFlow::Break(());
                    }
                }
                ControlFlow::Continue(())
            });
        }
        // Allow a normal overwide grapheme even in a one-cell row, with a finite budget for combining marks.
        let row_bytes = cells.saturating_add(1).saturating_mul(4).max(MIN_ROW_BYTES);
        let bytes = spans
            .iter()
            .map(|row| (row.end.offset - row.start.offset).min(row_bytes))
            .sum();
        let mut text = String::with_capacity(bytes);
        let mut pieces = Vec::new();
        let mut last_run = None;
        let row_starts = spans.iter().map(|row| row.start.offset).collect::<Vec<_>>();
        let rows = spans
            .into_iter()
            .map(|row| {
                let from = text.len();
                copy_row(runs, row, row_bytes, &mut text, &mut pieces, &mut last_run);
                from..text.len()
            })
            .collect::<Vec<_>>();
        Prepared {
            row_offset: start,
            total_rows: self.total_rows,
            byte_offset: row_starts.first().copied().unwrap_or_default(),
            cut: start + rows.len() < self.total_rows,
            rows,
            text,
            pieces,
            plain: Some(PlainWindow {
                index: Rc::clone(self),
                row_starts,
            }),
        }
    }
}

fn walk_rows(
    runs: &Runs,
    cells: usize,
    at: Position,
    mut visit: impl FnMut(Range<Position>) -> ControlFlow<()>,
) {
    let (mut row_start, mut used, mut space) = (at, 0, None);
    let mut finish = |end| {
        let result = visit(row_start..end);
        row_start = end;
        result
    };
    let end = walk_units(runs, at, |unit, width, is_space| {
        if used + width > cells {
            if is_space {
                used = 0;
                space = None;
                return finish(unit.end);
            }
            if let Some((end, width_at_space)) = space.take() {
                finish(end)?;
                used -= width_at_space;
            }
            if used + width > cells && used != 0 {
                finish(unit.start)?;
                used = 0;
            }
            if width > cells {
                return finish(unit.end);
            }
        }
        used += width;
        if is_space {
            space = Some((unit.end, used));
        }
        ControlFlow::Continue(())
    });
    if let ControlFlow::Continue(end) = end {
        if used != 0 || end.offset == at.offset {
            let _ = finish(end);
        }
    }
}

/// Only the last visible continuation needs to leave a cell for the ellipsis.
pub(super) fn ellipsis_end(text: &str, cells: usize) -> usize {
    let mut used = 0;
    for (at, unit) in text.grapheme_indices(true) {
        used += unit_cells(unit);
        if used >= cells {
            return at;
        }
    }
    text.len()
}

#[cfg(test)]
pub(super) fn prepare_window(runs: &Runs, cells: usize, start: usize, capacity: usize) -> Prepared {
    Rc::new(WrapIndex::new(runs, cells)).window(runs, cells, start, capacity)
}
