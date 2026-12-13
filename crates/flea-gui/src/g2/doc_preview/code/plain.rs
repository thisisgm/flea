//! Count all wrapped rows while retaining only a Columns card's visible text.
use super::{shape, CodeView, Prepared};
use crate::row::unit_cells;
use flea::ui_logic_doc_preview::code::TAB;
use std::{ops::Range, rc::Rc};
use unicode_segmentation::{GraphemeCursor, GraphemeIncomplete, UnicodeSegmentation};

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Layout {
    cells: usize,
    wrap: bool,
    capacity: Option<usize>,
}

impl Layout {
    fn new(view: &CodeView, cells: usize) -> Self {
        let capacity = view.plain_column().then(|| {
            let rows = f64::from(view.frame.1) / f64::from(view.metrics.row.max(1.));
            let rows = rows.ceil() as usize;
            rows.max(1)
        });
        Self {
            cells,
            wrap: view.wrap,
            capacity,
        }
    }

    fn prepare(self, runs: &[(i64, String)], start: usize) -> Prepared {
        match self.capacity {
            Some(rows) => prepare_window(runs, self.cells, start, rows),
            None => shape::prepare(runs, self.cells, self.wrap),
        }
    }
}

impl CodeView {
    pub(crate) fn plain_column(&self) -> bool {
        self.slot == "column" && self.wrap && !self.numbered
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
        let key = Layout::new(self, self.text_cells(advance));
        let mut prepared = self.prepared.borrow_mut();
        if prepared.0 != Some(key) {
            prepared.1.clear();
            prepared.0 = Some(key);
        }
        if start.is_some() {
            prepared.1.remove(&line);
        }
        Some(prepared.1.get_or_make(line, || {
            self.wraps.set(self.wraps.get() + 1);
            Rc::new(key.prepare(runs, start.unwrap_or_default()))
        }))
    }
}

impl Prepared {
    pub(super) fn covers(&self, rows: Range<usize>) -> bool {
        rows.start >= self.row_offset && rows.end <= self.row_offset + self.rows.len()
    }
}

// Tab fills borrow static spaces and keep their original run's ink.
fn chunks(runs: &[(i64, String)]) -> impl Iterator<Item = (usize, usize, &str)> {
    runs.iter()
        .enumerate()
        .flat_map(|(id, (role, run))| {
            run.split_inclusive('\t')
                .map(move |part| (id, shape::ink_index(*role), part))
        })
        .scan(0, |column, (id, ink, part)| {
            let (text, spaces) = if let Some(text) = part.strip_suffix('\t') {
                let fill = TAB - (*column + text.chars().count()) % TAB;
                *column = 0;
                (text, &"        "[..fill])
            } else {
                *column += part.chars().count();
                (part, "")
            };
            Some([(id, ink, text), (id, ink, spaces)])
        })
        .flatten()
        .filter(|(_, _, text)| !text.is_empty())
}

fn fragment_cells(fragment: &str) -> usize {
    // A cluster split across chunks gets the minimum of one cell only once.
    if fragment
        .chars()
        .all(|c| ('\u{300}'..='\u{36f}').contains(&c))
    {
        0
    } else {
        unit_cells(fragment)
    }
}

fn walk_units(runs: &[(i64, String)], mut visit: impl FnMut(Range<usize>, usize, bool)) -> usize {
    let (mut start, mut offset, mut carried) = (0usize, 0usize, 0usize);
    let mut previous: &str = "";
    for (_, _, chunk) in chunks(runs) {
        // Restart from the last confirmed boundary so cross-chunk context is counted once.
        let base = start;
        let mut cursor = GraphemeCursor::new(offset - base, usize::MAX, true);
        let context = |cursor: &mut GraphemeCursor, before| {
            let at = base + before;
            let previous_start = offset - previous.len();
            let prior = if at > previous_start {
                &previous[..at - previous_start]
            } else {
                let mut end = 0;
                let prior = chunks(runs).find_map(|(_, _, text)| {
                    let from = end;
                    end += text.len();
                    (end >= at).then(|| &text[..at - from])
                });
                let Some(prior) = prior else {
                    unreachable!("grapheme context belongs to an earlier chunk");
                };
                prior
            };
            let prior_start = at - prior.len();
            let from = base.max(prior_start);
            cursor.provide_context(&prior[from - prior_start..], from - base);
        };
        if start < offset {
            // Include the characters on both sides so the cursor applies the pair rules.
            let left = previous.chars().next_back().map_or(0, char::len_utf8);
            let right = chunk.chars().next().map_or(0, char::len_utf8);
            let mut bytes = [0; 8];
            bytes[..left].copy_from_slice(&previous.as_bytes()[previous.len() - left..]);
            bytes[left..left + right].copy_from_slice(&chunk.as_bytes()[..right]);
            let Ok(pair) = std::str::from_utf8(&bytes[..left + right]) else {
                unreachable!("both characters are valid UTF-8");
            };
            loop {
                match cursor.is_boundary(pair, offset - base - left) {
                    Ok(boundary) => {
                        if boundary {
                            let space = offset - start == 1 && previous.ends_with(' ');
                            visit(start..offset, carried.max(1), space);
                            start = offset;
                            carried = 0;
                        }
                        break;
                    }
                    Err(GraphemeIncomplete::PreContext(before)) => context(&mut cursor, before),
                    _ => unreachable!("the cursor is at the start of this chunk"),
                }
            }
        }
        loop {
            match cursor.next_boundary(chunk, offset - base) {
                Ok(Some(end)) => {
                    let end = base + end;
                    let tail = &chunk[start.max(offset) - offset..end - offset];
                    let width = if start >= offset {
                        unit_cells(tail)
                    } else {
                        (carried + fragment_cells(tail)).max(1)
                    };
                    visit(start..end, width, tail == " " && end - start == 1);
                    start = end;
                    carried = 0;
                }
                Err(GraphemeIncomplete::NextChunk) => {
                    carried += fragment_cells(&chunk[start.max(offset) - offset..]);
                    break;
                }
                Err(GraphemeIncomplete::PreContext(before)) => context(&mut cursor, before),
                _ => unreachable!("the cursor walks contiguous chunks up to the end of the line"),
            }
        }
        offset += chunk.len();
        previous = chunk;
    }
    if start < offset {
        let space = offset - start == 1 && previous.ends_with(' ');
        visit(start..offset, carried.max(1), space);
    }
    offset
}

pub(super) fn prepare_window(
    runs: &[(i64, String)],
    cells: usize,
    start_row: usize,
    capacity: usize,
) -> Prepared {
    let (mut total_rows, mut row_start) = (0, 0);
    let mut rows = Vec::new();
    let mut finish = |end| {
        if total_rows >= start_row && rows.len() < capacity {
            rows.push(row_start..end);
        }
        row_start = end;
        total_rows += 1;
    };
    let (mut used, mut space) = (0, None);
    let end = walk_units(runs, |unit, width, is_space| {
        if used + width > cells {
            // An overflowing space can finish a row, as in the Columns wrap recipe.
            if is_space {
                finish(unit.end);
                used = 0;
                space = None;
                return;
            }
            if let Some((end, width_at_space)) = space.take() {
                finish(end);
                used -= width_at_space;
            }
            if used + width > cells && used != 0 {
                finish(unit.start);
                used = 0;
            }
            if width > cells {
                finish(unit.end);
                return;
            }
        }
        used += width;
        if is_space {
            space = Some((unit.end, used));
        }
    });
    if used != 0 || end == 0 {
        finish(end);
    }
    let byte_offset = rows.first().map_or(end, |row| row.start);
    let byte_end = rows.last().map_or(byte_offset, |row| row.end);
    let (text, pieces) = copy_window(runs, byte_offset..byte_end);
    for row in &mut rows {
        *row = row.start - byte_offset..row.end - byte_offset;
    }
    Prepared {
        row_offset: start_row,
        total_rows,
        byte_offset,
        cut: start_row + rows.len() < total_rows,
        rows,
        text,
        pieces,
    }
}

fn copy_window(runs: &[(i64, String)], range: Range<usize>) -> (String, Vec<(usize, usize)>) {
    let mut text = String::with_capacity(range.len());
    let mut pieces = Vec::new();
    let (mut offset, mut last_id) = (0, None);
    for (id, ink, chunk) in chunks(runs) {
        if offset >= range.end {
            break;
        }
        let end = offset + chunk.len();
        if end > range.start {
            if last_id != Some(id) {
                pieces.push((ink, text.len()));
                last_id = Some(id);
            }
            text.push_str(&chunk[range.start.saturating_sub(offset)..range.end.min(end) - offset]);
        }
        offset = end;
    }
    (text, pieces)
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
mod tests {
    use super::*;

    #[test]
    fn columns_review_wraps_at_words_and_keeps_the_blank_row() {
        let body = "Review spacing and contrast in every layout.";
        for cells in [26, 41] {
            let line = prepare_window(&[(0, body.into())], cells, 0, 3);
            assert_eq!(line.rows.len(), 2);
            assert!(!line.cut);
            assert!(line.text[line.rows[0].clone()].ends_with(' '));
            assert!(line.text[line.rows[1].clone()].ends_with("layout."));
        }
        let blank = prepare_window(&[], 26, 0, 3);
        assert_eq!(blank.rows.len(), 1);
        assert_eq!(blank.rows[0], 0..0);
    }

    #[test]
    fn columns_plain_wrap_preserves_graphemes_and_tab_stops_across_runs() {
        let line = prepare_window(&[(0, "ae\u{301}\u{754c}bc".into())], 2, 0, 3);
        assert_eq!(&line.text[line.rows[0].clone()], "ae\u{301}");
        assert_eq!(&line.text[line.rows[1].clone()], "\u{754c}");
        assert_eq!(&line.text[line.rows[2].clone()], "bc");
        assert!(!line.cut);
        assert_eq!(ellipsis_end("e\u{301}\u{754c}", 3), "e\u{301}".len());
        let line = prepare_window(&[(0, "a".into()), (2, "\tb".into())], 8, 0, 2);
        assert_eq!(line.text, "a       b");
        assert_eq!(line.rows, [0..8, 8..9]);
        assert_eq!(line.pieces, [(0, 0), (2, 1)]);
    }

    #[test]
    fn columns_plain_wrap_bounds_long_input_and_reserves_the_last_cell_only_on_overflow() {
        let mut runs = [(0, "x".repeat(100_000))];
        let line = prepare_window(&runs, 10, 0, 2);
        assert_eq!(line.total_rows, 10_000);
        assert_eq!(line.rows, [0..10, 10..20]);
        assert!(line.cut);
        assert_eq!(line.text.len(), 20);
        assert_eq!(line.text.capacity(), 20);
        assert_eq!(ellipsis_end(&line.text[line.rows[1].clone()], 10), 9);
        assert!(!prepare_window(&[(0, "x".repeat(20))], 10, 0, 2).cut);

        runs[0].1.push_str("tail");
        let tail = prepare_window(&runs, 10, 9_999, 2);
        assert_eq!(tail.total_rows, 10_001);
        assert_eq!(tail.row_offset, 9_999);
        assert_eq!(tail.byte_offset, 99_990);
        assert_eq!(tail.text, "xxxxxxxxxxtail");
        assert_eq!(tail.rows, [0..10, 10..14]);
        assert!(!tail.cut);
    }
}
