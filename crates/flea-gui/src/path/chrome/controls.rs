//! The toolbar's controls by index: their marks, the actions they emit and the keyboard's walk.
use crate::window::startup::View;

pub(crate) const MODES: [(usize, View); 4] = [
    (5, View::List),
    (6, View::Columns),
    (7, View::Grid),
    (8, View::Dual),
];

pub(crate) fn action_label(catalog: &flea::i18n::I18n, action: &str) -> String {
    let key = match action {
        "back" => "historyBack",
        "up" => "parent",
        "copyAddress" => "copydirpath",
        other => other,
    };
    catalog.tr(&format!("keys.action.{key}"))
}

/// The copy mark immediately after the path.
pub const COPY: usize = 10;
pub(crate) const PREVIEW: usize = 11;
/// The sidebar toggle sits at the leading edge of the toolbar, appended here so every earlier index keeps its place.
pub const SIDEBAR: usize = 12;
/// The window's own buttons follow every toolbar control, drawn at whichever edge the desktop's layout names.
pub(crate) const MINIMIZE: usize = 13;
pub(crate) const MAXIMIZE: usize = 14;
pub(crate) const FULLSCREEN: usize = 15;
pub(crate) const CLOSE: usize = 16;
pub(crate) const CONTROL_COUNT: usize = 17;

pub const GLYPHS: [&str; CONTROL_COUNT] = [
    "arrow-left",
    "arrow-up",
    "search",
    "filter",
    "sort",
    "list",
    "columns",
    "grid",
    "dual",
    "sliders",
    "copy",
    "eye",
    "sidebar",
    "window-minimize",
    "window-maximize",
    "window-fullscreen",
    "window-close",
];
pub const ACTIONS: [&str; CONTROL_COUNT] = [
    "back",
    "up",
    "search",
    "filter",
    "sortNext",
    "viewList",
    "viewColumns",
    "viewGrid",
    "viewDual",
    "settings",
    "copyAddress",
    "togglePreview",
    "sidebar",
    "minimizeWindow",
    "toggleMaximize",
    "toggleFullscreen",
    "closeWindow",
];
/// The order the keyboard walks the toolbar, as it stands left to right: the copy mark follows the path.
pub const ORDER: [usize; MINIMIZE] = [SIDEBAR, 0, 1, COPY, 2, 3, 4, 5, 6, 7, 8, PREVIEW, 9];
