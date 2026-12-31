use super::{CHROME_ROWS, DrawnSurface, TerminalSize, cells, layout, render_rows};
use crate::tui::{keymap::Map, model::Model, prompts::write_caret, theme::Theme};
use std::io::{self, Write};
use std::sync::Arc;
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
    prev_full: String,
    force_full: bool,
    surface: DrawnSurface,
    slots_buf: Vec<Option<usize>>,
    last_slots: Arc<[Option<usize>]>,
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
            prev_full: String::new(),
            force_full: true,
            surface: DrawnSurface::Hidden,
            slots_buf: Vec::new(),
            last_slots: Arc::from([]),
        }
    }

    pub(crate) fn drawn_surface(&self) -> DrawnSurface { self.surface.clone() }
    #[cfg(test)]
    pub(crate) fn drawn_slots(&self) -> &[Option<usize>] { self.surface.slots() }
    pub fn invalidate(&mut self) {
        self.force_full = true;
        self.prev_rows.clear();
        self.prev_full.clear();
    }
    pub fn clear(&mut self) {
        self.surface = DrawnSurface::Hidden;
        self.slots_buf.clear();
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
            self.surface = DrawnSurface::Hidden;
            self.slots_buf.clear();
            self.out_buf.clear();
            self.out_buf.push_str(&layout::small_localized(
                columns,
                lines,
                input.theme,
                &input.m.i18n,
            ));
            write_caret(&mut self.out_buf, None, lines);
            return self.emit_full((columns, lines), writer);
        }

        prepare_rows(&mut self.curr_rows, lines);
        self.overlay_buf.clear();
        let (caret, meta) = render_rows(
            &input,
            true,
            &mut self.curr_rows,
            &mut self.overlay_buf,
            &mut self.slots_buf,
        );
        if self.last_slots.as_ref() != self.slots_buf.as_slice() {
            self.last_slots = Arc::from(self.slots_buf.as_slice());
        }
        self.surface = DrawnSurface::Visible {
            meta,
            slots: Arc::clone(&self.last_slots),
        };
        let routed = self.overlay_buf.is_empty()
            || route_overlay_rows(&self.overlay_buf, &mut self.curr_rows);
        self.out_buf.clear();
        if !routed {
            for row in &self.curr_rows {
                self.out_buf.push_str(row);
            }
            self.out_buf.push_str(&self.overlay_buf);
            write_caret(&mut self.out_buf, caret, lines);
            return self.emit_full((columns, lines), writer);
        }

        if self.force_full || self.size != (columns, lines) || self.prev_rows.len() != lines {
            for row in &self.curr_rows {
                self.out_buf.push_str(row);
            }
            write_caret(&mut self.out_buf, caret, lines);
            emit(&self.out_buf, writer)?;
            std::mem::swap(&mut self.prev_rows, &mut self.curr_rows);
            self.force_full = false;
            self.size = (columns, lines);
            self.prev_caret = caret;
            self.prev_full.clear();
            return Ok(true);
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

    fn emit_full(&mut self, size: (usize, usize), writer: &mut impl Write) -> io::Result<bool> {
        if !self.force_full && self.size == size && self.prev_full == self.out_buf {
            return Ok(false);
        }
        emit(&self.out_buf, writer)?;
        std::mem::swap(&mut self.prev_full, &mut self.out_buf);
        self.prev_rows.clear();
        self.size = size;
        self.prev_caret = None;
        self.force_full = false;
        Ok(true)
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
    let mut slots = Vec::new();
    let (caret, _) = render_rows(input, include_quicklook, &mut rows, &mut overlay, &mut slots);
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
    writer.write_all(SGR_RESET.as_bytes())?;
    writer.flush()?;
    Ok(true)
}

// Sample input: "\x1b[0;7m" returns ("0;7", b'm').
pub(super) fn parse_csi(text: &str) -> Option<(&str, u8)> {
    let body = text.strip_prefix("\x1b[")?;
    let end = body.bytes().position(|b| (0x40..=0x7e).contains(&b))?;
    Some((&body[..end], body.as_bytes()[end]))
}

// Sample input: "\x1b[12;5H" returns (row 12, length 7).
pub(super) fn parse_csi_h(text: &str) -> Option<(usize, usize)> {
    let (params, b'H') = parse_csi(text)? else {
        return None;
    };
    let row_str = params.split(';').next().unwrap_or("");
    let row = if row_str.is_empty() {
        1
    } else {
        row_str.parse::<usize>().ok()?
    };
    Some((row, params.len() + 3))
}

const SGR_RESET: &str = "\x1b[0m";

// Sample input: "\x1b[0;7m" clears the replay buffer and sets reverse video.
fn track_sgr(text: &str, style: &mut String) {
    let Some((args, b'm')) = parse_csi(text) else {
        return;
    };
    let mut params = args.split(';').map(|param| param.trim_start_matches('0'));
    let mut keep = false;
    while let Some(param) = params.next() {
        if param.is_empty() {
            style.clear();
            keep = false;
            continue;
        }
        keep = true;
        // Extended color components can be zero without resetting the style.
        if matches!(param, "38" | "48" | "58") {
            match params.next() {
                Some("2") => {
                    params.nth(2);
                }
                Some("5") => {
                    params.next();
                }
                _ => {}
            }
        }
    }
    let sequence = &text[..args.len() + 3];
    if keep && !style.ends_with(sequence) {
        style.push_str(sequence);
    }
}

// Sample input: "\x1b[5;9Hab\x1b[6;9Hcd" appends one chunk each to rows 5 and 6.
fn route_overlay_rows(overlay: &str, rows: &mut [String]) -> bool {
    let bytes = overlay.as_bytes();
    let mut segments: Vec<(usize, usize, usize)> = Vec::new();
    let mut pos = 0;
    let mut current: Option<(usize, usize)> = None;
    while pos < bytes.len() {
        if bytes[pos] == 0x1b
            && let Some((row, seq_len)) = parse_csi_h(&overlay[pos..]) {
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
        pos += 1;
    }
    let Some((last_row, start)) = current else {
        return false;
    };
    segments.push((last_row, start, overlay.len()));
    // Preserve the overlay's original rendition while making each routed row independent.
    let mut style = String::new();
    for (row_idx, start, end) in segments {
        let row = &mut rows[row_idx];
        let segment = &overlay[start..end];
        let has_incoming_style = !style.is_empty();
        if has_incoming_style {
            row.push_str(SGR_RESET);
            row.push_str(&style);
        }
        for (offset, _) in segment.match_indices('\x1b') {
            track_sgr(&segment[offset..], &mut style);
        }
        let has_outgoing_style = !style.is_empty();
        if !has_incoming_style && has_outgoing_style {
            row.push_str(SGR_RESET);
        }
        row.push_str(segment);
        if has_outgoing_style {
            row.push_str(SGR_RESET);
        }
    }
    true
}

#[cfg(test)]
#[test]
fn routed_segments_replay_style_and_resets_in_overlay_order() {
    let overlay = concat!(
        "\x1b[2;1H\x1b[0;7mA",
        "\x1b[1;1HB\x1b[38;2;0;0;0m",
        "\x1b[2;2HC\x1b[m",
        "\x1b[1;2HD\x1b[7;0m",
        "\x1b[2;3H\x1b[7mE\x1b[0m",
        "\x1b[2;4HF",
    );
    let mut rows = [String::new(), String::new()];
    assert!(route_overlay_rows(overlay, &mut rows));
    assert_eq!(
        rows[0],
        "\x1b[0m\x1b[0;7m\x1b[1;1HB\x1b[38;2;0;0;0m\x1b[0m\x1b[1;2HD\x1b[7;0m"
    );
    assert_eq!(
        rows[1],
        concat!(
            "\x1b[0m\x1b[2;1H\x1b[0;7mA\x1b[0m",
            "\x1b[0m\x1b[0;7m\x1b[38;2;0;0;0m\x1b[2;2HC\x1b[m",
            "\x1b[2;3H\x1b[7mE\x1b[0m\x1b[2;4HF",
        )
    );
}

#[cfg(test)]
#[path = "render_diff_tests.rs"]
mod tests;
