//! What a scroll does to the cursor, set per window from Settings > View.

#[cfg(test)]
#[path = "scroll_sync_tests.rs"]
mod scroll_sync_tests;
#[cfg(test)]
#[path = "scrolled_tests.rs"]
mod scrolled_tests;

/// What a wheel or scrollbar move does to the cursor, from ui.json "scrollKeepsCursor".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ScrollCursor {
    /// The cursor is pulled into the rows left in view.
    #[default]
    Pull,
    /// The cursor stays on its row, even once that row is scrolled out of sight.
    Keep,
}

impl crate::state::Shell {
    /// Settings > View "Scrolling leaves the cursor in place", per window, read before any wheel or scrollbar move:
    /// on every frame and as soon as the settings change. The List and Grid panes take it, never Columns.
    pub(crate) fn sync_scroll_keeps_cursor(&mut self) {
        let keep = self
            .launch
            .settings
            .data
            .get("scrollKeepsCursor")
            .and_then(flea::jsondoc::Json::as_bool)
            == Some(true)
            // Columns keeps its own cursor rule, so its row-drag scroll still pulls the cursor along.
            && self.shown_view() != crate::window::startup::View::Columns;
        for host in self.panes.iter_mut().flatten() {
            // A pull left by a scroll before the switch would start the next Shift+move from the old cursor.
            let scroll_cursor = if keep {
                ScrollCursor::Keep
            } else {
                ScrollCursor::Pull
            };
            if scroll_cursor != host.input.scroll_cursor && keep {
                host.input.pulled = None;
            }
            host.input.scroll_cursor = scroll_cursor;
        }
    }
}
