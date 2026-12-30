//! A complete answer publishes once; an in-place update retains the viewport.
use super::*;
use flea::protocol::FolderFacts;

// The GUI holds a window of rows, so use the old listing's total to identify large folders.
const TRIM_MIN_ROWS: usize = 10_000;

impl Drop for Held {
    fn drop(&mut self) {
        // Release row buffers before scheduling the background trim.
        self.rows = Vec::new();
        crate::heap_trim::finish_drop((self as *const Self).cast());
    }
}

impl Pane {
    pub fn receive_at(&mut self, reply: Reply, now: u64) -> Result<bool, String> {
        self.receive_listing_reply(reply, FolderFacts::default(), now)
    }

    pub(crate) fn receive_listing_reply(
        &mut self,
        reply: Reply,
        folder: FolderFacts,
        now: u64,
    ) -> Result<bool, String> {
        match reply {
            Reply::Listed { path, total } => {
                if let Some(pending) = &mut self.swap.pending {
                    // A Back reply can still be followed by its retry. The top window now owes that listing.
                    if pending.options.start_at_top
                        && pending.retained_start == Some(0)
                        && path == pending.path
                    {
                        self.requests.cancel();
                        pending.ready = None;
                        pending.retained_start = None;
                    }
                    if pending.ready.is_none() {
                        pending.total = (path.is_empty() || path == pending.path).then_some(total);
                        pending.folder = if path == pending.path {
                            folder
                        } else {
                            FolderFacts::default()
                        };
                    }
                } else {
                    self.swap.unheld_total =
                        (path.is_empty() || path == self.path).then_some(total);
                    // Each accepted sort answers one listed line, so its asked count becomes the pair's own here.
                    self.swap.unheld_own = match self.swap.sorts_out.pop_front() {
                        Some(first) => Own::Sort(first),
                        None => Own::Listing(self.swap.listing_first),
                    };
                }
                Ok(false)
            }
            Reply::Rows {
                start,
                rows,
                listing,
            } => {
                if self.first_rows_at == 0 && !rows.is_empty() {
                    self.first_rows_at = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(1, |since| since.as_millis().max(1) as u64);
                }
                self.take_rows(start, rows, listing, now)
            }
            Reply::Error {
                operation,
                path,
                message,
                mode,
            } => Ok(self.fail(&operation, &path, &message, mode, now)),
            _ => Ok(false),
        }
    }

    pub(super) fn replace_listing(&mut self, held: Rc<Held>, leaving_folder: bool) {
        let previous = std::mem::replace(&mut self.held, held);
        let trim = leaving_folder && previous.total >= TRIM_MIN_ROWS;
        let Some(executor) = self.clock.executor().filter(|_| trim) else {
            return;
        };
        if Rc::strong_count(&previous) == 1 {
            drop(previous);
            crate::heap_trim::schedule_give_back(executor);
        } else {
            crate::heap_trim::trim_on_drop(Rc::as_ptr(&previous).cast(), executor);
            drop(previous);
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
        self.held = Rc::new(held);
        self.swap.own_landings += 1;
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
        } else if !pending.options.contents_refresh {
            self.scroll_y = held.start as f32 * self.row_height;
        }
        self.cursor = cursor;
        self.scroll_extent = None;
        let leaving_folder = self.listed.as_deref() != Some(pending.path.as_str());
        self.path = pending.path;
        self.named = true;
        self.listed = Some(self.path.clone());
        self.folder_identity = pending.folder.identity;
        self.open_folders = pending.folder.open;
        self.swap.listing_first = pending.first;
        self.swap.own_landings += usize::from(!pending.options.watched);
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
        self.replace_listing(Rc::new(held), leaving_folder);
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
#[path = "pane_trim_tests.rs"]
mod trim_tests;
