//! Resolve the operable cursor file before opening it.
use super::*;

// The cursor row's path and whether Quick Look owns it, when the pane is idle and the row is a loaded file.
pub(super) fn file_row(shell: &Shell, side: usize) -> Option<(String, bool)> {
    let host = shell.panes[side].as_ref()?;
    if host.pane.busy()
        || host.stopped
        || !host
            .search
            .owner
            .operable(host.pane.held.listing, host.pane.cursor)
    {
        return None;
    }
    let row = host.pane.held.row(host.pane.cursor)?;
    if row.dir || row.name.is_empty() {
        return None;
    }
    // Nav.js:239: an AppImage is a program first, so it asks on the run card instead.
    let archive = quick_look_kind(&row.icon, &row.name, false) == State::Archive
        && !row.name.to_ascii_lowercase().ends_with(".appimage");
    Some((join(host.pane.path(), &row.name), archive))
}

pub(super) fn archive_path(path: &str) -> bool {
    quick_look_kind("", path, false) == State::Archive
        && !path.to_ascii_lowercase().ends_with(".appimage")
}

impl Shell {
    /// Opener.qml open: one flea --open per pane at a time; a second press while one is out says so and runs nothing.
    pub(crate) fn open_file(
        &mut self,
        side: usize,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if path.starts_with('/')
            && archive_path(&path)
            && self.archive_parent_read_only(side, &path)
        {
            self.preview_archive_path(side, &path, window, cx);
        } else if !self.extract_opened(side, &path, window, cx) {
            self.open_paths(side, vec![path], false, window, cx);
        }
    }
}
