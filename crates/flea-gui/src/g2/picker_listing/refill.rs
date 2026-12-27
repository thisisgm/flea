//! Advance a filtered viewport by the missing raw indices it draws.
use super::{pictures::RequestLine, view::ListingView};
use crate::list::pane::Held;
use gpui::{Context, Window};

impl ListingView {
    // The other view may have stale bounds or may be laying out for the first time.
    pub(super) fn refill_after_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(generation) = self.surface.refill_after_layout.take() else {
            return;
        };
        let view = cx.entity().downgrade();
        window.defer(cx, move |_, cx| {
            let _ = view.update(cx, |view, cx| {
                if view.generation() == generation
                    && let Some(line) = view.visible_window_request()
                {
                    cx.emit(RequestLine(line));
                }
            });
        });
    }

    pub(crate) fn visible_window_request(&self) -> Option<String> {
        if self.shown().is_some() {
            return self.filtered_window_request();
        }
        let held = self.listing().held();
        let tagged = self.surface.tagged == Some(held.listing);
        let (_, visible) = self.viewport_at(held.total, 0, None, false, tagged);
        if visible.is_empty()
            || (!held.indexed()
                && visible.start >= held.start
                && visible.end <= held.start + held.rows.len())
        {
            return None;
        }
        let count = self.window_size();
        let start = visible
            .start
            .saturating_sub(count.saturating_sub(visible.len()) / 2);
        self.listing().window_request(start, count)
    }

    pub(super) fn filtered_window_request(&self) -> Option<String> {
        let held = self.listing().held();
        let mut missing = self
            .visible_matches()?
            .iter()
            .copied()
            .filter(|&i| held.row(i).is_none());
        let first = missing.next()?;
        let (lo, hi) = missing.fold((first, first), |(lo, hi), i| (lo.min(i), hi.max(i)));
        self.listing()
            .window_request(lo, (hi - lo + 1).min(self.window_size()))
    }

    // Keep visible matches across bounded replies when one raw window cannot cover the viewport.
    pub(crate) fn retain_filtered_window(&mut self, previous: &Held) -> bool {
        let Some(visible) = self.visible_matches() else {
            return false;
        };
        let next = self.listing().held();
        let progress = visible
            .iter()
            .any(|&i| previous.row(i).is_none() && next.row(i).is_some());
        if visible
            .iter()
            .any(|&i| next.row(i).is_none() && previous.row(i).is_some())
        {
            let mut indices = visible.to_vec();
            indices.push(self.listing().cursor());
            indices.sort_unstable();
            indices.dedup();
            let rows = indices
                .into_iter()
                .filter_map(|i| {
                    let mut row = next.row(i).or_else(|| previous.row(i)).cloned()?;
                    row.listing_index = Some(i);
                    Some(row)
                })
                .collect();
            self.listing_mut().hold_visible_rows(rows);
        }
        progress
    }

    fn visible_matches(&self) -> Option<&[usize]> {
        let shown = self.shown()?;
        let tagged = self.surface.tagged == Some(self.listing().held().listing);
        let (_, visible) = self.viewport_at(shown.len(), 0, None, false, tagged);
        shown.get(visible)
    }
}
