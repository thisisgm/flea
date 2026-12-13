//! The text a range copies: original bytes kept beside the tab-filled text the preview draws.
use super::Position;
use flea::ui_logic_doc_preview::code::TAB;
use std::{ops::Range, sync::Arc};

/// A logical text chunk, with the original tabs and line endings kept for copying.
#[derive(Clone)]
pub struct Chunk {
    shown: Option<String>,
    pub(in crate::g2::doc_preview) raw: String,
    expand_tabs: bool,
    fields: Vec<Range<usize>>,
}

pub(in crate::g2::doc_preview) fn chunk_matches_cells(chunk: &Chunk, cells: &[String]) -> bool {
    chunk.fields.len() == cells.len()
        && chunk
            .fields
            .iter()
            .zip(cells)
            .all(|(field, cell)| chunk.raw.get(field.clone()) == Some(cell.as_str()))
}

impl Chunk {
    pub fn new(raw: String) -> Self {
        let mut column = 0;
        let mut text = String::new();
        for c in raw.chars() {
            if c == '\t' {
                let n = TAB - column % TAB;
                text.extend(std::iter::repeat_n(' ', n));
                column += n;
            } else {
                text.push(c);
                column = if c == '\n' { 0 } else { column + 1 };
            }
        }
        Self {
            shown: Some(text),
            raw,
            expand_tabs: true,
            fields: Vec::new(),
        }
    }

    pub(crate) fn literal(raw: String) -> Self {
        Self {
            shown: None,
            raw,
            expand_tabs: false,
            fields: Vec::new(),
        }
    }

    pub(crate) fn table(cells: &[String]) -> Self {
        let mut raw = String::new();
        let mut fields = Vec::new();
        for cell in cells {
            let start = raw.len();
            raw.push_str(cell);
            fields.push(start..raw.len());
            raw.push('\t');
        }
        raw.pop();
        raw.push('\n');
        Self {
            fields,
            ..Self::literal(raw)
        }
    }

    pub(crate) fn append_newline(&mut self) {
        if !self.raw.ends_with('\n') {
            self.raw.push('\n');
            if let Some(text) = &mut self.shown {
                text.push('\n');
            }
        }
    }

    pub(crate) fn text(&self) -> &str {
        self.shown.as_deref().unwrap_or(&self.raw)
    }

    /// The raw offset of a shown byte; one inside a tab's fill takes the whole tab, rounding down at a start.
    pub(super) fn raw_at(&self, byte: usize, up: bool) -> usize {
        if !self.expand_tabs {
            let byte = byte.min(self.raw.len());
            return if up {
                self.raw.ceil_char_boundary(byte)
            } else {
                self.raw.floor_char_boundary(byte)
            };
        }
        let (mut column, mut shown) = (0, 0);
        for (at, c) in self.raw.char_indices() {
            let width = if c == '\t' {
                TAB - column % TAB
            } else {
                c.len_utf8()
            };
            if shown >= byte || (!up && byte < shown + width) {
                return at;
            }
            shown += width;
            column = match c {
                '\n' => 0,
                '\t' => column + width,
                _ => column + 1,
            };
        }
        self.raw.len()
    }

    pub(in crate::g2::doc_preview) fn append_selected(
        &self,
        out: &mut String,
        bytes: Range<usize>,
        across_rows: bool,
    ) -> Option<()> {
        if !across_rows
            && self
                .fields
                .iter()
                .any(|field| field.start <= bytes.start && bytes.end <= field.end)
        {
            out.push_str(self.raw.get(bytes)?);
            return Some(());
        }
        let mut from = bytes.start;
        for field in &self.fields {
            let start = field.start.max(bytes.start);
            let end = field.end.min(bytes.end);
            if start >= end {
                continue;
            }
            out.push_str(self.raw.get(from..start)?);
            let text = self.raw.get(start..end)?;
            let quoted = text.contains(['\t', '\n', '\r', '"']);
            if quoted {
                out.push('"');
            }
            for ch in text.chars() {
                if ch == '"' {
                    out.push('"');
                }
                out.push(ch);
            }
            if quoted {
                out.push('"');
            }
            from = end;
        }
        out.push_str(self.raw.get(from..bytes.end)?);
        Some(())
    }

    /// The raw bytes of chunk `id` that a range covers.
    pub(super) fn raw_span(&self, id: usize, range: &Range<Position>) -> Range<usize> {
        let from = if id == range.start.chunk {
            self.raw_at(range.start.byte, false)
        } else {
            0
        };
        let to = if id == range.end.chunk {
            self.raw_at(range.end.byte, true)
        } else {
            self.raw.len()
        };
        from..to
    }
}

/// A document's original text and its line starts; a line's chunk is cut only when a range reaches it.
#[derive(Clone)]
pub struct Lines {
    text: Arc<str>,
    starts: Arc<Vec<usize>>,
}

impl Lines {
    pub fn new(text: Arc<str>, starts: Arc<Vec<usize>>) -> Self {
        Self { text, starts }
    }

    pub(super) fn raw(&self, line: usize) -> Option<&str> {
        let start = *self.starts.get(line)?;
        let end = self
            .starts
            .get(line + 1)
            .copied()
            .unwrap_or(self.text.len());
        self.text.get(start..end)
    }
}
