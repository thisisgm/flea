//! Advance a filtered viewport by the missing raw indices it draws.
use super::{scrollbar::Scrolled, view::ListingView};
use crate::list::pane::Held;
use gpui::{Context, Window};
use std::ops::Range;

pub(crate) struct LayoutMeasured;
impl gpui::EventEmitter<LayoutMeasured> for ListingView {}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SwitchPhase {
    AwaitingLayout,
    AwaitingLayoutQuiet,
    AwaitingLayoutNoReveal,
    Measured,
    MeasuredQuiet,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct SwitchReveal {
    phase: SwitchPhase,
    prior: (usize, usize),
}

impl SwitchReveal {
    pub(super) fn awaiting(prior: Range<usize>) -> Self {
        Self {
            phase: SwitchPhase::AwaitingLayout,
            prior: (prior.start, prior.end),
        }
    }
    pub(super) fn quiet(self) -> Self {
        Self {
            phase: match self.phase {
                SwitchPhase::AwaitingLayout | SwitchPhase::AwaitingLayoutQuiet => {
                    SwitchPhase::AwaitingLayoutQuiet
                }
                SwitchPhase::AwaitingLayoutNoReveal => SwitchPhase::AwaitingLayoutNoReveal,
                SwitchPhase::Measured | SwitchPhase::MeasuredQuiet => SwitchPhase::MeasuredQuiet,
            },
            prior: self.prior,
        }
    }
    pub(super) fn cancel_reveal(self) -> Option<Self> {
        match self.phase {
            SwitchPhase::AwaitingLayout
            | SwitchPhase::AwaitingLayoutQuiet
            | SwitchPhase::AwaitingLayoutNoReveal => Some(Self {
                phase: SwitchPhase::AwaitingLayoutNoReveal,
                prior: self.prior,
            }),
            SwitchPhase::Measured | SwitchPhase::MeasuredQuiet => None,
        }
    }
    fn measured(self) -> Option<Self> {
        let phase = match self.phase {
            SwitchPhase::AwaitingLayout | SwitchPhase::Measured => SwitchPhase::Measured,
            SwitchPhase::AwaitingLayoutQuiet | SwitchPhase::MeasuredQuiet => {
                SwitchPhase::MeasuredQuiet
            }
            SwitchPhase::AwaitingLayoutNoReveal => return None,
        };
        Some(Self {
            phase,
            prior: self.prior,
        })
    }
    fn awaiting_layout(self) -> bool {
        matches!(
            self.phase,
            SwitchPhase::AwaitingLayout
                | SwitchPhase::AwaitingLayoutQuiet
                | SwitchPhase::AwaitingLayoutNoReveal
        )
    }
    fn reveals(self) -> bool {
        !matches!(self.phase, SwitchPhase::AwaitingLayoutNoReveal)
    }
    fn quiet_refusal(self) -> bool {
        matches!(
            self.phase,
            SwitchPhase::AwaitingLayoutQuiet | SwitchPhase::MeasuredQuiet
        )
    }
    fn allows_refill(self) -> bool {
        matches!(
            self.phase,
            SwitchPhase::AwaitingLayout | SwitchPhase::Measured
        )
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
        if !state.quiet_refusal() {
            return Some(crate::list::Reveal::Contain(rank));
        }
        let Some(shown) = self.shown() else {
            if held.rows.is_empty() {
                return Some(crate::list::Reveal::Contain(rank));
            }
            let first = held.start;
            let last = held.start + held.rows.len() - 1;
            let at = (rank >= first && rank <= last).then_some(rank);
            return Some(crate::list::Reveal::Within { at, first, last });
        };
        let prior_start = state.prior.0.min(shown.len());
        let prior_end = state.prior.1.min(shown.len());
        let best = longest_held_run(shown, held, prior_start, prior_end, None);
        let cursor_run = held_run_at(shown, held, rank);
        if let Some((cf, cl)) = cursor_run {
            let prior_len = prior_end.saturating_sub(prior_start).max(1);
            if best.is_none()
                || (cf <= prior_end && cl + 1 >= prior_start)
                || (cl - cf + 1 >= prior_len)
            {
                return Some(crate::list::Reveal::Within {
                    at: Some(rank),
                    first: cf,
                    last: cl,
                });
            }
        }
        if let Some((first, last)) = best {
            let len = last - first + 1;
            if len * 2 >= held.rows.len()
                || (prior_start < prior_end && first <= prior_start && last + 1 >= prior_end)
            {
                return Some(crate::list::Reveal::Within {
                    at: None,
                    first,
                    last,
                });
            }
        }
        let seed = match (best, cursor_run) {
            (Some(b), Some(c)) if c.1 - c.0 + 1 > b.1 - b.0 + 1 => Some(c),
            (Some(b), _) => Some(b),
            (None, c) => c,
        };
        match longest_held_run(shown, held, 0, shown.len(), seed) {
            Some((first, last)) => Some(crate::list::Reveal::Within {
                at: None,
                first,
                last,
            }),
            None => Some(crate::list::Reveal::Contain(rank)),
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

fn held_run_at(shown: &[usize], held: &Held, seed: usize) -> Option<(usize, usize)> {
    if seed >= shown.len() || held.row(shown[seed]).is_none() {
        return None;
    }
    let mut first = seed;
    while first > 0 && held.row(shown[first - 1]).is_some() {
        first -= 1;
    }
    let mut last = seed;
    while last + 1 < shown.len() && held.row(shown[last + 1]).is_some() {
        last += 1;
    }
    Some((first, last))
}

fn longest_held_run(
    shown: &[usize],
    held: &Held,
    mut i: usize,
    end: usize,
    mut best: Option<(usize, usize)>,
) -> Option<(usize, usize)> {
    let mut best_len = best.map_or(0, |(first, last)| last - first + 1);
    while i < end {
        if shown.len() - i <= best_len {
            break;
        }
        if let Some((first, last)) = held_run_at(shown, held, i) {
            let len = last - first + 1;
            if len > best_len {
                best = Some((first, last));
                best_len = len;
            }
            i = last + 1;
        } else {
            i += 1;
        }
    }
    best
}

fn covers(held: &Held, visible: &Range<usize>) -> bool {
    visible.is_empty()
        || if held.indexed() {
            visible.clone().all(|i| held.row(i).is_some())
        } else {
            visible.start >= held.start && visible.end <= held.start + held.rows.len()
        }
}
