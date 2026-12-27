//! Quick Look metadata shares the card's text layer with the preview.
use crate::tui::{
    cells::text_width,
    input::Key,
    model::{Model, Row},
    pane::{self, Area},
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

pub(super) struct Band {
    pub first: usize,
    pub lines: Vec<String>,
}

pub(super) fn band(m: &Model, area: &Area, theme: &Theme) -> Option<Band> {
    let row = m.rows.get(&m.cursor).filter(|_| m.quicklook_info)?;
    let catalog = &m.preview_state.i18n;
    let detail = (m.current_path().as_ref() == Some(&m.preview_path))
        .then(|| detail(m, row)).flatten();
    let info = quick_info::Info { size: row.size as u64, modified: row.modified, kind: row.kind.clone() };
    let mut facts = info.facts(catalog, detail);
    if row.folder() {
        facts[0].value = if row.directory { m.row_size(m.cursor, row) } else { catalog.tr("list.size_link") };
        if facts[0].value.is_empty() {
            facts.remove(0);
        }
    }
    let width = area.width();
    let label_width = facts.iter().map(|fact| text_width(&fact.label)).max().unwrap_or(0);
    let paint = |fact: &quick_info::Fact, width: usize, label_width: usize| {
        let label_width = label_width.min(width.saturating_sub(3));
        let gap = 2.min(width - label_width);
        let value_width = width - label_width - gap;
        let label_span = text_width(&fact.label).min(label_width);
        let value_span = text_width(&fact.value).min(value_width);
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
    let rule = |width: usize| format!("{}{}", theme.rule, "─".repeat(width));

    // The fixed header leaves native graphics and the media/PDF controls clear of the band.
    if m.height >= 5 && (matches!(pane_state::kind(row), Kind::Image | Kind::Pdf | Kind::Office
        | Kind::Audio | Kind::Video | Kind::Model3d) || area.height <= facts.len())
    {
        let mut lines = Vec::with_capacity(2);
        let detail = (facts.len() == 3).then(|| facts.pop()).flatten();
        for (index, fact) in facts.iter().enumerate() {
            if let Some(detail) = detail.as_ref().filter(|_| index == 0) {
                let detail_width = (text_width(&detail.label) + 2 + text_width(&detail.value)).min(width / 2);
                let lead = width.saturating_sub(detail_width + 3);
                let left = paint(fact, lead, label_width);
                let right = paint(detail, detail_width, text_width(&detail.label));
                let separator = format!(" {}│ ", theme.rule);
                lines.push(if catalog.locale().right_to_left {
                    format!("{right}{separator}{left}")
                } else {
                    format!("{left}{separator}{right}")
                });
            } else {
                lines.push(paint(fact, width, label_width));
            }
        }
        return Some(Band { first: 2, lines });
    }
    let mut lines = vec![rule(width)];
    lines.extend(facts.iter().map(|fact| paint(fact, width, label_width)));
    Some(Band { first: super::ABOVE, lines })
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
