use super::{cells::{self, RowStyle}, layout, keymap::Map, model::Model, theme::Theme};
use std::fmt::Write as _;
use std::io;
#[cfg(test)]
use std::io::Write;
pub use super::cells::{clean, safe, text_width, fit};
pub use super::layout::{panes, BODY_ROW, CHROME_ROWS, body_height, preview_area, tab_layout};
#[path = "cards.rs"]
pub(super) mod cards;
#[path = "key_sheet.rs"]
pub(super) mod key_sheet;
#[path = "menu_layout.rs"]
pub(super) mod menu_layout;
#[path = "menu_run.rs"]
pub(super) mod menu_run;
#[path = "render_diff.rs"]
mod diff;
pub(crate) use diff::{DrawInput, DrawState, Screen};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum DrawnSurface {
    #[default]
    Hidden,
    Visible {
        cursor: bool,
        marked: bool,
        uncovered_slots: usize,
        pane_x_start: usize,
        pane_x_end: usize,
        delete: Option<(usize, usize)>,
        question: Option<usize>,
    },
}

impl DrawnSurface {
    pub(crate) fn cursor_drawn(self) -> bool {
        matches!(self, Self::Visible { cursor: true, .. })
    }

    pub(crate) fn marked_drawn(self) -> bool {
        matches!(self, Self::Visible { marked: true, .. })
    }

    pub(crate) fn uncovered_slots(self) -> usize {
        match self {
            Self::Hidden => 0,
            Self::Visible {
                uncovered_slots, ..
            } => uncovered_slots,
        }
    }

    pub(crate) fn contains_pane_x(self, x: usize) -> bool {
        matches!(
            self,
            Self::Visible {
                pane_x_start,
                pane_x_end,
                ..
            } if x >= pane_x_start && x < pane_x_end
        )
    }

    pub(crate) fn pane_width(self) -> usize {
        match self {
            Self::Hidden => 0,
            Self::Visible {
                pane_x_start,
                pane_x_end,
                ..
            } => pane_x_end.saturating_sub(pane_x_start),
        }
    }

    pub(crate) fn delete_painted(self, action_id: usize, token: usize) -> bool {
        matches!(
            self,
            Self::Visible {
                delete: Some((id, tok)),
                ..
            } if id == action_id && tok == token
        )
    }

    pub(crate) fn question_painted(self, question_id: usize) -> bool {
        matches!(
            self,
            Self::Visible {
                question: Some(id),
                ..
            } if id == question_id
        )
    }
}

#[cfg(test)]
pub fn bytes(n: usize) -> String { crate::i18n::Locale::default().format_size(n as u64) }
#[cfg(test)]
pub fn items(n: usize) -> String { super::words::items(&crate::i18n::test_catalogs::english(), n) }
#[cfg(test)]
pub fn grouped(n: usize) -> String { crate::i18n::Locale::default().format_count(n.min(i64::MAX as usize) as i64) }
// The terminal's size in cells.
pub struct TerminalSize {
    pub columns: usize,
    pub lines: usize,
}

pub(crate) fn draw(m: &Model, theme: &Theme, map: &Map, size: TerminalSize, elapsed: std::time::Duration,
    now: std::time::Instant, screen: &mut impl DrawState) -> io::Result<bool> {
    if m.find.waiting || m.find.cancelling { return Ok(false); }
    screen.draw_frame(DrawInput { m, theme, map, size, elapsed, now }, &mut io::stdout().lock())
}
#[cfg(test)]
pub(super) fn present(out: String, last: &mut String, writer: &mut impl Write) -> io::Result<bool> {
    if *last == out { return Ok(false); }
    let visual = cells::visual::frame_cow(&out);
    writer.write_all(visual.as_bytes())?;
    writer.write_all(b"\x1b[0m")?;
    writer.flush()?;
    *last = out;
    Ok(true)
}
#[cfg(test)]
pub(super) fn frame(m: &Model, theme: &Theme, map: &Map, columns: usize, lines: usize, elapsed: std::time::Duration) -> String {
    frame_at(m, theme, map, columns, lines, elapsed, std::time::Instant::now())
}
#[cfg(test)]
pub(super) fn frame_at(m: &Model, theme: &Theme, map: &Map, columns: usize, lines: usize,
    elapsed: std::time::Duration, now: std::time::Instant) -> String {
    diff::build_full(&DrawInput { m, theme, map, size: TerminalSize { columns, lines }, elapsed, now }, false)
}
pub(super) fn render_rows(
    input: &DrawInput<'_>,
    include_quicklook: bool,
    rows: &mut [String],
    overlay: &mut String,
) -> (Option<usize>, DrawnSurface) {
    let DrawInput { m, theme, map, size: TerminalSize { columns, lines }, elapsed, now } = *input;
    // A card or the keys sheet is the one lit surface: everything behind it draws in the scrim's inks.
    let quicklook = include_quicklook && m.quicklook;
    let lit = if quicklook { theme.dim.as_deref().unwrap_or(theme) } else { theme };
    let base_theme = if quicklook || m.sheet || m.places.is_open() || m.deletion.is_some() || m.printing.card.is_some() || m.converting.card.is_some() || m.combining.card.is_some() {
        theme.dim.as_deref().unwrap_or(theme)
    } else {
        theme
    };
    let (left, middle, right) = panes(columns, m.preview_visible);
    let body = body_height(lines);
    let base = base_theme.base();
    let visible = m.visible();
    let previewed = m.preview_visible && super::prompts::previewed(m);
    let row_height = super::contents::row_height(m);
    let focused = layout::focused(m);
    let rtl = layout::rtl(m);
    let hides_parent = super::trashview::hides(m);
    let marks = m.marks();
    let empty_shown = super::empty::shown(m, columns, lines);
    let trash_error = super::trashview::listing_error(m).map(|error| cells::words(error, middle));
    let left_col = layout::visual_start(m, 0, left) + 1;
    let left_sep_col = layout::visual_start(m, left, 1) + 1;
    let middle_col = layout::visual_start(m, left + 1, middle) + 1;
    let right_sep_col = layout::visual_start(m, left + middle + 1, 1) + 1;
    let right_col = layout::visual_start(m, left + middle + 2, right) + 1;
    let thumb = layout::thumb(m, body, now);
    let thumb_col = layout::visual_start(m, left + middle + usize::from(m.preview_visible), 1) + 1;
    let blank_left = " ".repeat(left);
    let error = m.error_rows(columns.saturating_sub(2), body);

    rows[0].push_str("\x1b[H");
    rows[0].push_str(&layout::header(m, base_theme, columns));
    rows[1].push_str("\x1b[2;1H");
    rows[1].push_str(&base);
    rows[1].push_str(&layout::rule_for(m, columns, false, base_theme));

    for y in 0..body {
        let term_row = y + BODY_ROW;
        let line = &mut rows[y + 2];
        let _ = write!(line, "\x1b[{term_row};{left_col}H{base}");
        if let Some(parent) = m.parents.get(y).filter(|_| !hides_parent) {
            let current = m.path.file_name().is_some_and(|name| name == parent.name.as_str());
            line.push_str(&cells::row(parent, left, None, marks, RowStyle { cursor: current, quiet: true, parent: true, rtl, ..Default::default() }, base_theme, ""));
        } else {
            line.push_str(&blank_left);
        }
        let _ = write!(line, "\x1b[{term_row};{left_sep_col}H{}\u{2502}{base}\x1b[{term_row};{middle_col}H", base_theme.border);
        if let Some((index, entry)) = visible.get(y / row_height).filter(|_| y / row_height < body / row_height).and_then(|index| m.rows.get(index).map(|entry| (*index, entry))) {
            let marked = m.selected.contains(&index);
            let fuzzy = m.fuzzy_jump.matches(index);
            let style = RowStyle { cursor: index == m.cursor, focused, marked, dimmed: entry.mode == 0, rtl, fuzzy, ..Default::default() };
            if row_height == 2 && y % 2 == 1 {
                line.push_str(&contents_line(m, index, middle, style, base_theme));
            } else {
                let query = if !m.filter.is_empty() { &m.filter } else if fuzzy { m.fuzzy_jump.query() } else if row_height == 1 { &m.search_query } else { "" };
                if row_height == 2 {
                    line.push_str(&contents_row(m, entry, middle, &super::trashview::detail(m, index, entry), style, base_theme));
                } else {
                    line.push_str(&cells::row(entry, middle, Some(&super::trashview::detail(m, index, entry)), marks, style, base_theme, query));
                }
            }
        } else if let Some(error) = &trash_error {
            let text = y.checked_sub(body.saturating_sub(error.len()) / 2).and_then(|row| error.get(row));
            line.push_str(&base_theme.error);
            line.push_str(&cells::centered(text.map_or("", String::as_str), middle));
        } else if !m.search.is_empty() && !m.searching && m.total == 0 {
            line.push_str(&base_theme.meta);
            line.push_str(&super::empty::no_match(y, body, middle, marks, &m.prompts.i18n.tr_args("filter.nothing", &[&m.search_query])));
        } else if empty_shown {
            line.push_str(&base_theme.meta);
            line.push_str(&super::empty::localized(y, body, middle, marks, now.saturating_duration_since(m.empty_at), &m.i18n));
        } else if !m.filter.is_empty() && visible.is_empty() {
            line.push_str(&base_theme.meta);
            line.push_str(&super::empty::no_match(y, body, middle, marks, &m.prompts.i18n.tr_args("filter.nothing", &[&m.filter])));
        } else {
            line.push_str(&fit(&if m.pending.is_some() && y == body / 2 { m.i18n.tr("preview.loading") } else { String::new() }, middle));
        }
        line.push_str(&base);
        if m.preview_visible {
            let _ = write!(line, "\x1b[{term_row};{right_sep_col}H{}\u{2502}{base}\x1b[{term_row};{right_col}H", base_theme.border);
            line.push_str(&super::pane::preview_row(m, y, right, body, base_theme, previewed));
        }
        if let Some((top, height)) = thumb
            && y >= top && y < top + height {
                let _ = write!(line, "\x1b[{term_row};{thumb_col}H{}\u{2503}{base}", base_theme.frame);
            }
    }
    let jump_occluded = super::jump::draw(m, base_theme, columns, lines, rows);
    let error_theme = if quicklook { theme } else { base_theme };
    let error_base = error_theme.base();
    for (at, text) in error.iter().enumerate() {
        let y = body - error.len() + at;
        rows[y + 2] = format!("\x1b[{};1H{error_base} {}{}{error_base} ", y + BODY_ROW, error_theme.error, fit(text, columns.saturating_sub(2)));
    }
    let rule = if jump_occluded > 0 || !error.is_empty() { layout::plain_rule(columns, base_theme) } else { layout::rule_for(m, columns, true, base_theme) };
    let _ = write!(rows[lines - 2], "\x1b[{};1H{base}{rule}", lines - 1);
    let (status, caret) = super::prompts::status(m, base_theme, columns.saturating_sub(2), elapsed);
    let _ = write!(rows[lines - 1], "\x1b[{lines};1H{base} {status}{base} ");
    if m.properties.is_some() { cards::draw_properties(overlay, m, lit); }
    else if m.sheet { key_sheet::draw(overlay, m, lit, map); }
    else if m.places.is_open() { super::places::draw(overlay, m, lit); }
    if m.menu { menu_layout::draw(overlay, m, lit, map); }
    if m.combining.card.is_some() { super::combine::draw(overlay, m, lit); }
    if m.converting.card.is_some() { super::convert::draw(overlay, m, lit); }
    if m.printing.card.is_some() { super::print::draw(overlay, m, lit); }
    if m.deletion.is_some() { cards::draw_delete(overlay, m, lit); }
    if quicklook {
        overlay.push_str(&super::look::card(m, theme, columns));
        // The error goes away by itself, so its rows are drawn once more, over the card.
        overlay.extend(rows[body + 2 - error.len()..body + 2].iter().map(String::as_str));
    }
    let visible_body = if overlay.is_empty() {
        body.saturating_sub(error.len().max(jump_occluded))
    } else {
        0
    };
    let uncovered_slots = (body / row_height).min(visible_body.div_ceil(row_height));
    let pad = if row_height == 2 {
        contents_gutter(m).saturating_sub(3)
    } else {
        0
    };
    let mut drew_cursor = false;
    let mut drew_marked = false;
    for &index in visible.iter().take(uncovered_slots) {
        if m.rows
            .get(&index)
            .is_some_and(|entry| row_name_identifiable(m, index, entry, middle, pad))
        {
            if index == m.cursor {
                drew_cursor = true;
            }
            if m.selected.contains(&index) {
                drew_marked = true;
            }
        }
    }
    let surface = DrawnSurface::Visible {
        cursor: drew_cursor,
        marked: drew_marked,
        uncovered_slots,
        pane_x_start: middle_col,
        pane_x_end: middle_col.saturating_add(middle),
        delete: (!quicklook)
            .then(|| m.deletion.as_ref().map(|d| (m.action_id, d.token)))
            .flatten(),
        question: m.prompts.question.as_ref().map(|q| q.id),
    };
    (caret, surface)
}
pub(crate) fn row_name_pad(m: &Model, row_height: usize) -> usize {
    if row_height == 2 {
        contents_gutter(m).saturating_sub(3)
    } else {
        0
    }
}
// Matches cells::row width math so narrow panes that render zero filename characters never certify a row.
pub(crate) fn row_name_identifiable(
    m: &Model,
    index: usize,
    entry: &super::model::Row,
    columns: usize,
    pad: usize,
) -> bool {
    let name_width = if columns == 0 || columns == 4 {
        0
    } else if columns < 4 {
        columns - 1
    } else {
        let size_width = (columns >= 6)
            .then(|| super::trashview::detail(m, index, entry))
            .filter(|s| !s.is_empty())
            .map(|s| text_width(&s))
            .filter(|&w| w + 6 <= columns);
        columns - 3 - size_width.map_or(1, |w| w + 3)
    };
    if name_width <= pad {
        return false;
    }
    let available = name_width - pad;
    let shown = entry.shown();
    let leaf = if columns < 4 {
        shown.as_ref()
    } else {
        shown.rsplit_once('/').map_or(shown.as_ref(), |(_, leaf)| leaf)
    };
    let mut chars = cells::characters(leaf).filter(|&(_, w)| w > 0);
    let Some((_, first_w)) = chars.next() else {
        return false;
    };
    if chars.next().is_none() {
        return first_w <= available;
    }
    text_width(leaf) <= available || first_w < available
}
fn contents_gutter(m: &Model) -> usize {
    m.find.matches.values().map(|hit| text_width(&m.prompts.i18n.locale().format_count(hit.line_no as i64)) + 1).max().unwrap_or(3).max(3)
}
fn contents_line(m: &Model, index: usize, columns: usize, style: RowStyle, theme: &Theme) -> String {
    let Some(hit) = m.find.matches.get(&index) else { return fit("", columns); };
    let fill = if style.cursor { if style.focused { &theme.cursor } else { &theme.selected } }
        else if style.marked { &theme.marked } else { &theme.background };
    let reset = format!("\x1b[0m{fill}{}{}", theme.meta, theme.depth.row_attribute(style.cursor, style.marked));
    let number = m.prompts.i18n.locale().format_count(hit.line_no as i64);
    let gutter = contents_gutter(m).min(columns);
    let prefix = format!("{}{} ", " ".repeat(gutter.saturating_sub(text_width(&number) + 1)), number);
    let line = cells::ellipsis(&hit.line, columns.saturating_sub(gutter));
    let query = m.find.active.as_ref().map_or("", |q| q.query.as_str());
    let mut out = format!("{reset}{}", fit(&prefix, gutter));
    let matched = (!query.is_empty()).then(|| hit.line.find(query)).flatten()
        .map(|start| clean(&hit.line[..start]).len()).filter(|start| line.get(*start..).is_some_and(|tail| tail.starts_with(query)));
    if let Some(start) = matched {
        let end = start + query.len();
        out.push_str(&line[..start]);
        out.push_str(theme.match_ink(style.cursor || style.marked));
        out.push_str(&line[start..end]);
        out.push_str(&reset);
        out.push_str(&line[end..]);
    } else { out.push_str(&line); }
    out.push_str(&theme.base());
    out
}
fn contents_row(m: &Model, entry: &super::model::Row, columns: usize, size: &str, style: RowStyle, theme: &Theme) -> String {
    let pad = contents_gutter(m).saturating_sub(3);
    let mut entry = entry.clone();
    let (folder, leaf) = entry.name.rsplit_once('/').unwrap_or(("", &entry.name));
    entry.name = format!("{}{}{}", if folder.is_empty() { String::new() } else { format!("{folder}/") }, " ".repeat(pad), leaf);
    cells::row(&entry, columns, Some(size), m.marks(), style, theme, "")
}
#[cfg(test)]
pub(super) fn selection_line(m: &Model, y: usize, _columns: usize) -> String {
    selection_spans(m, y).into_iter().map(|(_, text)| text).collect()
}
// The selection list's count and size lines as typed runs; loaded rows draw through cells::row instead.
pub(super) fn selection_spans(m: &Model, y: usize) -> Vec<super::words::title::Span> {
    use super::words::Text;
    let count = |key, count| Text::Plural(key, count, vec![]).spans(&m.i18n);
    if y == 0 { return count("tui.frame.selected", m.selected.len()); }
    if y == 1 { return layout::selection_bytes(m).map(|total| super::words::args("tui.frame.combined", vec![Text::Size(total)]).spans(&m.i18n)).unwrap_or_default(); }
    if y < 3 { return Vec::new(); }
    if y == m.selected_rows.len() + 3 && m.selected_rows.len() < m.selected.len() { return count("tui.frame.outside", m.selected.len() - m.selected_rows.len()); }
    Vec::new()
}
#[cfg(test)]
#[path = "render_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "frame_tests.rs"]
pub(crate) mod frame_tests;

#[cfg(test)]
#[path = "jobrender_tests.rs"]
mod jobrender_tests;

#[cfg(test)]
#[path = "terminal_size_tests.rs"]
mod terminal_size_tests;
