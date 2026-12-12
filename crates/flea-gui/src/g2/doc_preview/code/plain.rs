//! Plain text in Columns gets at most one card of continuations per logical line.
//! Keep byte offsets in the expanded text for the existing selection and glyph caches.
use super::{shape, CodeView, Prepared};
use crate::row::unit_cells;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Layout {
    cells: usize,
    wrap: bool,
    capacity: Option<usize>,
}

impl Layout {
    pub(super) fn new(view: &CodeView, cells: usize) -> Self {
        let capacity = view.plain_column().then(|| {
            let rows = (view.frame.1 / view.metrics.row.max(1.)).floor() as usize;
            rows.max(1)
        });
        Self {
            cells,
            wrap: view.wrap,
            capacity,
        }
    }

    pub(super) fn prepare(self, runs: &[(i64, String)]) -> Prepared {
        match self.capacity {
            Some(rows) => prepare(runs, self.cells, rows),
            None => shape::prepare(runs, self.cells, self.wrap),
        }
    }
}

impl CodeView {
    pub(crate) fn plain_column(&self) -> bool {
        self.slot == "column" && self.wrap && !self.numbered
    }
}

fn prepare(runs: &[(i64, String)], cells: usize, capacity: usize) -> Prepared {
    // Allow a space at the right edge of each row and one cluster to detect overflow.
    // Bound even the tab expansion of a single enormous line to the card.
    let mut left = cells
        .saturating_add(1)
        .saturating_mul(capacity)
        .saturating_add(1);
    let mut raw = Vec::new();
    for (role, run) in runs {
        if run.len() <= left && runs.len() == 1 {
            raw.push((*role, run.as_str()));
            break;
        }
        let mut end = 0;
        for unit in run.graphemes(true).take(left) {
            end += unit.len();
            left -= 1;
        }
        raw.push((*role, &run[..end]));
        if left == 0 {
            break;
        }
    }
    let (text, pieces) = shape::expand(&raw);
    let mut rows = Vec::new();
    let mut start = 0;
    loop {
        let end = start + row_end(&text[start..], cells);
        rows.push(start..end);
        start = end;
        if start == text.len() || rows.len() == capacity {
            break;
        }
    }
    Prepared {
        cut: start < text.len(),
        text,
        pieces,
        rows,
    }
}

// Prefer the last space in reach. A single oversized cluster still advances the line.
fn row_end(text: &str, cells: usize) -> usize {
    let mut used = 0;
    let mut space = None;
    for (at, unit) in text.grapheme_indices(true) {
        used += unit_cells(unit);
        if unit == " " {
            space = Some(at + 1);
        }
        if used > cells {
            return space.unwrap_or(if at == 0 { unit.len() } else { at });
        }
    }
    text.len()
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
            let line = prepare(&[(0, body.into())], cells, 3);
            assert_eq!(line.rows.len(), 2);
            assert!(!line.cut);
            assert!(line.text[line.rows[0].clone()].ends_with(' '));
            assert!(line.text[line.rows[1].clone()].ends_with("layout."));
        }
        let blank = prepare(&[], 26, 3);
        assert_eq!(blank.rows.len(), 1);
        assert_eq!(blank.rows[0], 0..0);
    }

    #[test]
    fn columns_plain_wrap_preserves_graphemes_and_tab_stops_across_runs() {
        let line = prepare(&[(0, "ae\u{301}界bc".into())], 2, 3);
        assert_eq!(&line.text[line.rows[0].clone()], "ae\u{301}");
        assert_eq!(&line.text[line.rows[1].clone()], "界");
        assert_eq!(&line.text[line.rows[2].clone()], "bc");
        assert!(!line.cut);
        assert_eq!(row_end("界b", 1), "界".len());
        assert_eq!(ellipsis_end("e\u{301}界", 3), "e\u{301}".len());
        let line = prepare(&[(0, "a".into()), (2, "\tb".into())], 8, 2);
        assert_eq!(line.text, "a       b");
        assert_eq!(line.rows, [0..8, 8..9]);
        assert_eq!(line.pieces, [(0, 0), (2, 1)]);
    }

    #[test]
    fn columns_plain_wrap_bounds_long_input_and_reserves_the_last_cell_only_on_overflow() {
        let line = prepare(&[(0, "x".repeat(100_000))], 10, 2);
        assert_eq!(line.rows, [0..10, 10..20]);
        assert!(line.cut);
        assert!(line.text.len() <= 23, "the suffix stays in the held reply");
        assert_eq!(ellipsis_end(&line.text[line.rows[1].clone()], 10), 9);
        assert!(!prepare(&[(0, "x".repeat(20))], 10, 2).cut);
    }
}
