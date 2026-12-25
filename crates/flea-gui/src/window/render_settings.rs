//! Preferences used by each frame, decoded when the settings document changes.
use crate::{
    grid::{element::pictures::Policy, geometry},
    list::columns::{StoredWidths, Switched},
};
use flea::jsondoc::Json;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RenderSettings {
    pub columns: Switched,
    pub widths: StoredWidths,
    pub folder_size: flea::ui_logic_settings_pages::FolderSize,
    pub git: bool,
    pub address_path: bool,
    pub grid: (geometry::ThumbSize, geometry::Density),
    pub pictures: Policy,
    preview: [bool; 3],
}

impl RenderSettings {
    pub(crate) fn read(data: &Json) -> Self {
        let word = |key| data.get(key).and_then(Json::as_str);
        let preview = data.get("preview").unwrap_or(&Json::Null);
        Self {
            columns: Switched::from_settings(data),
            widths: StoredWidths::from_settings(data),
            folder_size: flea::ui_logic_settings_pages::FolderSize::from_settings(data),
            git: data.get("showGitStatus").and_then(Json::as_bool) == Some(true),
            address_path: word("addressBar") == Some("path"),
            grid: (
                geometry::ThumbSize::named(
                    preview
                        .get("thumbSize")
                        .and_then(Json::as_str)
                        .unwrap_or("medium"),
                ),
                geometry::Density::named(word("density").unwrap_or("compact")),
            ),
            pictures: Policy::read(data),
            preview: [
                super::startup::View::List,
                super::startup::View::Grid,
                super::startup::View::Columns,
            ]
            .map(|view| super::list_preview::pane_enabled(data, view)),
        }
    }

    pub(crate) fn preview(self, view: super::startup::View) -> Option<bool> {
        use super::startup::View;
        Some(
            self.preview[match view {
                View::List => 0,
                View::Grid => 1,
                View::Columns => 2,
                View::Dual => return None,
            }],
        )
    }
}

#[cfg(test)]
#[path = "render_settings_tests.rs"]
mod tests;
