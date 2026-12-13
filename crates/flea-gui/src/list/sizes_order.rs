use super::{Reply, CAP};
use crate::{
    list::pane::Held,
    navigation::{folder_state::Order, sort::DirSizes},
    state::Shell,
};
use gpui::{Context, Window};
use std::collections::HashSet;

#[derive(Clone, Copy, PartialEq, Eq)]
struct SizeOrder {
    order: Order,
    folders_first: bool,
    group_by_kind: bool,
    hidden_last: bool,
}

type RowSize<'a> = (&'a str, u64);

impl SizeOrder {
    fn inversions<'a>(
        self,
        held: &'a Held,
        sizes: &'a DirSizes,
    ) -> impl Iterator<Item = [RowSize<'a>; 2]> {
        let mut previous = None;
        let mut partition = None;
        held.rows.iter().enumerate().filter_map(move |(at, row)| {
            let (parent, leaf) = row.name.rsplit_once('/').unwrap_or(("", &row.name));
            let grouped = self.folders_first || self.group_by_kind;
            let bucket = (
                parent,
                self.hidden_last && leaf.starts_with('.'),
                grouped && row.dir,
            );
            if partition != Some(bucket) {
                partition = Some(bucket);
                previous = None;
            }
            let bytes = if row.dir {
                sizes.answered(held.index_at(at))?.bytes
            } else if grouped {
                // A file cannot share a folder's size partition when folders or kinds are grouped.
                return None;
            } else {
                row.size
            };
            let current = (row.name.as_str(), bytes);
            let prior: RowSize<'_> = previous.replace(current)?;
            let inverted = if self.order.desc {
                prior.1 < bytes
            } else {
                prior.1 > bytes
            };
            inverted.then_some([prior, current])
        })
    }
}

#[derive(Default)]
pub(super) struct Guard {
    order: Option<SizeOrder>,
    attempted: HashSet<[(String, u64); 2]>,
}

impl Guard {
    fn remember_inversions(&mut self, order: SizeOrder, held: &Held, sizes: &DirSizes) -> bool {
        if self.order != Some(order) {
            self.order = Some(order);
            self.attempted.clear();
        }
        let mut changed = false;
        // Names and byte counts survive renumbering and overlapping held windows.
        for pair in order.inversions(held, sizes) {
            changed |= self
                .attempted
                .insert(pair.map(|(name, bytes)| (name.to_owned(), bytes)));
        }
        changed
    }
}

impl Shell {
    pub(crate) fn settle_size_order(
        &mut self,
        side: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        if host.nav.order.key != "size"
            || host.pane.state.search
            || host.stopped
            || host.nav.holds_sort()
            || host.nav.busy(&host.pane)
            || host.nav.sort_snapshot(&host.pane).is_err()
            || host.sizes.dir_sizes().has_pending()
        {
            return;
        }
        let order = {
            let folders = host.nav.folders.borrow();
            SizeOrder {
                order: host.nav.order,
                folders_first: folders.folders_first,
                group_by_kind: folders.group_by_kind,
                hidden_last: folders.hidden_last,
            }
        };
        if host
            .sizes
            .size_order
            .remember_inversions(order, &host.pane.held, &host.sizes.sizes)
        {
            host.nav.settle_size_order(&mut host.pane, &host.selected);
            self.run_navigation(side, window, cx);
        }
    }

    pub(crate) fn list_details(
        &mut self,
        side: usize,
        reply: Reply,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(host) = self.panes[side].as_mut() else {
            return false;
        };
        if host.pane.busy() || host.stopped {
            return false;
        }
        match reply {
            Reply::Filesystem { path, class } if path == host.path => {
                let answer = (path, class);
                if host.sizes.class.as_ref() != Some(&answer) {
                    host.sizes.class = Some(answer);
                    host.sizes.key = None;
                    cx.notify();
                }
            }
            Reply::Sized { listing, row, size }
                if host.sizes.held.listing == host.pane.held.listing
                    && host.sizes.path == host.path
                    && listing.is_none_or(|listing| listing == host.pane.held.listing) =>
            {
                let Some(at) = host.sizes.waiting.iter().position(|asked| *asked == row) else {
                    return false;
                };
                host.sizes.waiting.swap_remove(at);
                host.sizes.sizes.remember(row, size, CAP);
                let mut list = host.list.borrow_mut();
                list.view.folder_size(host.pane.held.listing, row, size);
                list.retain_folder_sizes(&host.sizes.sizes);
                cx.notify();
                return host.nav.order.key == "size" && host.sizes.waiting.is_empty();
            }
            _ => {}
        }
        false
    }
}

#[cfg(test)]
#[path = "sizes_order_tests.rs"]
mod tests;
