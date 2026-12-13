//! Seekable slices of the original runs and their virtual tab fills.
use super::super::shape::ink_index;
use crate::row::unit_cells;
use flea::ui_logic_doc_preview::code::TAB;
use std::ops::{ControlFlow, Range};
use unicode_segmentation::{GraphemeCursor, GraphemeIncomplete};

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
            (usize::from(span.end == self.text.len()), span.len())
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
}

impl<'a> Chunks<'a> {
    fn new(runs: &'a Runs, next: Position) -> Self {
        Self { runs, next }
    }
}

impl<'a> Iterator for Chunks<'a> {
    type Item = Chunk<'a>;

    fn next(&mut self) -> Option<Self::Item> {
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
                &SPACES[..TAB - self.next.column]
            } else {
                let prefix = &rest[..rest.floor_char_boundary(CHUNK_BYTES)];
                let end = prefix.find('\t').unwrap_or(prefix.len());
                &prefix[..end]
            };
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
        unit_cells(fragment)
    }
}

/// Visit whole graphemes from a confirmed boundary, stopping as soon as the caller has its rows.
pub(super) fn walk_units(
    runs: &Runs,
    at: Position,
    mut visit: impl FnMut(Range<Position>, usize, bool) -> ControlFlow<()>,
) -> ControlFlow<(), Position> {
    let (mut start, mut end, mut carried) = (at, at, 0);
    let mut history: Vec<(usize, &str)> = Vec::new();
    for chunk in Chunks::new(runs, at) {
        let offset = chunk.start.offset;
        let text = chunk.text;
        let previous = history.last().map_or("", |&(_, text)| text);
        // Reset at the last confirmed boundary so cross-chunk regional-indicator context is counted once.
        let base = start.offset;
        let mut cursor = GraphemeCursor::new(offset - base, usize::MAX, true);
        let mut context_at = history.len();
        let mut last = offset;
        let mut context = |cursor: &mut GraphemeCursor, before| {
            let at = base + before;
            if at > last {
                context_at = history.len();
            }
            last = at;
            // The cursor asks backward through the open cluster; keep the original chunks to avoid rescanning it.
            while context_at > 0 && history[context_at - 1].0 >= at {
                context_at -= 1;
            }
            let Some(index) = context_at.checked_sub(1) else {
                unreachable!("grapheme context belongs to an earlier chunk");
            };
            let (chunk_at, prior) = history[index];
            let from = base.max(chunk_at);
            cursor.provide_context(&prior[from - chunk_at..at - chunk_at], from - base);
        };
        if start.offset < offset {
            // Include the characters on both sides so the cursor applies the pair rules.
            let left = previous.chars().next_back().map_or(0, char::len_utf8);
            let right = text.chars().next().map_or(0, char::len_utf8);
            let mut bytes = [0; 8];
            bytes[..left].copy_from_slice(&previous.as_bytes()[previous.len() - left..]);
            bytes[left..left + right].copy_from_slice(&text.as_bytes()[..right]);
            let Ok(pair) = std::str::from_utf8(&bytes[..left + right]) else {
                unreachable!("both characters are valid UTF-8");
            };
            loop {
                match cursor.is_boundary(pair, offset - base - left) {
                    Ok(boundary) => {
                        if boundary {
                            let space = offset - start.offset == 1 && previous.ends_with(' ');
                            visit(start..end, carried.max(1), space)?;
                            start = end;
                            carried = 0;
                        }
                        break;
                    }
                    Err(GraphemeIncomplete::PreContext(before)) => context(&mut cursor, before),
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
                        unit_cells(tail)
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
                Err(GraphemeIncomplete::PreContext(before)) => context(&mut cursor, before),
                _ => unreachable!("the cursor walks contiguous chunks up to the end of the line"),
            }
        }
        if start.offset >= offset {
            history.clear();
        }
        history.push((offset, text));
    }
    if start.offset < end.offset {
        let space = end.offset - start.offset == 1
            && history.last().is_some_and(|&(_, text)| text.ends_with(' '));
        visit(start..end, carried.max(1), space)?;
    }
    ControlFlow::Continue(end)
}

pub(super) fn copy_row(
    runs: &Runs,
    row: Range<Position>,
    budget: usize,
    text: &mut String,
    pieces: &mut Vec<(usize, usize)>,
    last_run: &mut Option<usize>,
) {
    let end = row.end.offset.min(row.start.offset.saturating_add(budget));
    let mut chunks = Chunks::new(runs, row.start);
    while chunks.next.offset < end {
        let Some(chunk) = chunks.next() else { break };
        let count = chunk.text.floor_char_boundary(end - chunk.start.offset);
        if count != 0 {
            if *last_run != Some(chunk.start.run) {
                *last_run = Some(chunk.start.run);
                pieces.push((chunk.ink, text.len()));
            }
            text.push_str(&chunk.text[..count]);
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
