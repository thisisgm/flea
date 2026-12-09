//! A complete answer publishes once; an in-place update retains the viewport.
use super::*;

// The GUI holds a window of rows, so use the old listing's total to identify large folders.
const TRIM_MIN_ROWS: usize = 10_000;

impl Pane {
    pub(super) fn replace_listing(&mut self, held: Rc<Held>) {
        let previous = std::mem::replace(&mut self.held, held);
        let trim = previous.total >= TRIM_MIN_ROWS;
        drop(previous);
        if trim {
            crate::heap_trim::give_back();
        }
    }

    /// A retained viewport needs its bounded replacement before any new numbering is published.
    pub(crate) fn retained_window(&self) -> Option<(usize, usize)> {
        if !self.swap.retains_rows() {
            return None;
        }
        let pending = self.swap.pending.as_ref()?;
        if pending.options.independent_viewport {
            return None;
        }
        let held = pending.ready.as_ref()?;
        let cursor = self.landing_cursor(pending, held);
        let scroll = (self.scroll_y + (cursor as f32 - self.cursor as f32) * self.row_height)
            .clamp(
                0.,
                (held.total as f32 * self.row_height - self.height).max(0.),
            );
        let start = (scroll / self.row_height).floor() as usize;
        let end = ((scroll + self.height) / self.row_height).ceil() as usize;
        let end = end.min(held.total);
        (held.total > 0 && (start < held.start || end > held.start + held.rows.len()))
            .then_some((start, cursor))
    }

    /// The numbering a standing filter still owes the ready same-folder listing; no frame draws that listing before it.
    pub(crate) fn filter_owed(&self, now: u64) -> Option<usize> {
        let barrier = self.swap.filter;
        let listing = match (&self.swap.pending, &self.swap.unheld_ready) {
            (Some(pending), _) => {
                pending
                    .ready
                    .as_ref()
                    .filter(|_| pending.path == self.path && !pending.options.search)?
                    .listing
            }
            // A sort's pair renumbers this folder without a swap.
            (None, Some((held, _))) => held.listing,
            (None, None) => return None,
        };
        (barrier.standing && barrier.settled != Some(listing) && now < barrier.until)
            .then_some(listing)
    }

    /// Lands the unheld pair a sort renumbered with, unless the filter barrier still holds it back.
    pub(crate) fn land_unheld(&mut self, now: u64) -> bool {
        if self.filter_owed(now).is_some() {
            return false;
        }
        let Some((held, own)) = self.swap.unheld_ready.take() else {
            return false;
        };
        // A window asked while the barrier held the pair named the old numbering, so it can never be answered.
        self.requests.cancel();
        self.greatest_listing = held.listing;
        self.state.kind = if held.total == 0 {
            Kind::Empty
        } else {
            Kind::Ready
        };
        // Its own window lands the view at its first row (ui/PaneSwap.qml land); a scroll's answer leaves it (takeRows).
        if own != Own::Asked {
            self.cursor = held.start;
            self.scroll_y = held.start as f32 * self.row_height;
        }
        self.replace_listing(Rc::new(held));
        self.scroll_by(0.);
        self.requests.initial_first = Some((self.scroll_y / self.row_height).floor() as usize);
        self.swap.counters.commits += 1;
        self.swap.stamp_rows(now);
        true
    }

    /// The swap's next deadline, or the filter barrier's while it holds the ready listing back.
    pub(crate) fn deadline(&self, now: u64) -> Option<std::time::Duration> {
        if self.filter_owed(now).is_some() {
            return Some(std::time::Duration::from_millis(
                self.swap.filter.until.saturating_sub(now),
            ));
        }
        self.swap.deadline(now)
    }

    pub(crate) fn commit(&mut self, now: u64) -> bool {
        if self.filter_owed(now).is_some() {
            return false;
        }
        let Some(mut pending) = self.swap.pending.take() else {
            return false;
        };
        let Some(held) = pending.ready.take() else {
            self.swap.pending = Some(pending);
            return false;
        };
        let held = pending.following.take().unwrap_or(held);
        let retained = pending.options.in_place && self.swap.holding;
        let cursor = pending
            .retained_cursor
            .unwrap_or_else(|| self.landing_cursor(&pending, &held));
        self.swap.retained_listing = retained.then_some(self.held.listing);
        if retained {
            self.scroll_y = cursor as f32 * self.row_height
                - (self.cursor as f32 * self.row_height - self.scroll_y);
        } else {
            self.scroll_y = held.start as f32 * self.row_height;
        }
        self.cursor = cursor;
        self.scroll_extent = None;
        self.path = pending.path;
        self.named = true;
        self.listed = Some(self.path.clone());
        self.swap.listing_first = pending.first;
        // Wire numbering still changes so stale row actions cannot address newly inserted files.
        self.greatest_listing = held.listing;
        self.state = State {
            kind: if held.total == 0 {
                Kind::Empty
            } else {
                Kind::Ready
            },
            target: self.path.clone(),
            query: pending.options.kept_query,
            search: pending.options.search,
            ..State::default()
        };
        self.replace_listing(Rc::new(held));
        self.scroll_by(0.);
        self.requests.initial_first = Some((self.scroll_y / self.row_height).floor() as usize);
        self.swap.counters.commits += 1;
        self.swap.stamp_rows(now);
        self.swap.end(now, "landed");
        true
    }
}

#[cfg(test)]
#[path = "pane_filter_barrier_tests.rs"]
mod filter_barrier_tests;

#[cfg(test)]
#[test]
fn pane_trims_only_when_replacing_a_large_listing() {
    let calls = crate::heap_trim::calls();
    for total in [TRIM_MIN_ROWS - 1, TRIM_MIN_ROWS, 100_000] {
        let mut pane = Pane::new("/old".into(), 620.);
        let land = |pane: &mut Pane, path: &str, total: usize, listing| {
            assert!(!pane
                .receive_at(
                    Reply::Listed {
                        path: path.into(),
                        total
                    },
                    1
                )
                .unwrap());
            assert!(pane
                .receive_at(
                    Reply::Rows {
                        start: 0,
                        rows: vec![RowFacts::default(); total.min(pane.first_count())],
                        listing,
                    },
                    1,
                )
                .unwrap());
        };
        land(&mut pane, "/old", total, 1);
        let before = crate::heap_trim::calls();
        assert!(pane.begin("/next".into(), Options::default(), 1));
        land(&mut pane, "/next", 0, 2);
        assert_eq!(
            crate::heap_trim::calls() - before,
            usize::from(total >= TRIM_MIN_ROWS)
        );
    }
    assert_eq!(crate::heap_trim::calls() - calls, 2);
}
