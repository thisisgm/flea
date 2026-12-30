//! What a committed listing owes: the Back landing, the deep target, the anchor and the held sort.
use super::{history::join, line::Landing, Command, Navigator};
use crate::{
    backend::Located,
    pane::{Kind, Pane},
};

impl Navigator {
    pub(crate) fn accept_numbered_listing(&mut self) {
        // The reply belongs to the list in the queue. Earlier sorts can no longer land.
        let chosen = self
            .orders
            .requests
            .iter()
            .rev()
            .find(|request| request.sort)
            .filter(|request| request.chosen)
            .map(|request| request.order);
        self.orders.requests.retain(|request| !request.sort);
        if let Some(request) = self.orders.requests.back_mut() {
            request.chosen |= chosen == Some(request.order);
        }
    }

    // Called after every reply the pane took; a new commit count means a listing landed.
    pub fn after_reply(&mut self, pane: &mut Pane, before: &str, selected: &mut Vec<usize>) {
        self.sync_orders(pane);
        self.settle_creation_listed(pane);
        let commits = pane.swap.counters.commits;
        if commits != self.seen {
            self.seen = commits;
            self.watch.landed(pane.now());
            if self.pay_refresh(pane) {
                return;
            }
            if pane.path() != before {
                self.watch.left();
                self.deletion_anchor = None;
                self.grid_landing = None;
            }
            if self
                .anchor
                .as_ref()
                .is_some_and(|anchor| anchor.path != pane.path())
            {
                self.discard_anchor();
            }
            self.land_restore(pane);
            self.landing_select(pane, selected);
            self.land_reload(pane);
            self.land_anchor(pane, selected);
            if let Some(at) = self.menus.landed(pane) {
                self.background_at = Some(at);
            }
            if let Some(preference) = self.preference.take()
                && preference.path == pane.path()
            {
                preference.apply(pane, selected);
            }
            // An own delete answered while this listing was out re-reads now, so its replacement row is selected.
            if self
                .deletion_anchor
                .as_ref()
                .is_some_and(|anchor| anchor.path == pane.path())
            {
                let _ = self.reread(pane, &[], false, true);
            }
        } else {
            if let Some(cursor) = pane
                .swap
                .pending
                .as_ref()
                .and_then(|pending| pending.retained_cursor)
                && let Some(anchor) = self.anchor.as_mut()
            {
                anchor.index = cursor;
            }
            if let Some(start) = pane
                .swap
                .pending
                .as_ref()
                .and_then(|pending| pending.retained_start)
                && let Some(request) = pane.anchor_window(start)
            {
                self.emit(Command::Window {
                    start: request.start,
                    count: request.count,
                });
            }
            self.locate_parked(pane);
            if !pane.busy() {
                self.landing_select(pane, selected);
            }
        }
        let now = pane.now();
        self.settle(pane, now);
    }

    // Name, then clamped index, then the top; a walk or an empty listing keeps the commit's own cursor.
    fn land_restore(&mut self, pane: &mut Pane) {
        let Some(restore) = self.restore.take() else {
            return;
        };
        let total = pane.held.total;
        if restore.entry.path != pane.path() || pane.state.search || total == 0 {
            return;
        }
        let name = restore.entry.name.as_str();
        pane.cursor = super::anchor::index_of(pane, name)
            .unwrap_or_else(|| restore.entry.index.min(total - 1));
        pane.reveal_cursor();
        pane.requests.initial_first = Some((pane.scroll_y / pane.row_height()).floor() as usize);
        self.owe_line(pane, restore.entry.line);
    }

    fn land_anchor(&mut self, pane: &mut Pane, selected: &mut Vec<usize>) {
        let Some(mut anchor) = self.anchor.take() else {
            return;
        };
        if anchor.need_paths.is_some() {
            self.anchor = Some(anchor);
            return;
        }
        let paths = anchor.apply(pane, selected);
        if paths.is_none() && anchor.locate.is_none() && anchor.had_marks && anchor.lone {
            self.lone_mark = selected.first().copied();
        }
        if anchor.landed {
            self.grid_landing = anchor.grid_offset.map(|offset| Landing {
                listing: pane.held.listing,
                cursor: pane.cursor,
                offset,
                whole: false,
            });
        }
        if let Some(paths) = paths {
            let id = self.next_locate();
            anchor.locate = Some(id);
            self.anchor = Some(anchor);
            self.emit(Command::LocateMany { paths, id });
        } else if anchor.locate.is_some() {
            self.anchor = Some(anchor);
        }
    }

    // A Back whose first window lacks the owed name asks where it is; the rows wait for its window.
    fn locate_parked(&mut self, pane: &Pane) {
        let Some(pending) = pane.swap.pending.as_ref() else {
            return;
        };
        let (Some(ready), Some(_)) = (pending.ready.as_ref(), pending.parked_until) else {
            return;
        };
        let Some(restore) = self.restore.as_mut() else {
            return;
        };
        if restore.locate.is_some() || restore.entry.path != pending.path {
            return;
        }
        let path = join(&restore.entry.path, &restore.entry.name);
        restore.locate = Some(path.clone());
        restore.total = ready.total;
        self.emit(Command::Locate { path });
    }

    // The locate reply for a waiting landing fetches the window holding the row, or the clamped index on a miss.
    pub fn take_located(
        &mut self,
        pane: &mut Pane,
        directory: &str,
        path: &str,
        index: i64,
    ) -> bool {
        let Some(restore) = self.restore.as_mut() else {
            return false;
        };
        if restore.fetched
            || restore.locate.as_deref() != Some(path)
            || restore.entry.path != directory
            || restore.total == 0
        {
            return false;
        }
        let total = restore.total;
        let index = usize::try_from(index)
            .ok()
            .filter(|index| *index < total)
            .unwrap_or_else(|| restore.entry.index.min(total - 1));
        restore.fetched = true;
        if let Some(request) = pane.anchor_window(index) {
            self.emit(Command::Window {
                start: request.start,
                count: request.count,
            });
        }
        true
    }

    // Only the anchor's own batch reply resolves it; a refused one lands what is already kept.
    pub fn take_located_many(
        &mut self,
        pane: &mut Pane,
        reply: &Located,
        id: u64,
        selected: &mut Vec<usize>,
        band_marks: Option<(&mut Vec<usize>, &mut bool, bool)>,
    ) -> bool {
        let Some(anchor) = self.anchor.as_mut() else {
            return false;
        };
        if anchor.locate != Some(id) || anchor.locate_done || reply.directory != pane.path() {
            return false;
        }
        let matches = if reply.ok {
            reply.matches.as_slice()
        } else {
            &[]
        };
        anchor.located(pane, matches, selected, band_marks);
        if anchor.lone {
            self.lone_mark = selected.first().copied();
        }
        self.anchor = None;
        true
    }

    pub(crate) fn has_pending_locate(&self) -> bool {
        self.anchor
            .as_ref()
            .is_some_and(|anchor| anchor.locate.is_some())
    }

    // A listing that ended in a refusal owes no landing, and its anchor must not hold the watch forever.
    pub fn after_failure(&mut self, pane: &mut Pane, operation: &str) {
        // A refused window never brings the row, so a later one must not move the Grid to its line.
        if operation == "window" && pane.held.row(pane.cursor).is_none() {
            self.grid_landing = None;
        }
        if matches!(operation, "locate" | "window" | "backend" | "stale")
            && self.select_locate.is_some()
        {
            self.drop_select();
        }
        if operation == "sort" {
            self.clear_size_sort();
            if let Some(at) = self.orders.requests.iter().position(|request| request.sort) {
                self.orders.requests.remove(at);
            }
            self.order = self
                .orders
                .requests
                .back()
                .map(|request| request.order)
                .unwrap_or(self.drawn_order());
        }
        if operation == "paths" && self.gate.paths_pending {
            if self.consume_orphan_paths() {
                return;
            }
            if self.has_size_sort() {
                self.anchor = None;
                self.gate.paths_pending = false;
            } else {
                self.take_paths(pane, &[], &[]);
            }
            return;
        }
        let ended = !pane.busy() && matches!(pane.state.kind, Kind::Error | Kind::Locked);
        self.menus.failed(operation, ended);
        if ended {
            self.watch.landed(pane.now());
            self.refresh_owed = None;
            self.cancel_refresh_rename();
            if self.creation_select.is_some() {
                self.drop_select();
            }
            self.select_locate = None;
            self.orders.requests.clear();
            self.order = self.drawn_order();
            self.orders.path = pane.path().into();
            self.restore = None;
            // A failed reload owes no notice, so a later landing of the same folder must not spend it.
            self.reload_from = None;
            self.reload_changed = None;
            // Only a failed Esc relist drops the cursor file; any other ended listing keeps it armed (ui/js/Swap.js failListing).
            if std::mem::take(&mut self.relisting) {
                self.drop_select();
            }
            self.deletion_anchor = None;
            if self
                .anchor
                .as_ref()
                .is_some_and(|anchor| anchor.need_paths.is_none())
            {
                self.anchor = None;
            }
        }
        // The names on disk changed in a way no reply listed, so re-read the listing and select nothing.
        if matches!(operation, "rename-kept" | "rename-stranded") {
            let _ = self.refresh(pane, None);
        }
    }
}

#[cfg(test)]
#[path = "landing_window_tests.rs"]
mod window_tests;
