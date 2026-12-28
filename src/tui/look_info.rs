//! Quick Look metadata fits in the two rows below the card title.
use crate::tui::{
    cells::{characters, text_width},
    input::Key,
    model::{Model, Row},
    pane,
    pane_state::{self, Kind},
    picture,
    theme::Theme,
    wire::Wire,
};
use flea::ui_logic_preview_core::{pixels::is_dxf_name, quick_info};
use std::io;

pub fn close(m: &mut Model) {
    m.quicklook_info = false;
    m.quicklook = false;
}

pub fn key(m: &mut Model, key: &Key, action: &str, wire: &mut Wire) -> io::Result<bool> {
    if !m.quicklook {
        return Ok(false);
    }
    match action {
        "quickLookInfo" => m.quicklook_info = !m.quicklook_info,
        "preview" if m.pdf.is_none() && m.player.is_none() => {
            close(m);
            if model(m) {
                m.preview_focus = false;
            }
        }
        "seekBack" | "seekForward"
            if matches!(key.name.as_str(), "Left" | "Right")
                && m.pdf.is_none() && m.player.is_none() && !model(m) =>
        {
            m.move_by(if action == "seekBack" { -1 } else { 1 }, false, wire)?;
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn model(m: &Model) -> bool {
    m.rows.get(&m.cursor).is_some_and(|row| pane_state::kind(row) == Kind::Model3d)
}

pub(super) fn header(m: &Model, width: usize, theme: &Theme) -> Option<Vec<String>> {
    let row = m.rows.get(&m.cursor).filter(|_| m.quicklook_info && m.height >= 5)?;
    let catalog = &m.preview_state.i18n;
    let detail = (m.current_path().as_ref() == Some(&m.preview_path))
        .then(|| detail(m, row)).flatten();
    let has_optional = detail.is_some() || !row.kind.is_empty();
    let info = quick_info::Info { size: row.size as u64, modified: row.modified, kind: row.kind.clone() };
    let mut facts = info.facts(catalog, detail);
    if row.folder() {
        facts[0].value = if row.directory { m.row_size(m.cursor, row) } else { catalog.tr("list.size_link") };
        if facts[0].value.is_empty() {
            facts.remove(0);
        }
    }
    let label_width = facts.iter().map(|fact| text_width(&fact.label)).max().unwrap_or(0);
    let fact_width = |fact: &quick_info::Fact| text_width(&fact.label) + 2 + text_width(&fact.value);
    let paint = |fact: &quick_info::Fact, width: usize, label_width: usize| {
        let max_label = width.saturating_sub(3);
        // Keep the value ahead of the label's full text and any alignment padding.
        let reserved = text_width(&fact.value).min(width.saturating_sub(2 + max_label.min(1)));
        let limit = label_width.min(max_label.min(width.saturating_sub(reserved + 2)));
        let full_label = text_width(&fact.label);
        let clipped_fits = characters(&fact.label).map(|(_, cells)| cells).next()
            .is_some_and(|first| limit > first);
        let label_width = if full_label <= limit || clipped_fits { limit } else { 0 };
        let label_span = full_label.min(label_width);
        let value_span = if label_width == 0 {
            text_width(&fact.value).min(width)
        } else {
            reserved
        };
        let gap = if label_width == 0 { 0 } else { 2.min(width - label_width) };
        let value_width = width - label_width - gap;
        let label = pane::direction(&fact.label, label_span, catalog, false);
        let value = pane::direction(&fact.value, value_span, catalog, fact.number);
        let label_pad = " ".repeat(label_width - label_span);
        let value_pad = " ".repeat(value_width - value_span);
        let gap = " ".repeat(gap);
        if catalog.locale().right_to_left {
            format!("{}{value_pad}{value}{gap}{}{label_pad}{label}", theme.foreground, theme.meta)
        } else {
            format!("{}{label}{label_pad}{gap}{}{value}{value_pad}", theme.meta, theme.foreground)
        }
    };
    // The fixed header leaves all preview rows available for paging and native graphics.
    let mut lines = Vec::with_capacity(2);
    let detail = has_optional.then(|| facts.pop()).flatten();
    let paired = facts.len() == 2;
    let detail_line = paired.then(|| {
        let detail = detail.as_ref()?;
        let left = facts.first()?;
        let room = width.checked_sub(fact_width(left).checked_add(3)?)?;
        let detail_width = detail_span(detail, room)?;
        let lead = width - detail_width - 3;
        let left = paint(left, lead, label_width);
        let right = paint_detail(detail, detail_width, catalog, theme);
        let separator = format!(" {}│ ", theme.rule);
        Some(if catalog.locale().right_to_left {
            format!("{right}{separator}{left}")
        } else {
            format!("{left}{separator}{right}")
        })
    }).flatten();
    let has_detail = detail_line.is_some();
    if let Some(line) = detail_line {
        lines.push(line);
    }
    for (index, fact) in facts.iter().enumerate() {
        if index == 0 && has_detail {
            continue;
        }
        lines.push(paint(fact, width, label_width));
    }
    if !paired && let Some((detail, detail_width)) = detail.as_ref().and_then(|detail| {
        detail_span(detail, width).map(|detail_width| (detail, detail_width))
    }) {
        let painted = paint_detail(detail, detail_width, catalog, theme);
        let pad = " ".repeat(width - detail_width);
        lines.push(if catalog.locale().right_to_left {
            format!("{pad}{painted}")
        } else {
            format!("{painted}{pad}")
        });
    }
    Some(lines)
}

fn detail_span(fact: &quick_info::Fact, room: usize) -> Option<usize> {
    let label = text_width(&fact.label);
    let value = text_width(&fact.value);
    if value == 0 {
        return None;
    }
    let natural = label.checked_add(2)?.checked_add(value)?;
    if natural <= room {
        return Some(natural);
    }
    if fact.number {
        return None;
    }
    let first = characters(&fact.value).map(|(_, cells)| cells).next()?;
    let needed = label.checked_add(2)?.checked_add(first)?.checked_add(1)?;
    (room >= needed).then_some(room)
}

fn paint_detail(fact: &quick_info::Fact, width: usize, catalog: &crate::i18n::I18n, theme: &Theme) -> String {
    let label_width = text_width(&fact.label);
    let value_width = width.saturating_sub(label_width + 2);
    let label = pane::direction(&fact.label, label_width, catalog, false);
    let value = pane::direction(&fact.value, value_width, catalog, fact.number);
    if catalog.locale().right_to_left {
        format!("{}{value}  {}{label}", theme.foreground, theme.meta)
    } else {
        format!("{}{label}  {}{value}", theme.meta, theme.foreground)
    }
}

fn detail(m: &Model, row: &Row) -> Option<(&'static str, String)> {
    let catalog = &m.preview_state.i18n;
    match pane_state::kind(row) {
        kind @ (Kind::Image | Kind::Video) if !is_dxf_name(&row.name) => {
            let (width, height, duration) = m.media_probe?;
            let (width, height) = picture::upright(m, kind, (width, height));
            quick_info::pixels(catalog, width as i64, height as i64)
                .or_else(|| (duration > 0).then(|| quick_info::duration(catalog, duration as i64)))
        }
        Kind::Audio => {
            let (_, _, duration) = m.media_probe?;
            (duration > 0).then(|| quick_info::duration(catalog, duration as i64))
        }
        Kind::Pdf | Kind::Office => {
            let source = pane_state::content(m)?;
            let pdf = m.pdf.as_ref().filter(|pdf| pdf.source == source)?;
            (pdf.pages > 0).then(|| ("preview.fact.pages", pdf.count_words(catalog, pdf.pages)))
        }
        _ => None,
    }
}
