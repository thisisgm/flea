//! Board-state frames per paint of each mounted surface under Sunset, one per painted quad; unlisted surfaces have none.
use super::frame_gate::States;

// Columns: foreground, accent_frame, error_on_surface, disabled foreground, disabled muted_frame.
const fn row(
    foreground: usize,
    accent_frame: usize,
    error_on_surface: usize,
    disabled_foreground: usize,
    disabled_muted: usize,
) -> States {
    States {
        foreground,
        accent_frame,
        error_on_surface,
        disabled_foreground,
        disabled_muted,
    }
}

pub(crate) const CENSUS: &[(&str, States)] = &[
    ("bulk-rename", row(0, 0, 0, 0, 0)),
    ("chrome-focus-ring", row(0, 0, 0, 0, 0)),
    ("collision", row(0, 0, 0, 0, 0)),
    ("combine", row(0, 0, 0, 0, 0)),
    ("compress-password", row(0, 0, 0, 0, 0)),
    ("convert", row(0, 0, 0, 0, 0)),
    ("copy-to-card-field-buttons", row(0, 0, 0, 0, 0)),
    ("delete-permanently", row(0, 0, 0, 0, 0)),
    ("empty-trash", row(0, 0, 0, 0, 0)),
    ("extract-password", row(0, 0, 0, 0, 0)),
    ("fat-names", row(0, 0, 0, 0, 0)),
    ("keyboard-sheet-and-query", row(0, 0, 0, 0, 0)),
    ("move-to", row(0, 0, 0, 0, 0)),
    ("network-card-protocols-fields-buttons", row(1, 0, 0, 0, 0)),
    ("new-file", row(0, 0, 0, 0, 0)),
    ("open-with", row(0, 0, 0, 0, 0)),
    (
        "operation-fields-checkbox-ring-and-names",
        row(0, 0, 0, 0, 0),
    ),
    ("path-entry-and-jump-popup", row(0, 0, 0, 0, 0)),
    ("permissions", row(0, 0, 0, 0, 0)),
    ("plugins-add-card-field-buttons", row(0, 0, 0, 0, 0)),
    ("plugins-checkboxes", row(0, 0, 0, 0, 0)),
    ("plugins-choice-chips", row(0, 0, 0, 0, 0)),
    ("plugins-remove-card-buttons", row(0, 0, 0, 0, 0)),
    ("print", row(0, 0, 0, 0, 0)),
    ("properties", row(0, 0, 0, 0, 0)),
    ("rail-rename-field", row(0, 0, 0, 0, 0)),
    ("run-card", row(0, 0, 0, 0, 0)),
    ("settings-about", row(0, 0, 0, 0, 0)),
    ("settings-card-chips-checkboxes", row(0, 0, 0, 0, 0)),
    ("settings-display", row(0, 0, 0, 0, 0)),
    ("settings-keys", row(0, 0, 0, 0, 0)),
    ("settings-menus", row(0, 0, 0, 0, 0)),
    ("settings-places", row(0, 0, 0, 0, 0)),
    ("settings-preview", row(0, 0, 0, 0, 0)),
    ("settings-search-field", row(0, 0, 0, 0, 0)),
    ("settings-view", row(0, 0, 0, 0, 0)),
    ("trash-strip-button", row(0, 0, 0, 0, 0)),
    ("unlock-card-password-buttons", row(0, 0, 0, 0, 0)),
    ("unlock-pointer-wash", row(0, 0, 0, 0, 0)),
];
