//! Quick Look's details occupy rows inside the card, clear of the preview and its controls.
use super::{area, text_rows};
use crate::tui::{
    cells::{clean, text_width},
    input::Key,
    model::{Model, Row},
    pane::{self, Area},
    pane_state::{self, Kind},
    theme::Theme,
    wire::Wire,
};
use flea::ui_logic_preview_core::{pixels::is_dxf_name, quick_info};
use std::io;

const INFO_ROWS: usize = 4;

pub fn body_area(m: &Model, columns: usize) -> Area {
    let mut body = area(columns, m.height);
    if m.quicklook_info && body.height > INFO_ROWS {
        body.height -= INFO_ROWS;
    }
    body
}

pub fn close(m: &mut Model) {
    if m.quicklook_info {
        m.quicklook_info = false;
        m.preview_width = 0;
    }
    m.quicklook = false;
}

pub fn key(m: &mut Model, key: &Key, action: &str, wire: &mut Wire) -> io::Result<bool> {
    if !m.quicklook {
        return Ok(false);
    }
    match action {
        "quickLookInfo" => {
            m.quicklook_info = !m.quicklook_info;
            m.preview_width = 0;
        }
        "preview" => {
            close(m);
            if let Some(pdf) = m.pdf.as_mut().filter(|pdf| pdf.control >= 5) {
                pdf.control = 0;
            }
            if m.pdf.is_some() || m.player.is_some() || model(m) {
                m.preview_focus = false;
            }
        }
        "cursorUp" | "cursorDown" if m.pdf.is_none() && !model(m) => {
            m.move_by(if action == "cursorUp" { -1 } else { 1 }, false, wire)?;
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

pub(super) fn lines(m: &Model, body: &Area, theme: &Theme) -> Vec<String> {
    if body.height == text_rows(m.height) {
        return Vec::new();
    }
    let Some(row) = m.rows.get(&m.cursor) else { return Vec::new() };
    let catalog = &m.preview_state.i18n;
    let detail = (m.current_path().as_ref() == Some(&m.preview_path))
        .then(|| detail(m, row)).flatten();
    let info = quick_info::Info { size: row.size as u64, modified: row.modified, kind: row.kind.clone() };
    let width = body.width();
    let name = clean(&row.shown());
    let rtl = catalog.locale().right_to_left;
    let title_width = text_width(&name).min(width);
    let title = if rtl {
        format!("{}{}", " ".repeat(width - title_width), pane::title("", &name, title_width, catalog))
    } else {
        pane::title("", &name, width, catalog)
    };
    let mut lines = vec![format!("{}{title}", theme.foreground)];
    for fact in info.facts(catalog, detail) {
        let value = clean(&fact.value);
        let text = format!("{}  {value}", fact.label);
        let row = if rtl {
            let label_width = text_width(&fact.label);
            let value_width = text_width(&value).min(width);
            let room = width - value_width;
            let value = pane::direction(&value, value_width, catalog, false);
            if label_width + 2 <= room {
                let label = pane::direction(&fact.label, label_width, catalog, false);
                format!("{}{value}  {label}", " ".repeat(room - label_width - 2))
            } else {
                format!("{}{value}", " ".repeat(room))
            }
        } else if text_width(&text) <= width {
            pane::direction(&text, width, catalog, false)
        } else {
            pane::direction(&value, width, catalog, false)
        };
        lines.push(format!("{}{row}", theme.foreground));
    }
    lines
}

fn detail(m: &Model, row: &Row) -> Option<(&'static str, String)> {
    let catalog = &m.preview_state.i18n;
    match pane_state::kind(row) {
        Kind::Image | Kind::Video if !is_dxf_name(&row.name) => {
            let (width, height, duration) = m.media_probe?;
            quick_info::pixels(catalog, width as i64, height as i64)
                .or_else(|| (duration > 0).then(|| quick_info::duration(catalog, duration as i64)))
        }
        Kind::Audio => {
            let (_, _, duration) = m.media_probe?;
            (duration > 0).then(|| quick_info::duration(catalog, duration as i64))
        }
        Kind::Pdf | Kind::Office => {
            let pages = m.pdf.as_ref().filter(|pdf| pdf.path == m.preview_path)?.pages;
            (pages > 0).then(|| ("preview.fact.pages", catalog.locale().format_count(pages as i64)))
        }
        _ => None,
    }
}
