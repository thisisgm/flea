//! Advance a filtered viewport by the missing raw indices it draws.
use super::{scrollbar::Scrolled, view::ListingView};
use crate::list::pane::Held;
use gpui::{Context, Window};
use std::ops::Range;

impl ListingView {
    pub(crate) fn reveal_pending(&self) -> bool {
        self.surface.reveal_after_layout.is_some()
    }

    pub(crate) fn clear_pending_layout(&mut self) {
        self.surface.reveal_after_layout = None;
        self.surface.refill_after_layout = None;
    }

    // Use the body bounds from this frame after a resize, view switch, or query strip change.
    pub(super) fn refill_after_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let size = window.viewport_size();
        let grid = self.view_mode() == "grid";
        let resized = self.surface.viewport_size.replace(size).is_some_and(|old| {
            size.height > old.height || size.width > old.width || (grid && size.width != old.width)
        });
        let pending = self.surface.refill_after_layout.take();
        let reveal = self.surface.reveal_after_layout.is_some();
        let generation = if resized {
            self.generation()
        } else if let Some(generation) = pending {
            generation
        } else if reveal {
            self.generation()
        } else {
            return;
        };
        let view = cx.entity().downgrade();
        window.defer(cx, move |_, cx| {
            let _ = view.update(cx, |view, cx| {
                let mut moved = false;
                if view.surface.reveal_after_layout.is_some() {
                    let before = view.scroll_y();
                    let measured = if view.view_mode() == "grid" {
                        view.surface.state.borrow().scroll
                    } else {
                        view.state.borrow().drawn.scroll_y
                    };
                    view.set_scroll(measured);
                    moved = view.scroll_y() != before;
                    if !view.listing().is_pending() && view.generation() == generation {
                        view.surface.reveal_after_layout = None;
                    }
                    if moved {
                        cx.notify();
                    }
                }
                if view.generation() != generation {
                    return;
                }
                if let Some(line) = view.visible_window_request() {
                    cx.emit(Scrolled(Some(line)));
                } else if moved {
                    cx.emit(Scrolled(None));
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
    pub(crate) fn reconcile_cleared_window(
        &mut self,
        previous: std::rc::Rc<Held>,
        leaf_row: Option<usize>,
    ) -> Option<bool> {
        if self.surface.filter_cleared != Some(self.generation()) {
            return None;
        }
        let mut visible = self.visible_range();
        let next = self.listing().held();
        if covers(&next, &visible) {
            return None;
        }
        // A pending path gets its row first, then the picker refills the visible rows.
        if leaf_row.is_some_and(|row| next.row(row).is_some()) {
            return Some(true);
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
