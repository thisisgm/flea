//! Settings distinguishes commands that share a generic file or menu symbol.
use flea::ui_logic_settings_pages::rows::{Kind, Row};
use gpui::SharedString;

pub(super) fn name(row: &Row) -> &'static str {
    if !row.mark.is_empty() {
        return row.mark;
    }
    match row.id.as_str() {
        "display.windowControls" => "window-controls",
        "updateFlea" if row.kind == Kind::Check => "package",
        "folderSize" => "folder-size",
        "addressBar" => "breadcrumbs",
        "columnsLimit" => "column-limit",
        "highlightToday" => "calendar-day",
        "fileDragMode" => "file-pointer",
        "openFoldersWhileDragging" => "folder-pointer",
        "outline" => "folder-tree",
        "extractOnOpen" => "archive-out",
        "rememberPerFolder" => "sort-check",
        "emptyFolderRotate" => "message-cycle",
        "emblemCorner" => "badge-corner",
        "emblemMaxCount" => "badge-count",
        "escapeUp" => "corner-up",
        "startIn" => "launch",
        "startFolder" => "pin",
        "newTab" => "tab-new",
        "openMode" => "mouse",
        "scrollKeepsCursor" => "text-cursor",
        "places.sizesAndCounts" => "gauge",
        "places.driveUsage" => "drive-usage",
        "places.showUnmounted" => "eject",
        "places.physicalOnly" => "drive-check",
        "places.sidebar" => "sidebar",
        "places.sidebarWidth" => "panel-width",
        "trashAutoEmpty" => "timer",
        "preview.list" => "preview",
        "preview.grid" => "preview-grid",
        "preview.column" => "preview-column",
        "preview.loadOn" => "eye-clock",
        "preview.thumbSize" => "maximize",
        "preview.externalThumbnails" => "usb",
        "preview.quickLookExpanded" => "quick-look-expand",
        "preview.nameBar" => "preview-name-bar",
        "delete" => "trash-x",
        "openAgent" => "message",
        "copyAs" => "clipboard-list",
        "keyHints" => "key",
        "open" => "folder-open",
        "run" => "play-circle",
        "updates.autoCheck" => "refresh",
        "keyboardSheet" => "keyboard-sheet",
        "reportIssue" => "bug",
        "support" => "heart",
        "makeDefault" => "file-browser",
        "unlockEncryptedDrives" => "drive-unlock",
        "column:mode" => "keyhole",
        "column:size" => "ruler",
        "column:date" => "calendar",
        "column:created" => "calendar-plus",
        "column:kind" => "shapes",
        _ => row.glyph,
    }
}

// Match the square caps, two-unit strokes and 24-unit grid of the Settings atlas.
macro_rules! option {
    ($name:literal, $path:literal) => {
        (
            concat!("flea-settings:", $name),
            concat!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="square" stroke-linejoin="miter"><path d=""#,
                $path,
                r#""/></svg>"#
            )
            .as_bytes(),
        )
    };
}

pub(super) fn svg(name: &str) -> Option<(SharedString, &'static [u8])> {
    if matches!(name, "server" | "smartphone" | "eject" | "hash") {
        return crate::g2::rail_places::rows::glyph::svg(name);
    }
    let (key, data): (&'static str, &'static [u8]) = match name {
        "icon-pack" => option!("icon-pack", "M3 4h18v16H3z M7 8h3v3H7z M14 8h3v3h-3z M7 14h3v3H7z M14 14h3v3h-3z"),
        "folder-icon" => option!("folder-icon", "M2 20V3h6l2 3h12v14H2z M5 20l6-6 6 6 M16 11h.01"),
        "open-icon-folder" => option!("open-icon-folder", "M3 19V5h7l2 3h5 M3 19l4-8h14l-4 8z M11 14h5"),
        "file-browser" => option!("file-browser", "M3 4h18v16H3z M3 9h18 M9 9v11"),
        "drive-check" => option!("drive-check", "M3 13h18v8H3z M7 17h.01 M11 17h6 M8 6l3 3 5-6"),
        "drive-unlock" => option!("drive-unlock", "M3 13h18v8H3z M7 13V7a4 4 0 0 1 8 0 M7 17h.01 M11 17h6"),
        "drive-usage" => (
            "flea-settings:drive-usage",
            br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="square" stroke-linejoin="miter"><path d="M6 3h12l3 6v12H3V9z"/><rect x="6" y="13.5" width="7.5" height="3" fill="currentColor" stroke="none"/><rect x="13.5" y="13.5" width="4.5" height="3" fill="currentColor" opacity="0.42" stroke="none"/></svg>"#,
        ),
        "arrow-right" => option!("arrow-right", "M5 12H19 M12 19l7-7-7-7"),
        "arrow-left" => option!("arrow-left", "M19 12H5 M12 19l-7-7 7-7"),
        "breadcrumbs" => option!("breadcrumbs", "M3 7l5 5-5 5 M12 7l5 5-5 5 M21 6v12"),
        "bug" => option!("bug", "M7 9h10v7a5 5 0 0 1-10 0z M9 9V6h6v3 M8 3l2 3 M16 3l-2 3 M3 8l4 3 M21 8l-4 3 M3 14h4 M17 14h4 M3 20l4-3 M21 20l-4-3"),
        "calendar" => option!("calendar", "M3 5h18v16H3z M3 10h18 M8 3v4 M16 3v4 M8 15h8"),
        "calendar-day" => option!("calendar-day", "M3 5h18v16H3z M3 10h18 M8 3v4 M16 3v4 M10 14h4v3h-4z"),
        "badge-corner" => option!("badge-corner", "M4 4h16v11 M4 4v16h11 M18 18m-3 0a3 3 0 1 0 6 0a3 3 0 1 0-6 0"),
        "badge-count" => option!("badge-count", "M4 4h16v9 M4 4v16h6 M14 18m-2.5 0a2.5 2.5 0 1 0 5 0a2.5 2.5 0 1 0-5 0 M20 18m-2.5 0a2.5 2.5 0 1 0 5 0a2.5 2.5 0 1 0-5 0"),
        "archive-out" => option!("archive-out", "M2 3h20v5H2z M4 8v13h16V8 M12 18v-6 M9 15l3-3 3 3"),
        "calendar-plus" => option!("calendar-plus", "M3 5h18v16H3z M3 10h18 M8 3v4 M16 3v4 M12 13v5 M9.5 15.5h5"),
        "clipboard-link" => option!("clipboard-link", "M8 5H4v16h10 M9 3h6v4H9z M15 16l4-4 M11 15l-1 1a3 3 0 0 0 4 4l2-2 M16 10l2-2a3 3 0 0 1 4 4l-1 1"),
        "clipboard-list" => option!("clipboard-list", "M8 5H4v16h16V5h-4 M9 3h6v4H9z M8 12h8 M8 16h6"),
        "collapse" => option!("collapse", "M3 3h18v18H3z M9 3v18 M16 9l-3 3 3 3"),
        "column-limit" => option!("column-limit", "M3 4v16 M21 4v16 M7 12h10 M10 9l-3 3 3 3 M14 9l3 3-3 3"),
        "corner-up" => option!("corner-up", "M20 19H7V4 M2 9l5-5 5 5"),
        "drive-write" => option!("drive-write", "M4 14h16l2 6H2z M12 3v8 M8 7l4 4 4-4 M17 17h1"),
        "eye-clock" => option!("eye-clock", "M10 18Q5 17 2 12Q7 3 15 6Q19 7 22 12 M9 12a3 3 0 0 1 5-2 M12 17a5 5 0 1 0 10 0 5 5 0 1 0-10 0 M17 15v2h2"),
        "eye-switch" => option!("eye-switch", "M2 10Q12-4 22 10Q12 24 2 10z M10 10a2 2 0 1 0 4 0 2 2 0 1 0-4 0 M6 21h12"),
        "file-code" => option!("file-code", "M4 2h10l6 6v14H4z M14 3v5h5 M10 11l-3 3 3 3 M14 11l3 3-3 3"),
        "file-play" => option!("file-play", "M4 2h10l6 6v14H4z M14 3v5h5 M10 11l5 3-5 3z"),
        "file-pointer" => option!("file-pointer", "M8 22H4V2h10l6 6v3 M14 3v5h5 M12 12l3 10 2-5 5-2z"),
        "folder-copy" => option!("folder-copy", "M3 15V4h7l2 3h6 M7 11h14v10H7z"),
        "folder-pointer" => option!("folder-pointer", "M8 19H3V5h7l2 3h9v5 M12 12l3 10 2-5 5-2z"),
        "folder-size" => option!("folder-size", "M2 20V4h7l2 3h11v13H2z M8 16v-2 M12 16v-5 M16 16v-3"),
        "folder-tree" => option!("folder-tree", "M11 3h4l1 2h5v5H11z M11 14h4l1 2h5v5H11z M3 3v15h4 M3 7h4"),
        "gauge" => option!("gauge", "M3 18a10 10 0 1 1 18 0 M12 14l5-5 M11 14h2v2h-2z"),
        "heart" => option!("heart", "M12 21 4 13C-2 7 6-1 12 6C18-1 26 7 20 13Z"),
        "keyboard-sheet" => option!("keyboard-sheet", "M3 4h18v16H3z M7 8h2 M13 8h4 M7 12h2 M13 12h4 M7 16h2 M13 16h4"),
        "keyhole" => option!("keyhole", "M9 13a6 6 0 1 1 6 0l2 8H7z"),
        "launch" => option!("launch", "M10 4H4v16h16v-6 M11 13L21 3 M14 3h7v7"),
        "layout" => option!("layout", "M3 3h18v18H3z M3 9h18 M10 9v12"),
        "link" => option!("link", "M9 14l6-6 M7 10l-3 3a5 5 0 0 0 7 7l3-3 M10 7l3-3a5 5 0 0 1 7 7l-3 3"),
        "message" => option!("message", "M3 4h18v13H9l-6 4z M7 9l2 2-2 2 M13 13h4"),
        "message-cycle" => option!("message-cycle", "M3 4h18v13H9l-6 4z M8 9h8 M14 7l2 2-2 2 M16 13H8"),
        "mouse" => option!("mouse", "M12 2a7 7 0 0 0-7 7v6a7 7 0 0 0 14 0V9a7 7 0 0 0-7-7z M12 3v8 M5 11h14"),
        "package" => option!("package", "M3 7l9-5 9 5v10l-9 5-9-5z M3 7l9 5 9-5 M12 12v10 M8 5l9 5"),
        "panel-width" => option!("panel-width", "M4 3v18 M20 3v18 M9 8v8 M9 12h7 M14 9l3 3-3 3"),
        "pin" => option!("pin", "M9 3h6v6l3 3v2H6v-2l3-3z M12 14v7"),
        "pin-list" => option!("pin-list", "M5 4h6v6l2 3H3l2-3z M8 13v7 M17 6h4 M17 12h4 M17 18h4"),
        "preview-column" => option!("preview-column", "M3 3h18v18H3z M8 3v18 M13 3v18 M16 8h2 M16 12h2 M16 16h2"),
        "preview-grid" => option!("preview-grid", "M3 3h18v18H3z M14 3v18 M6 6h5v4H6z M6 14h5v4H6z"),
        "quick-look-expand" => option!("quick-look-expand", "M15 3h6v6 M14 10l6-6 M9 21H3v-6 M10 14l-6 6"),
        "preview-name-bar" => option!("preview-name-bar", "M3 4h18v16H3z M3 10h18 M7 7h6 M17 7h.01 M7 17l3-3 3 2 4-3"),
        "play-circle" => option!("play-circle", "M3 12a9 9 0 1 0 18 0 9 9 0 1 0-18 0 M10 8l6 4-6 4z"),
        "refresh" => option!("refresh", "M3 10a9 9 0 0 1 16-4l2 3 M21 4v5h-5 M21 14a9 9 0 0 1-16 4l-2-3 M3 20v-5h5"),
        "ruler" => option!("ruler", "M3 15L15 3l6 6-12 12z M7 11l3 3 M11 7l3 3 M15 3l3 3"),
        "shapes" => option!("shapes", "M7 3l5 8H2z M4 15h6v6H4z M14 16a4 4 0 1 0 8 0 4 4 0 1 0-8 0"),
        "share-folder" => option!("share-folder", "M3 14V4h7l2 3h9v7z M12 14v5 M4 19h16 M4 18v2 M20 18v2"),
        "sort-check" => option!("sort-check", "M3 5h17 M3 11h10 M3 17h5 M12 17l3 3 6-7"),
        "tab-new" => option!("tab-new", "M3 19V5h12v6 M3 19h8 M17 13v8 M13 17h8"),
        "text-cursor" => option!("text-cursor", "M8 3h8 M12 3v18 M8 21h8 M7 7H3v10h4 M17 7h4v10h-4"),
        "timer" => option!("timer", "M4 14a8 8 0 1 0 16 0 8 8 0 1 0-16 0 M10 2h4 M12 10v4l3 2 M18 8l2-2"),
        "trash-in" => option!("trash-in", "M4 8h16l-2 13H6z M12 2v11 M9 10l3 3 3-3"),
        "trash-x" => option!("trash-x", "M3 6h18 M6 6l1 15h10l1-15 M9 6V3h6v3 M10 11l4 5 M14 11l-4 5"),
        "usb" => option!("usb", "M12 21V3 M9 6l3-3 3 3 M12 16l-6-4V9 M12 13l6-4V7 M5 9h2 M17 6h2v2h-2z"),
        "window-controls" => option!("window-controls", "M3 4h18v16H3z M3 10h18 M8 7h.01 M12 7h.01 M16 7h.01"),
        "window-arrow" => option!("window-arrow", "M12 4H3v16h18v-8 M3 9h7 M13 12l8-8 M16 4h5v5"),
        "zoom-in" => option!("zoom-in", "M3 10a7 7 0 1 0 14 0 7 7 0 1 0-14 0 M15 15l6 6 M7 10h6 M10 7v6"),
        _ => return None,
    };
    Some(crate::glyph_cut::styled(key, data))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::g2::settings_pages::{claim::Claim, glyphs, tests::panel};
    use flea::ui_logic_settings_pages::pages::SECTIONS;
    use std::collections::HashMap;

    #[test]
    fn built_in_options_have_distinct_visible_icons() {
        let mut panel = panel("{}");
        panel.make_default = Claim::default().rows();
        let renderer = gpui::SvgRenderer::new(std::sync::Arc::new(()));
        let mut masks = HashMap::new();
        for section in SECTIONS.iter().map(|s| s.id).chain(["columns"]) {
            panel.show_section(section);
            for row in &panel.rows {
                // The size ruler continues Text size, while user content and plugins keep their own icons.
                if !matches!(
                    row.kind,
                    Kind::Action | Kind::Check | Kind::Choice | Kind::Lock
                ) && row.id != "updateFlea"
                {
                    continue;
                }
                let id = format!("{section}/{}", row.id);
                let icon = name(row);
                let (_, svg) = glyphs::svg(icon).unwrap_or_else(|| panic!("{id}: missing {icon}"));
                let parsed = renderer.parse_svg(svg).unwrap();
                for size in [12, 16, 22] {
                    let side = gpui::DevicePixels(size);
                    let image = renderer
                        .render_parsed(&parsed, gpui::SvgSize::ExactSize(gpui::size(side, side)))
                        .unwrap();
                    let alpha: Vec<_> = image
                        .as_bytes(0)
                        .unwrap()
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|p| p[3])
                        .collect();
                    assert!(alpha.iter().any(|v| *v >= 128), "{id} empty at {size}");
                    if let Some(other) = masks.insert(alpha, id.clone()) {
                        panic!("{other} and {id} reuse {icon} at {size}");
                    }
                }
            }
        }
        assert!(masks.len() >= 60 * 3);
    }

    #[test]
    fn rounded_settings_marks_style_option_icons_and_their_neighbors_together() {
        use crate::g2::settings_pages::glyphs::svg as settings_svg;
        use crate::glyph_cut;
        use flea::jsondoc::parse;

        glyph_cut::follow_settings(&parse(r#"{"display":{"hyprlandIcons":true}}"#).unwrap());
        glyph_cut::follow_corner(6.);
        for name in [
            "eye",
            "eye-off",
            "lock",
            "folder-icon",
            "eye-switch",
            "file-code",
        ] {
            let (key, data) = settings_svg(name).unwrap();
            assert!(key.as_ref().ends_with("+round"), "{name}: {key}");
            let text = std::str::from_utf8(data).unwrap();
            assert!(text.contains(r#"stroke-linecap="round""#), "{name}: {text}");
        }
        glyph_cut::follow_settings(&parse("{}").unwrap());
    }
}
