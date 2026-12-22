//! Seekable slices of the original runs and their virtual tab fills.
use super::super::shape::ink_index;
use crate::row::wrap_cells;
use flea::ui_logic_doc_preview::code::TAB;
use std::ops::{ControlFlow, Range};
use unicode_segmentation::{GraphemeCursor, GraphemeIncomplete};

pub(super) const CLUSTER_BYTES: usize = 64;
const CHUNK_BYTES: usize = 128;
const SPACES: &str = "        ";

pub(super) type Runs = [(i64, String)];

#[derive(Clone, Copy, Default)]
pub(super) struct Position {
    pub offset: usize,
    run: usize,
    byte: usize,
    column: usize,
}

#[derive(Clone, Copy)]
struct Chunk<'a> {
    start: Position,
    text: &'a str,
    ink: usize,
    tab: bool,
}

impl Chunk<'_> {
    fn advance(&self, from: Position, end: usize) -> Position {
        let span = from.offset - self.start.offset..end - self.start.offset;
        let (bytes, columns) = if self.tab {
            (usize::from(span.end == TAB - self.start.column), span.len())
        } else {
            (span.len(), self.text[span].chars().count())
        };
        Position {
            offset: end,
            byte: from.byte + bytes,
            column: (from.column + columns) % TAB,
            ..from
        }
    }
}

struct Chunks<'a> {
    runs: &'a Runs,
    next: Position,
    end: usize,
}

impl<'a> Chunks<'a> {
    fn new(runs: &'a Runs, next: Position, end: usize) -> Self {
        Self { runs, next, end }
    }
}

impl<'a> Iterator for Chunks<'a> {
    type Item = Chunk<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.next.offset >= self.end {
            return None;
        }
        let remaining = self.end - self.next.offset;
        loop {
            let (role, run) = self.runs.get(self.next.run)?;
            let rest = &run[self.next.byte..];
            if rest.is_empty() {
                self.next.run += 1;
                self.next.byte = 0;
                continue;
            }
            let tab = rest.starts_with('\t');
            let text = if tab {
                &SPACES[..(TAB - self.next.column).min(remaining)]
            } else {
                let prefix = &rest[..rest.floor_char_boundary(CHUNK_BYTES.min(remaining))];
                let end = prefix.find('\t').unwrap_or(prefix.len());
                &prefix[..end]
            };
            if text.is_empty() {
                return None;
            }
            let chunk = Chunk {
                start: self.next,
                text,
                ink: ink_index(*role),
                tab,
            };
            self.next = chunk.advance(self.next, self.next.offset + text.len());
            #[cfg(test)]
            note_bytes(text.len());
            return Some(chunk);
        }
    }
}

fn fragment_cells(fragment: &str) -> usize {
    // A cluster split across chunks gets the minimum of one cell only once.
    if fragment
        .chars()
        .all(|c| ('\u{300}'..='\u{36f}').contains(&c))
    {
        0
    } else {
        wrap_cells(fragment)
    }
}

pub(super) struct Skip {
    pub span: Range<Position>,
    pub width: usize,
}

impl Skip {
    pub fn omitted_at_least(&self) -> usize {
        self.span.end.offset - self.span.start.offset - CLUSTER_BYTES
    }
}

/// Visit whole graphemes from a confirmed boundary, jumping over indexed oversized clusters.
pub(super) fn walk_units(
    runs: &Runs,
    mut at: Position,
    skips: &[Skip],
    mut visit: impl FnMut(Range<Position>, usize, bool) -> ControlFlow<()>,
) -> ControlFlow<(), Position> {
    for skip in skips {
        walk_segment(runs, at, skip.span.start.offset, &mut visit)?;
        visit(skip.span.clone(), skip.width, false)?;
        at = skip.span.end;
    }
    walk_segment(runs, at, usize::MAX, visit)
}

fn walk_segment(
    runs: &Runs,
    at: Position,
    limit: usize,
    mut visit: impl FnMut(Range<Position>, usize, bool) -> ControlFlow<()>,
) -> ControlFlow<(), Position> {
    let (mut start, mut end, mut carried) = (at, at, 0);
    let mut previous: Option<Chunk<'_>> = None;
    let mut last_tab = None;
    for chunk in Chunks::new(runs, at, limit) {
        let offset = chunk.start.offset;
        let text = chunk.text;
        let prior = previous.map_or("", |chunk| chunk.text);
        // Reset at the last confirmed boundary so cross-chunk regional-indicator context is counted once.
        let base = start.offset;
        let mut cursor = GraphemeCursor::new(offset - base, usize::MAX, true);
        let mut context = previous.map(|previous| Context {
            previous,
            before: previous.start,
            base,
            runs,
            last_tab,
        });
        let mut provide = |cursor: &mut GraphemeCursor, before| {
            let Some(context) = &mut context else {
                unreachable!("grapheme context belongs to an earlier chunk");
            };
            context.provide(cursor, before);
        };
        if start.offset < offset {
            // Include the characters on both sides so the cursor applies the pair rules.
            let left = prior.chars().next_back().map_or(0, char::len_utf8);
            let right = text.chars().next().map_or(0, char::len_utf8);
            let mut bytes = [0; 8];
            bytes[..left].copy_from_slice(&prior.as_bytes()[prior.len() - left..]);
            bytes[left..left + right].copy_from_slice(&text.as_bytes()[..right]);
            let Ok(pair) = std::str::from_utf8(&bytes[..left + right]) else {
                unreachable!("both characters are valid UTF-8");
            };
            loop {
                match cursor.is_boundary(pair, offset - base - left) {
                    Ok(boundary) => {
                        if boundary {
                            let space = offset - start.offset == 1 && prior.ends_with(' ');
                            visit(start..end, carried.max(1), space)?;
                            start = end;
                            carried = 0;
                        }
                        break;
                    }
                    Err(GraphemeIncomplete::PreContext(before)) => provide(&mut cursor, before),
                    _ => unreachable!("the cursor is at the start of this chunk"),
                }
            }
        }
        let mut position = chunk.start;
        loop {
            match cursor.next_boundary(text, offset - base) {
                Ok(Some(boundary)) => {
                    let boundary = base + boundary;
                    let tail = &text[position.offset - offset..boundary - offset];
                    let width = if start.offset >= offset {
                        wrap_cells(tail)
                    } else {
                        (carried + fragment_cells(tail)).max(1)
                    };
                    let space = tail == " " && boundary - start.offset == 1;
                    position = chunk.advance(position, boundary);
                    visit(start..position, width, space)?;
                    start = position;
                    carried = 0;
                }
                Err(GraphemeIncomplete::NextChunk) => {
                    let part = &text[position.offset - offset..];
                    carried += fragment_cells(part);
                    end = chunk.advance(position, offset + text.len());
                    break;
                }
                Err(GraphemeIncomplete::PreContext(before)) => provide(&mut cursor, before),
                _ => unreachable!("the cursor walks contiguous chunks up to the end of the line"),
            }
        }
        previous = Some(chunk);
        if chunk.tab {
            last_tab = previous;
        }
    }
    if start.offset < end.offset {
        let space = end.offset - start.offset == 1
            && previous.is_some_and(|chunk| chunk.text.ends_with(' '));
        visit(start..end, carried.max(1), space)?;
    }
    ControlFlow::Continue(end)
}

// Read cursor context from the runs, carrying at most one tab because adjacent spaces break.
struct Context<'a> {
    previous: Chunk<'a>,
    before: Position,
    base: usize,
    runs: &'a Runs,
    last_tab: Option<Chunk<'a>>,
}

impl Context<'_> {
    fn provide(&mut self, cursor: &mut GraphemeCursor, before: usize) {
        let at = self.base + before;
        let previous = self.previous;
        if at >= previous.start.offset {
            self.before = previous.start;
            if at > previous.start.offset {
                self.feed(
                    cursor,
                    previous.start.offset,
                    &previous.text[..at - previous.start.offset],
                );
                return;
            }
        }

        debug_assert_eq!(self.before.offset, at);
        while self.before.byte == 0 {
            self.before.run -= 1;
            self.before.byte = self.runs[self.before.run].1.len();
        }
        let prefix = &self.runs[self.before.run].1[..self.before.byte];
        let from = prefix.ceil_char_boundary(prefix.len().saturating_sub(CHUNK_BYTES));
        let tail = &prefix[from..];
        let text = tail.rsplit_once('\t').map_or(tail, |(_, after)| after);
        if text.is_empty() {
            let Some(tab) = self.last_tab else {
                unreachable!("a tab in the context must have been expanded");
            };
            self.before = tab.start;
            self.feed(cursor, tab.start.offset, tab.text);
        } else {
            self.before.byte -= text.len();
            self.before.offset -= text.len();
            self.feed(cursor, self.before.offset, text);
        }
    }

    fn feed(&self, cursor: &mut GraphemeCursor, offset: usize, text: &str) {
        let from = self.base.max(offset);
        let text = &text[from - offset..];
        #[cfg(test)]
        note_bytes(text.len());
        cursor.provide_context(text, from - self.base);
    }
}

pub(super) struct WindowText {
    pub text: String,
    pub pieces: Vec<(usize, usize)>,
    pub gaps: Vec<(usize, usize)>,
    last_run: Option<usize>,
    omitted: usize,
}

impl WindowText {
    pub fn new(bytes: usize) -> Self {
        Self {
            text: String::with_capacity(bytes),
            pieces: Vec::new(),
            gaps: Vec::new(),
            last_run: None,
            omitted: 0,
        }
    }

    pub fn copy_row(&mut self, runs: &Runs, row: Range<Position>, skips: &[Skip]) -> Range<usize> {
        let from = self.text.len();
        let mut at = row.start;
        for skip in skips {
            self.copy_range(runs, at, skip.span.start.offset);
            let before = self.text.len();
            self.copy_range(
                runs,
                skip.span.start,
                skip.span.start.offset + CLUSTER_BYTES,
            );
            self.omitted +=
                skip.span.end.offset - skip.span.start.offset - (self.text.len() - before);
            self.gaps.push((self.text.len(), self.omitted));
            at = skip.span.end;
        }
        self.copy_range(runs, at, row.end.offset);
        from..self.text.len()
    }

    fn copy_range(&mut self, runs: &Runs, at: Position, end: usize) {
        for chunk in Chunks::new(runs, at, end) {
            let after_gap = self
                .gaps
                .last()
                .is_some_and(|&(at, _)| at == self.text.len());
            if after_gap || self.last_run != Some(chunk.start.run) {
                self.last_run = Some(chunk.start.run);
                self.pieces.push((chunk.ink, self.text.len()));
            }
            self.text.push_str(chunk.text);
        }
    }
}

#[cfg(test)]
thread_local! {
    static BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn note_bytes(bytes: usize) {
    BYTES.with(|count| count.set(count.get() + bytes));
}

#[cfg(test)]
pub(super) fn take_bytes() -> usize {
    BYTES.with(|count| count.replace(0))
}
