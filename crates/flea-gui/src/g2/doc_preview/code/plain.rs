//! Index wrapped Columns text once and prepare only the rows near the viewport.
mod source;
#[cfg(test)]
mod tests;

use super::{shape, CodeView, Prepared};
use crate::row::unit_cells;
use source::{walk_units, Position, Runs, Skip, WindowText, CLUSTER_BYTES};
use std::{ops::ControlFlow, ops::Range, rc::Rc};
use unicode_segmentation::UnicodeSegmentation;

const CHECKPOINT_ROWS: usize = 32;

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

    pub(super) fn source_offset(&self, byte: usize) -> usize {
        let omitted = self.plain.as_ref().map_or(0, |window| {
            let next = window.gaps.partition_point(|&(at, _)| at <= byte);
            next.checked_sub(1).map_or(0, |i| window.gaps[i].1)
        });
        self.byte_offset + byte + omitted
    }

    pub(super) fn source_end(&self, kept: &Range<usize>) -> usize {
        self.source_offset(kept.end)
    }

    // Segment at gaps so a clipped cluster prefix never joins the next stored unit.
    pub(super) fn ellipsis_end(&self, range: &Range<usize>, mut cells: usize) -> usize {
        let gaps = self
            .plain
            .as_ref()
            .map_or(&[][..], |window| window.gaps.as_slice());
        let first = gaps.partition_point(|&(at, _)| at <= range.start);
        let ends = gaps[first..]
            .iter()
            .map(|&(at, _)| at)
            .take_while(|&at| at < range.end)
            .chain(std::iter::once(range.end));
        let mut start = range.start;
        for end in ends {
            if let Some(at) = ellipsis_cut(&self.text[start..end], &mut cells) {
                return start + at;
            }
            start = end;
        }
        range.end
    }
}

pub(super) struct PlainWindow {
    index: Rc<WrapIndex>,
    // Each gap maps a retained byte boundary to the cumulative omitted source bytes.
    gaps: Vec<(usize, usize)>,
}

#[derive(Clone, Copy)]
struct Checkpoint {
    at: Position,
    next_skip: usize,
}

struct WrapIndex {
    checkpoints: Vec<Checkpoint>,
    skips: Vec<Skip>,
    total_rows: usize,
}

impl WrapIndex {
    fn new(runs: &Runs, cells: usize) -> Self {
        let mut index = Self {
            checkpoints: Vec::new(),
            skips: Vec::new(),
            total_rows: 0,
        };
        walk_rows(
            runs,
            cells,
            Position::default(),
            &[],
            |span, width| {
                if span.end.offset - span.start.offset > CLUSTER_BYTES {
                    index.skips.push(Skip {
                        span: span.clone(),
                        width,
                    });
                }
            },
            |row| {
                if index.total_rows.is_multiple_of(CHECKPOINT_ROWS) {
                    index.checkpoints.push(Checkpoint {
                        at: row.start,
                        next_skip: 0,
                    });
                }
                index.total_rows += 1;
                ControlFlow::Continue(())
            },
        );
        let mut next_skip = 0;
        for checkpoint in &mut index.checkpoints {
            while index
                .skips
                .get(next_skip)
                .is_some_and(|skip| skip.span.start.offset < checkpoint.at.offset)
            {
                next_skip += 1;
            }
            checkpoint.next_skip = next_skip;
        }
        index
    }

    fn window(
        self: &Rc<Self>,
        runs: &Runs,
        cells: usize,
        start: usize,
        capacity: usize,
    ) -> Prepared {
        let checkpoint = self.checkpoints.get(start / CHECKPOINT_ROWS);
        let mut spans = Vec::new();
        let mut skips = &self.skips[checkpoint.map_or(0, |checkpoint| checkpoint.next_skip)..];
        if let Some(checkpoint) = checkpoint {
            let capacity = capacity.max(1);
            let mut skip_rows = start % CHECKPOINT_ROWS;
            walk_rows(
                runs,
                cells,
                checkpoint.at,
                skips,
                |_, _| {},
                |row| {
                    if skip_rows > 0 {
                        skip_rows -= 1;
                    } else {
                        spans.push(row);
                        if spans.len() == capacity {
                            return ControlFlow::Break(());
                        }
                    }
                    ControlFlow::Continue(())
                },
            );
        }
        let base = spans.first().map_or(0, |row| row.start.offset);
        let end = spans.last().map_or(base, |row| row.end.offset);
        while skips
            .first()
            .is_some_and(|skip| skip.span.start.offset < base)
        {
            skips = &skips[1..];
        }
        let omitted = skips
            .iter()
            .take_while(|skip| skip.span.start.offset < end)
            .map(Skip::omitted_at_least)
            .sum::<usize>();
        let mut stored = WindowText::new(end - base - omitted);
        let rows = spans
            .into_iter()
            .map(|row| {
                let count = skips
                    .iter()
                    .take_while(|skip| skip.span.start.offset < row.end.offset)
                    .count();
                let stored_row = stored.copy_row(runs, row, &skips[..count]);
                skips = &skips[count..];
                stored_row
            })
            .collect::<Vec<_>>();
        Prepared {
            row_offset: start,
            total_rows: self.total_rows,
            byte_offset: base,
            cut: start + rows.len() < self.total_rows,
            rows,
            text: stored.text,
            pieces: stored.pieces,
            plain: Some(PlainWindow {
                index: Rc::clone(self),
                gaps: stored.gaps,
            }),
        }
    }
}

fn walk_rows(
    runs: &Runs,
    cells: usize,
    at: Position,
    skips: &[Skip],
    mut observe: impl FnMut(&Range<Position>, usize),
    mut visit: impl FnMut(Range<Position>) -> ControlFlow<()>,
) {
    let (mut row_start, mut used, mut space) = (at, 0, None);
    let mut finish = |end| {
        let result = visit(row_start..end);
        row_start = end;
        result
    };
    let end = walk_units(runs, at, skips, |unit, width, is_space| {
        observe(&unit, width);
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

fn ellipsis_cut(text: &str, cells: &mut usize) -> Option<usize> {
    for (at, unit) in text.grapheme_indices(true) {
        let width = unit_cells(unit);
        if width >= *cells {
            return Some(at);
        }
        *cells -= width;
    }
    None
}

#[cfg(test)]
fn ellipsis_end(text: &str, mut cells: usize) -> usize {
    ellipsis_cut(text, &mut cells).unwrap_or(text.len())
}

#[cfg(test)]
pub(super) fn prepare_window(runs: &Runs, cells: usize, start: usize, capacity: usize) -> Prepared {
    Rc::new(WrapIndex::new(runs, cells)).window(runs, cells, start, capacity)
}
