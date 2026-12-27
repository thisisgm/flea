//! Advance a filtered viewport by the missing raw indices it draws.
use super::{pictures::RequestLine, view::ListingView};
use crate::list::pane::Held;
use gpui::{Context, Window};
use std::ops::Range;

impl ListingView {
    // The other view may have stale bounds or may be laying out for the first time.
    pub(super) fn refill_after_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let size = window.viewport_size();
        let grew = self
            .surface
            .viewport_size
            .replace(size)
            .is_some_and(|old| size.width > old.width || size.height > old.height);
        let switch = self.surface.refill_after_layout.take();
        if !grew && switch.is_none() {
            return;
        }
        let generation = switch.unwrap_or_else(|| self.generation());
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
        let visible = self.visible_range();
        if covers(&held, &visible) {
            return None;
        }
        let count = self.window_size();
        let start = visible
            .start
            .saturating_sub(count.saturating_sub(visible.len()) / 2);
        self.listing().window_request(start, count)
    }

    pub(crate) fn visible_range(&self) -> Range<usize> {
        let held = self.listing().held();
        let total = self.shown().map_or(held.total, <[usize]>::len);
        let tagged = self.surface.tagged == Some(held.listing);
        self.viewport_at(total, 0, None, false, tagged).1
    }

    pub(crate) fn newly_visible_matches_missing(&self, previous: &Range<usize>) -> bool {
        let Some(shown) = self.shown() else {
            return false;
        };
        let held = self.listing().held();
        self.visible_range()
            .any(|at| !previous.contains(&at) && held.row(shown[at]).is_none())
    }

    // A late filtered reply can arrive after the plain viewport is already usable.
    pub(crate) fn reconcile_cleared_window(&mut self, previous: std::rc::Rc<Held>) -> Option<bool> {
        if self.surface.filter_cleared != Some(self.generation()) {
            return None;
        }
        let mut visible = self.visible_range();
        let next = self.listing().held();
        if covers(&next, &visible) {
            return None;
        }
        let progress = visible
            .clone()
            .any(|i| previous.row(i).is_none() && next.row(i).is_some());
        if !progress && visible.any(|i| previous.row(i).is_some() && next.row(i).is_none()) {
            self.listing_mut().restore_held(previous);
        }
        Some(progress)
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
        shown.get(self.visible_range())
    }
}

fn covers(held: &Held, visible: &Range<usize>) -> bool {
    visible.is_empty()
        || if held.indexed() {
            visible.clone().all(|i| held.row(i).is_some())
        } else {
            visible.start >= held.start && visible.end <= held.start + held.rows.len()
        }
}
