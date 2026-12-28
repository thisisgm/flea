//! Advance a filtered viewport by the missing raw indices it draws.
use super::{scrollbar::Scrolled, view::ListingView};
use crate::list::pane::Held;
use gpui::{Context, Window};
use std::ops::Range;

pub(crate) struct LayoutMeasured;
impl gpui::EventEmitter<LayoutMeasured> for ListingView {}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SwitchReveal {
    AwaitingLayout,
    AwaitingLayoutQuiet,
    AwaitingLayoutNoReveal,
    Measured,
    MeasuredQuiet,
}

impl SwitchReveal {
    pub(super) fn quiet(self) -> Self {
        match self {
            Self::AwaitingLayout | Self::AwaitingLayoutQuiet => Self::AwaitingLayoutQuiet,
            Self::AwaitingLayoutNoReveal => Self::AwaitingLayoutNoReveal,
            Self::Measured | Self::MeasuredQuiet => Self::MeasuredQuiet,
        }
    }
    pub(super) fn cancel_reveal(self) -> Option<Self> {
        match self {
            Self::AwaitingLayout | Self::AwaitingLayoutQuiet | Self::AwaitingLayoutNoReveal => {
                Some(Self::AwaitingLayoutNoReveal)
            }
            Self::Measured | Self::MeasuredQuiet => None,
        }
    }
    fn measured(self) -> Option<Self> {
        match self {
            Self::AwaitingLayout | Self::Measured => Some(Self::Measured),
            Self::AwaitingLayoutQuiet | Self::MeasuredQuiet => Some(Self::MeasuredQuiet),
            Self::AwaitingLayoutNoReveal => None,
        }
    }
    fn awaiting_layout(self) -> bool {
        matches!(
            self,
            Self::AwaitingLayout | Self::AwaitingLayoutQuiet | Self::AwaitingLayoutNoReveal
        )
    }
    fn reveals(self) -> bool {
        !matches!(self, Self::AwaitingLayoutNoReveal)
    }
    fn quiet_refusal(self) -> bool {
        matches!(self, Self::AwaitingLayoutQuiet | Self::MeasuredQuiet)
    }
    fn allows_refill(self) -> bool {
        matches!(self, Self::AwaitingLayout | Self::Measured)
    }
}

impl ListingView {
    pub(crate) fn reveal_pending(&self) -> bool {
        self.surface
            .reveal_after_layout
            .is_some_and(SwitchReveal::reveals)
    }

    pub(crate) fn awaiting_switch_layout(&self) -> bool {
        self.surface
            .reveal_after_layout
            .is_some_and(SwitchReveal::awaiting_layout)
    }

    pub(crate) fn suppress_pending_refill(&mut self) {
        self.surface.refill_after_layout = None;
        self.surface.reveal_after_layout =
            self.surface.reveal_after_layout.map(SwitchReveal::quiet);
    }

    pub(super) fn prepaint_reveal(&self, held: &Held) -> Option<crate::list::Reveal> {
        let state = self.surface.reveal_after_layout?;
        if !state.reveals() {
            return Some(crate::list::Reveal::Clamp);
        }
        let rank = self.drawn_cursor_rank().unwrap_or(0);
        if !state.quiet_refusal() || held.row(self.listing().cursor()).is_some() {
            return Some(crate::list::Reveal::Contain(rank));
        }
        if let Some(shown) = self.shown() {
            let first = shown.iter().position(|&index| held.row(index).is_some());
            let last = shown.iter().rposition(|&index| held.row(index).is_some());
            if let (Some(first), Some(last)) = (first, last) {
                return Some(crate::list::Reveal::Top { first, last });
            }
            Some(crate::list::Reveal::Contain(rank))
        } else if !held.rows.is_empty() {
            Some(crate::list::Reveal::Top {
                first: held.start,
                last: held.start + held.rows.len() - 1,
            })
        } else {
            Some(crate::list::Reveal::Contain(rank))
        }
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
                let prior = view.surface.reveal_after_layout;
                let was_unmeasured = prior.is_some_and(SwitchReveal::awaiting_layout);
                let allow_refill =
                    resized || pending.is_some() || prior.is_some_and(SwitchReveal::allows_refill);
                let mut moved = false;
                if let Some(state) = prior {
                    let before = view.scroll_y();
                    let measured = if view.view_mode() == "grid" {
                        view.surface.state.borrow().scroll
                    } else {
                        view.state.borrow().drawn.scroll_y
                    };
                    if state.reveals() || measured != view.scroll_y() {
                        view.set_scroll(measured);
                        moved = view.scroll_y() != before;
                    }
                    view.surface.reveal_after_layout =
                        if !view.listing().is_pending() && view.generation() == generation {
                            None
                        } else {
                            state.measured()
                        };
                    if moved {
                        cx.notify();
                    }
                }
                if was_unmeasured && view.listing().is_pending() {
                    cx.emit(LayoutMeasured);
                }
                if view.generation() != generation || view.listing().is_pending() {
                    return;
                }
                if allow_refill && let Some(line) = view.visible_window_request() {
                    cx.emit(Scrolled(Some(line)));
                } else if allow_refill && moved {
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
