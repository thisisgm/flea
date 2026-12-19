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
    ("bulk-rename", row(0, 1, 0, 0, 1)),
    ("chrome-focus-ring", row(1, 0, 0, 0, 0)),
    ("collision", row(1, 0, 0, 0, 0)),
    ("combine", row(4, 0, 0, 1, 3)),
    ("compress-password", row(2, 2, 0, 0, 0)),
    ("convert", row(0, 1, 0, 0, 0)),
    ("copy-to-card-field-buttons", row(0, 2, 0, 0, 0)),
    ("delete-permanently", row(1, 0, 0, 0, 0)),
    ("empty-trash", row(1, 0, 0, 0, 0)),
    ("extract-password", row(0, 1, 0, 0, 1)),
    ("fat-names", row(1, 0, 0, 0, 0)),
    ("keyboard-sheet-and-query", row(0, 1, 0, 0, 0)),
    ("move-to", row(0, 2, 0, 0, 0)),
    ("network-card-protocols-fields-buttons", row(2, 2, 0, 0, 0)),
    ("new-file", row(0, 2, 0, 0, 0)),
    ("open-with", row(0, 2, 0, 0, 0)),
    (
        "operation-fields-checkbox-ring-and-names",
        row(3, 3, 0, 0, 0),
    ),
    ("path-entry-and-jump-popup", row(0, 1, 0, 0, 0)),
    ("permissions", row(5, 0, 0, 0, 0)),
    ("plugins-add-card-field-buttons", row(4, 1, 0, 0, 1)),
    ("plugins-checkboxes", row(4, 0, 0, 0, 0)),
    ("plugins-choice-chips", row(1, 0, 0, 0, 0)),
    ("plugins-remove-card-buttons", row(1, 1, 0, 0, 0)),
    ("print", row(0, 0, 0, 0, 5)),
    ("properties", row(1, 0, 0, 0, 0)),
    ("rail-rename-field", row(0, 1, 0, 0, 0)),
    ("run-card", row(1, 0, 0, 0, 0)),
    ("settings-about", row(1, 0, 0, 0, 1)),
    // Display counts the Follow system choice, checked Animations, and the selected Built-in icon pack.
    ("settings-card-chips-checkboxes", row(3, 0, 0, 0, 0)),
    ("settings-display", row(3, 0, 0, 0, 0)),
    ("settings-keys", row(1, 0, 0, 0, 0)),
    ("settings-menus", row(17, 0, 0, 0, 0)),
    ("settings-places", row(7, 0, 0, 0, 0)),
    // 0401-settings-wide-b: the wider pane fits Thumbnail size's chips, adding its chosen foreground frame.
    ("settings-preview", row(6, 0, 0, 0, 0)),
    ("settings-search-field", row(0, 1, 0, 0, 0)),
    // 0401-settings-view-c + 0401-settings-hover: Omi and Rotate add 1 each; Start in and New tabs open in fall below the fixture (-2).
    ("settings-view", row(9, 0, 0, 0, 1)),
    // Both Restore and Empty are disabled in the empty Trash fixture.
    ("trash-strip-button", row(0, 0, 0, 0, 2)),
    ("unlock-card-password-buttons", row(1, 0, 0, 0, 0)),
    ("unlock-pointer-wash", row(1, 0, 0, 0, 0)),
];
