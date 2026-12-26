//! Rendering and hit-testing for the TUI Places & Favorites overlay card.
use super::{Entry, Picker, Row, Section, Target};
use crate::tui::{
    cells::{clean, ellipsis, fit, isolate, text_width, Run},
    layout::CHROME_ROWS,
    model::Model,
    render::cards::{self, Card},
    theme::Theme,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    Home,
    Folder,
    Download,
    Documents,
    Pictures,
    Videos,
    Music,
    Projects,
    Trash,
    Favorite,
    Network,
    Drive,
}

const MIN_WIDTH: usize = 36;
const MAX_WIDTH: usize = 68;
const DETAIL_MIN_CONTENT: usize = 28;
const DETAIL_GAP: usize = 2;

pub fn build_rows(entries: &[Entry]) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut last_section: Option<Section> = None;
    for (index, entry) in entries.iter().enumerate() {
        if last_section != Some(entry.section) {
            if last_section.is_some() {
                rows.push(Row::Gap);
            }
            rows.push(Row::Heading(entry.section.heading_key()));
            last_section = Some(entry.section);
        }
        rows.push(Row::Entry(index));
    }
    rows
}

pub fn visible_top(picker: &Picker, shown: usize) -> usize {
    scroll_top(picker, shown, false)
}

pub fn revealed_top(picker: &Picker, shown: usize) -> usize {
    scroll_top(picker, shown, true)
}

fn scroll_top(picker: &Picker, shown: usize, show_heading: bool) -> usize {
    if shown == 0 || picker.rows.is_empty() {
        return 0;
    }
    let max_top = picker.rows.len().saturating_sub(shown);
    let mut top = picker.top.min(max_top);
    let Some(row_at) = picker
        .rows
        .iter()
        .position(|row| *row == Row::Entry(picker.cursor))
    else {
        return top;
    };
    // Keep a section heading visible when navigating onto its first entry, without shifting under a pointer hover.
    let anchor = if show_heading
        && shown > 1
        && row_at > 0
        && matches!(picker.rows.get(row_at - 1), Some(Row::Heading(_)))
    {
        row_at - 1
    } else {
        row_at
    };
    if anchor < top {
        top = anchor;
    } else if row_at >= top + shown {
        top = row_at + 1 - shown;
    }
    top.min(max_top)
}

pub fn card(m: &Model, picker: &Picker) -> Card {
    let title = m.i18n.tr("places.heading.places");
    let esc = m.i18n.tr("card.esc");
    let header_need = text_width(&title) + 2 + text_width(&esc);
    let marks = m.marks();
    let row_need = picker
        .rows
        .iter()
        .map(|row| match row {
            Row::Heading(key) => text_width(&m.heading(key)),
            Row::Gap => 0,
            Row::Entry(index) => picker.entries.get(*index).map_or(0, |entry| {
                let mark_w = if marks { 2 } else { 0 };
                let label = clean(&entry_label(m, entry));
                let detail = clean(&entry.detail);
                let label_w = text_width(&label);
                let detail_w = if detail.is_empty() || detail == label {
                    0
                } else {
                    DETAIL_GAP + text_width(&detail)
                };
                1 + mark_w + label_w + detail_w + 1
            }),
        })
        .max()
        .unwrap_or(0);
    let need = row_need.max(header_need).clamp(MIN_WIDTH, MAX_WIDTH);
    let lines = m.height + CHROME_ROWS;
    let mut layout = cards::layout(m.columns, lines, need, picker.rows.len(), &[], picker.top);
    layout.top = visible_top(picker, layout.shown);
    cards::direction(m, layout)
}

pub fn draw(out: &mut String, m: &Model, theme: &Theme) {
    let Some(picker) = m.places.picker() else {
        return;
    };
    let card = card(m, picker);
    let title = m.i18n.tr("places.heading.places");
    cards::frame(out, m, theme, &card, &title);
    let content = card.content();
    if card.shown == 0 || content == 0 {
        return;
    }
    let base = theme.base();
    let marks = m.marks();
    let rtl = cards::rtl(m);
    for (offset, row) in picker
        .rows
        .iter()
        .skip(card.top)
        .take(card.shown)
        .enumerate()
    {
        let term_y = card.y + 4 + offset;
        let left_x = card.left() + 1;
        match row {
            Row::Gap => {}
            Row::Heading(key) => {
                let heading = m.heading(key);
                let text = cards::field_text(m, &heading, content);
                out.push_str(&format!(
                    "\x1b[{term_y};{left_x}H{base}{}{text}{base}",
                    theme.meta
                ));
            }
            Row::Entry(index) => {
                let Some(entry) = picker.entries.get(*index) else {
                    continue;
                };
                let selected = *index == picker.cursor;
                let line = format_entry(m, entry, selected, content, marks, rtl, theme);
                out.push_str(&format!("\x1b[{term_y};{left_x}H{line}{base}"));
            }
        }
    }
}

pub fn hit_entry(m: &Model, picker: &Picker, x: usize, y: usize) -> Option<usize> {
    let card = card(m, picker);
    if !card.contains(x, y) || card.shown == 0 {
        return None;
    }
    let first_y = card.y + 4;
    if y < first_y || y >= first_y + card.shown {
        return None;
    }
    let row_index = card.top + (y - first_y);
    match picker.rows.get(row_index) {
        Some(Row::Entry(index)) => Some(*index),
        _ => None,
    }
}

fn format_entry(
    m: &Model,
    entry: &Entry,
    selected: bool,
    width: usize,
    marks: bool,
    rtl: bool,
    theme: &Theme,
) -> String {
    let unavailable = matches!(entry.target, Target::Invalid { .. } | Target::Network(_));
    let (reset, edge) = if selected {
        let attr = theme.depth.row_attribute(true, false);
        let reset = format!("\x1b[0m{}{}{attr}", theme.cursor, theme.foreground);
        let edge = if theme.depth.reverses() {
            " ".into()
        } else {
            format!("{}▎", theme.accent)
        };
        (reset, edge)
    } else {
        (theme.base(), " ".into())
    };
    let label_ink = if selected {
        &theme.foreground
    } else if unavailable {
        &theme.muted
    } else {
        &theme.foreground
    };
    let detail_ink = if selected {
        &theme.foreground
    } else {
        &theme.muted
    };
    let inner = width.saturating_sub(2);
    if inner == 0 {
        return format!("{reset}{}", fit("", width));
    }
    let prefix = if marks && inner >= 3 {
        if rtl {
            format!(" {}", glyph_str(entry.glyph))
        } else {
            format!("{} ", glyph_str(entry.glyph))
        }
    } else {
        String::new()
    };
    let prefix_w = text_width(&prefix);
    let room = inner.saturating_sub(prefix_w);
    let label_raw = clean(&entry_label(m, entry));
    let detail_raw = clean(&entry.detail);
    let show_detail = width >= DETAIL_MIN_CONTENT
        && !detail_raw.is_empty()
        && detail_raw != label_raw
        && room >= 12;
    let body = if show_detail {
        let detail_cap = (room / 2).max(8).min(room.saturating_sub(DETAIL_GAP + 4));
        let detail_fit = clamp_text(&detail_raw, detail_cap);
        let detail_w = text_width(&detail_fit);
        let label_cap = room.saturating_sub(detail_w + DETAIL_GAP);
        let label_fit = clamp_text(&label_raw, label_cap);
        let label_shown_w = text_width(&label_fit);
        let gap = room.saturating_sub(label_shown_w + detail_w);
        let label_iso = isolate(Run::Name, &label_fit);
        let detail_iso = isolate(Run::Name, &detail_fit);
        if rtl {
            format!(
                "{detail_ink}{detail_iso}{reset}{}{label_ink}{label_iso}{prefix}",
                " ".repeat(gap)
            )
        } else {
            format!(
                "{label_ink}{prefix}{label_iso}{reset}{}{detail_ink}{detail_iso}",
                " ".repeat(gap)
            )
        }
    } else {
        let shown = clamp_text(&label_raw, room);
        let pad = room.saturating_sub(text_width(&shown));
        let iso = isolate(Run::Name, &shown);
        if rtl {
            format!("{label_ink}{}{iso}{prefix}", " ".repeat(pad))
        } else {
            format!("{label_ink}{prefix}{iso}{}", " ".repeat(pad))
        }
    };
    if rtl {
        format!("{reset} {body}{reset}{edge}")
    } else {
        format!("{reset}{edge}{body}{reset} ")
    }
}

fn clamp_text(text: &str, limit: usize) -> String {
    if text_width(text) <= limit {
        text.to_owned()
    } else {
        ellipsis(text, limit)
    }
}

pub fn entry_label(m: &Model, entry: &Entry) -> String {
    if !entry.label_key.is_empty() {
        m.i18n.tr(entry.label_key)
    } else {
        entry.label.clone()
    }
}

fn glyph_str(glyph: Glyph) -> &'static str {
    match glyph {
        Glyph::Home => "\u{eb06}",
        Glyph::Folder => "\u{ea83}",
        Glyph::Download => "\u{ea9a}",
        Glyph::Documents => "\u{ec5e}",
        Glyph::Pictures => "\u{eaea}",
        Glyph::Videos => "\u{ead9}",
        Glyph::Music => "\u{ec1b}",
        Glyph::Projects => "\u{ebac}",
        Glyph::Trash => "\u{ea81}",
        Glyph::Favorite => "\u{ea6a}",
        Glyph::Network => "\u{ea7a}",
        Glyph::Drive => "\u{eab8}",
    }
}
