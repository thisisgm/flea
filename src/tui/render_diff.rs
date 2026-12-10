use super::{cells, layout, render_rows, TerminalSize, CHROME_ROWS};
use crate::tui::{keymap::Map, model::Model, prompts::write_caret, theme::Theme};
use std::io::{self, Write};
use std::time::{Duration, Instant};

// Frame inputs bundled once so draw helpers avoid repeated long signatures.
pub(crate) struct DrawInput<'a> {
    pub m: &'a Model,
    pub theme: &'a Theme,
    pub map: &'a Map,
    pub size: TerminalSize,
    pub elapsed: Duration,
    pub now: Instant,
}

// Shared frame state hook so stage workers can invalidate and draw() accepts Screen or test String buffers.
pub(crate) trait DrawState {
    fn invalidate(&mut self);
    fn draw_frame(&mut self, input: DrawInput<'_>, writer: &mut impl Write) -> io::Result<bool>;
}

impl DrawState for String {
    fn invalidate(&mut self) {
        self.clear();
    }

    fn draw_frame(&mut self, input: DrawInput<'_>, writer: &mut impl Write) -> io::Result<bool> {
        let out = build_full(&input, true);
        if *self == out {
            return Ok(false);
        }
        emit(&out, writer)?;
        *self = out;
        Ok(true)
    }
}

// Reusable per-row frame buffer that emits only changed terminal rows between frames.
pub struct Screen {
    size: (usize, usize),
    prev_rows: Vec<String>,
    curr_rows: Vec<String>,
    overlay_buf: String,
    out_buf: String,
    prev_caret: Option<usize>,
    small: Option<String>,
    force_full: bool,
}

impl Default for Screen {
    fn default() -> Self {
        Self::new()
    }
}

impl Screen {
    pub fn new() -> Self {
        Self {
            size: (0, 0),
            prev_rows: Vec::new(),
            curr_rows: Vec::new(),
            overlay_buf: String::new(),
            out_buf: String::new(),
            prev_caret: None,
            small: None,
            force_full: true,
        }
    }

    pub fn invalidate(&mut self) {
        self.force_full = true;
        self.prev_rows.clear();
        self.small = None;
    }

    pub fn clear(&mut self) {
        self.invalidate();
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_to(
        &mut self,
        m: &Model,
        theme: &Theme,
        map: &Map,
        size: TerminalSize,
        elapsed: Duration,
        now: Instant,
        writer: &mut impl Write,
    ) -> io::Result<bool> {
        self.draw_input(
            DrawInput {
                m,
                theme,
                map,
                size,
                elapsed,
                now,
            },
            writer,
        )
    }

    pub(crate) fn draw_input(
        &mut self,
        input: DrawInput<'_>,
        writer: &mut impl Write,
    ) -> io::Result<bool> {
        let TerminalSize { columns, lines } = input.size;
        if columns < 12 || lines <= CHROME_ROWS {
            self.out_buf.clear();
            self.out_buf.push_str(&layout::small_localized(
                columns,
                lines,
                input.theme,
                &input.m.i18n,
            ));
            write_caret(&mut self.out_buf, None, lines);
            if !self.force_full
                && self.size == (columns, lines)
                && self.small.as_deref() == Some(self.out_buf.as_str())
            {
                return Ok(false);
            }
            self.prev_rows.clear();
            self.size = (columns, lines);
            self.small = Some(self.out_buf.clone());
            self.prev_caret = None;
            self.force_full = false;
            return emit(&self.out_buf, writer);
        }

        prepare_rows(&mut self.curr_rows, lines);
        self.overlay_buf.clear();
        let caret = render_rows(
            &input,
            true,
            &mut self.curr_rows,
            &mut self.overlay_buf,
        );
        let routed = self.overlay_buf.is_empty()
            || route_overlay_rows(&self.overlay_buf, &mut self.curr_rows);
        let full = self.force_full
            || !routed
            || self.size != (columns, lines)
            || self.prev_rows.len() != lines;

        self.out_buf.clear();
        if full {
            self.prev_rows.resize_with(lines, String::new);
            for r in 0..lines {
                self.out_buf.push_str(&self.curr_rows[r]);
                std::mem::swap(&mut self.prev_rows[r], &mut self.curr_rows[r]);
            }
            if !routed {
                self.out_buf.push_str(&self.overlay_buf);
                self.force_full = true;
            } else {
                self.force_full = false;
            }
            write_caret(&mut self.out_buf, caret, lines);
            self.size = (columns, lines);
            self.prev_caret = caret;
            self.small = None;
            return emit(&self.out_buf, writer);
        }

        let mut any_row = false;
        for r in 0..lines {
            if self.curr_rows[r] != self.prev_rows[r] {
                self.out_buf.push_str(&self.curr_rows[r]);
                std::mem::swap(&mut self.prev_rows[r], &mut self.curr_rows[r]);
                any_row = true;
            }
        }
        if !any_row && caret == self.prev_caret {
            return Ok(false);
        }
        write_caret(&mut self.out_buf, caret, lines);
        self.prev_caret = caret;
        emit(&self.out_buf, writer)
    }
}

impl DrawState for Screen {
    fn invalidate(&mut self) {
        Screen::invalidate(self);
    }

    fn draw_frame(&mut self, input: DrawInput<'_>, writer: &mut impl Write) -> io::Result<bool> {
        self.draw_input(input, writer)
    }
}

pub(super) fn build_full(input: &DrawInput<'_>, include_quicklook: bool) -> String {
    let TerminalSize { columns, lines } = input.size;
    if columns < 12 || lines <= CHROME_ROWS {
        let mut out = layout::small_localized(columns, lines, input.theme, &input.m.i18n);
        write_caret(&mut out, None, lines);
        return out;
    }
    let mut rows = vec![String::new(); lines];
    let mut overlay = String::new();
    let caret = render_rows(input, include_quicklook, &mut rows, &mut overlay);
    let cap: usize = rows.iter().map(String::len).sum::<usize>() + overlay.len() + 32;
    let mut out = String::with_capacity(cap);
    for row in &rows {
        out.push_str(row);
    }
    out.push_str(&overlay);
    write_caret(&mut out, caret, lines);
    out
}

fn prepare_rows(rows: &mut Vec<String>, lines: usize) {
    if rows.len() < lines {
        rows.resize_with(lines, String::new);
    } else {
        rows.truncate(lines);
    }
    for row in rows.iter_mut() {
        row.clear();
    }
}

fn emit(frame: &str, writer: &mut impl Write) -> io::Result<bool> {
    let visual = cells::visual::frame_cow(frame);
    writer.write_all(visual.as_bytes())?;
    writer.write_all(b"\x1b[0m")?;
    writer.flush()?;
    Ok(true)
}

// Parse CSI H at the start of `text`, returning (1-based row, byte length of sequence).
fn parse_csi_h(text: &str) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    if bytes.len() < 3 || bytes[0] != 0x1b || bytes[1] != b'[' {
        return None;
    }
    let mut i = 2;
    while i < bytes.len() {
        let b = bytes[i];
        if (0x40..=0x7e).contains(&b) {
            if b != b'H' {
                return None;
            }
            let params = &text[2..i];
            let row_str = params.split(';').next().unwrap_or("");
            let row = if row_str.is_empty() {
                1
            } else {
                row_str.parse::<usize>().ok()?
            };
            return Some((row, i + 1));
        }
        i += 1;
    }
    None
}

// Split cursor-positioned overlay chunks onto their owning row buffers so overlay open/move/close diffs cleanly.
fn route_overlay_rows(overlay: &str, rows: &mut [String]) -> bool {
    let bytes = overlay.as_bytes();
    let mut segments: Vec<(usize, usize, usize)> = Vec::new();
    let mut pos = 0;
    let mut current: Option<(usize, usize)> = None;
    while pos < bytes.len() {
        if bytes[pos] == 0x1b {
            if let Some((row, seq_len)) = parse_csi_h(&overlay[pos..]) {
                if row == 0 || row > rows.len() {
                    return false;
                }
                if let Some((prev_row, start)) = current {
                    segments.push((prev_row, start, pos));
                } else if pos != 0 {
                    return false;
                }
                current = Some((row - 1, pos));
                pos += seq_len;
                continue;
            }
        }
        pos += 1;
    }
    let Some((last_row, start)) = current else {
        return false;
    };
    segments.push((last_row, start, overlay.len()));
    for (row_idx, start, end) in segments {
        rows[row_idx].push_str(&overlay[start..end]);
    }
    true
}

#[cfg(test)]
#[path = "render_diff_tests.rs"]
mod tests;
