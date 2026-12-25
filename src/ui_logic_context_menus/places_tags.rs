//! Sidebar tag row context menu and choice helpers (#340).
use super::super::entry::{Entry, Text};
use super::{PlaceChoice, PlaceTab};

pub fn tag_menu(tag: &str, customized: bool) -> Option<(String, Vec<Entry>)> {
    crate::ui_logic_rail_places::tagnames::slot_of(tag)?;
    let mut rows = vec![Entry::row(
        "renameTag",
        Text::Key("menu.row.rename"),
        "rename",
    )];
    if customized {
        rows.push(Entry::row(
            "resetTag",
            Text::Key("places.tag.reset_name"),
            "undo",
        ));
    }
    Some((format!("tag:{tag}"), rows))
}

pub(super) fn tag_choice(action: &str, tag: &str) -> PlaceChoice {
    if crate::ui_logic_rail_places::tagnames::slot_of(tag).is_none() {
        return PlaceChoice::Ignore;
    }
    match action {
        "renameTag" => PlaceChoice::RenameTag(tag.to_owned()),
        "resetTag" => PlaceChoice::ResetTag(tag.to_owned()),
        _ => PlaceChoice::Ignore,
    }
}

// Sample input: "file:///home/gm/My%20Docs" is "/home/gm/My Docs".
pub fn decode_file_uri(path: &str) -> Option<String> {
    let rest = path.strip_prefix("file://")?;
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        match (
            bytes[at],
            bytes.get(at + 1).copied().and_then(hex),
            bytes.get(at + 2).copied().and_then(hex),
        ) {
            (b'%', Some(hi), Some(lo)) => {
                out.push((hi * 16 + lo) as u8);
                at += 3;
            }
            (byte, _, _) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

// A middle click on a rail row: a home row or a local favourite opens a new tab on its decoded path.
pub fn place_tab(kind: &str, label: &str, path: &str) -> PlaceTab {
    if kind != "home" && kind != "favourite" || path.is_empty() {
        return PlaceTab::Nothing;
    }
    if path.starts_with('/') {
        return PlaceTab::Open(path.to_owned());
    }
    match decode_file_uri(path) {
        Some(local) if local.starts_with('/') => PlaceTab::Open(local),
        _ => PlaceTab::Remote(label.to_owned()),
    }
}

// Whether a right click at a viewport point lands on bare ground: rows are counted in content space, past the scroll.
pub fn on_background(viewport_y: f32, scroll_y: f32, row_height: f32, rows: usize) -> bool {
    let content = viewport_y + scroll_y;
    content < 0. || content >= row_height * rows as f32
}
