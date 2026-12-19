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

use super::{whole_lines, Frame, PaneInput, Pull};

impl PaneInput {
    /// Keep the cursor in the viewport unless scrollKeepsCursor preserves its row.
    pub fn scrolled(&mut self, scroll: f32, cursor: &mut usize) {
        if self.scroll_cursor == ScrollCursor::Keep {
            return;
        }
        let views = |frame: Frame| {
            self.shown
                .as_ref()
                .map_or(frame.total, |s| s.len().min(frame.total))
        };
        let Some(mut frame) = self.frame.filter(|&frame| views(frame) > 0) else {
            return;
        };
        // Under a filter the clamp moves over the shown rows only, never onto a hidden one.
        frame.total = views(frame);
        frame.scroll = scroll;
        let columns = frame.columns.max(1);
        let (top, bottom) = whole_lines(frame, scroll);
        let first = top * columns;
        let last = ((bottom + 1) * columns - 1).min(frame.total - 1);
        let first = first.min(last);
        let was = self.view_index(*cursor);
        let to = was.clamp(first, last);
        if to != was {
            let from = self.take_pull(*cursor, frame.listing).unwrap_or(*cursor);
            *cursor = self.index(to);
            self.pulled = Some(Pull {
                from,
                to: *cursor,
                listing: frame.listing,
            });
        }
    }
}

impl crate::state::Shell {
    /// Sync the List and Dual panes before input can move their cursor.
    pub(crate) fn sync_scroll_keeps_cursor(&mut self) {
        let keep = self
            .launch
            .settings
            .data
            .get("scrollKeepsCursor")
            .and_then(flea::jsondoc::Json::as_bool)
            == Some(true)
            && matches!(
                self.shown_view(),
                crate::window::startup::View::List | crate::window::startup::View::Dual
            );
        let scroll_cursor = if keep {
            ScrollCursor::Keep
        } else {
            ScrollCursor::Pull
        };
        for host in self.panes.iter_mut().flatten() {
            // Clear a pull from earlier scrolling before the next Shift+move.
            if scroll_cursor != host.input.scroll_cursor && keep {
                host.input.pulled = None;
            }
            host.input.scroll_cursor = scroll_cursor;
        }
    }
}
