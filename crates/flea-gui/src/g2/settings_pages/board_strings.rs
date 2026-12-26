//! Every string each settings board draws inside its card, in board order, for the board fidelity tests.

mod commands;
mod marks;

pub(super) use commands::*;
pub(super) use marks::*;

pub(super) const VIEW: &[&str] = &[
    "Remember per folder",
    "Row density",
    "Columns",
    "Folder size",
    "Address bar",
    "Show Omi in empty folders",
    "Rotate empty folder messages",
    "Status badge corner",
    "Max badges per item",
    "Hidden files",
    "Navigation",
    "Wrap cursor",
    "Grid rows",
    "Escape goes up a folder",
    "Scrolling leaves the cursor in place",
    "Saved",
];

pub(super) const GIT: &[&str] = &["Show Git status", "Highlight today's dates"];

pub(super) const OPENING: &[&str] = &[
    "Opening",
    "Flea opens in",
    "Chosen folder",
    "New tabs open in",
    "Open items with",
    "Drag files",
    "Open folders while dragging",
    "Open folders in place",
    "Extract archives when opened",
];

pub(super) const PLACES: &[&str] = &[
    "Favorites",
    "Built In",
    "Home",
    "Network",
    "Devices",
    "Trash",
    "Sidebar",
    "Show sizes and counts",
    "Show unmounted drives",
    "Show only physical devices",
    "Show tags",
    "Sidebar width",
];

pub(super) const FAVORITES: &[&str] = &[
    "Favorites",
    "Add This Folder",
    "Docs",
    "/fx/v/work/Docs",
    "Media",
    "/fx/v/work/Media",
];

pub(super) const PREVIEW: &[&str] = &[
    "Preview Pane",
    "Show the preview column",
    "Show the preview pane in List view",
    "Show the preview pane in Grid view",
    "Load",
    "Automatic",
    "Manual",
    "Thumbnails",
    "External thumbnails",
    "Local + USB",
    "All",
    "Quick Look",
    "Open expanded",
    "Show file name over pictures, video, and audio",
];

pub(super) const KEYS: &[&str] = &[
    "Keys",
    "esc",
    "View",
    "Places",
    "Plugins",
    "Preview",
    "Display",
    "Menus",
    "About",
    "Preset",
    "Keybinding preset",
    "Default",
    "Vim",
    "Mac",
    "Windows",
    "Keys change, actions do not.",
    "This Preset",
    "arrows",
    "Move cursor",
    "enter",
    "Open",
    "space",
    "Quick Look",
    "y",
    "Copy",
    "p",
    "Paste",
    "dd",
    "Move to Trash",
    "Press ? for Keyboard Shortcuts.",
];

pub(super) const DISPLAY: &[&str] = &[
    "Display",
    "esc",
    "View",
    "Places",
    "Plugins",
    "Preview",
    "Keys",
    "Menus",
    "About",
    "Text Size",
    "Text size",
    "Follow system",
    "Override",
    "9",
    "10",
    "11",
    "12",
    "14",
    "16",
    "20",
    "Ctrl+Shift++ and Ctrl+Shift+- step through them; Ctrl+Shift+0 follows system again.",
    "Effective",
    "14 px",
    "System's own size.",
    "Scale",
    "1x",
    "Flea follows Hyprland's scale and does not change it.",
    "Appearance",
    "Hyprland-aware icons",
];
