use super::{Reply, CAP};
use crate::{
    list::pane::Held,
    navigation::{folder_state::Order, sort::DirSizes},
    state::Shell,
};
use gpui::{Context, Window};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    rc::Rc,
};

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
        let mut previous = HashMap::new();
        held.rows.iter().enumerate().filter_map(move |(at, row)| {
            let (parent, leaf) = row.name.rsplit_once('/').unwrap_or(("", &row.name));
            let grouped = self.folders_first || self.group_by_kind;
            let bucket = (
                parent,
                self.hidden_last && leaf.starts_with('.'),
                grouped && row.dir,
            );
            let bytes = if row.dir {
                sizes.answered(held.index_at(at))?.byte_count()?
            } else if grouped {
                // A file cannot share a folder's size partition when folders or kinds are grouped.
                return None;
            } else {
                row.size
            };
            let current = (row.name.as_str(), bytes);
            let prior: RowSize<'_> = previous.insert(bucket, current)?;
            let inverted = if self.order.desc {
                prior.1 < bytes
            } else {
                prior.1 > bytes
            };
            inverted.then_some([prior, current])
        })
    }
}

type Inversion = [(String, u64); 2];

#[derive(Default)]
pub(super) struct Guard {
    pub(super) owed: bool,
    proposed: Vec<Inversion>,
    in_flight: Vec<Inversion>,
    attempted: HashSet<Rc<Inversion>>,
    fifo: VecDeque<Rc<Inversion>>,
}

impl Guard {
    fn propose(&mut self, order: SizeOrder, held: &Held, sizes: &DirSizes) -> bool {
        self.owed = false;
        self.proposed = order
            .inversions(held, sizes)
            .map(|pair| pair.map(|(name, bytes)| (name.to_owned(), bytes)))
            .filter(|pair| !self.attempted.contains(pair))
            .take(CAP)
            .collect();
        !self.proposed.is_empty()
    }

    pub(super) fn sent(&mut self) {
        self.in_flight = std::mem::take(&mut self.proposed);
    }

    pub(super) fn abandon(&mut self, gated: bool) {
        self.owed |= gated && !self.proposed.is_empty();
        self.proposed.clear();
        self.in_flight.clear();
    }

    pub(super) fn landed(&mut self, correction: bool, held_len: usize) {
        if !correction {
            *self = Self::default();
            return;
        }
        self.owed = false;
        // Keep every pair in the held window so a persistent inversion cannot cycle back.
        let capacity = held_len.max(CAP);
        for pair in self.in_flight.drain(..) {
            let pair = Rc::new(pair);
            if self.attempted.insert(Rc::clone(&pair)) {
                self.fifo.push_back(pair);
            }
            while self.fifo.len() > capacity {
                if let Some(earliest) = self.fifo.pop_front() {
                    self.attempted.remove(&earliest);
                }
            }
        }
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
        if !host.sizes.size_order.owed
            || host.sizes.mode != flea::ui_logic_settings_pages::FolderSize::Size
            || host.sizes.held.listing != host.pane.held.listing
            || host.nav.order.key != "size"
            || host.pane.state.search
            || host.stopped
            || host.nav.holds_sort()
            || host.nav.busy(&host.pane)
            || host.nav.sort_snapshot(&host.pane).is_err()
            || !host.sizes.waiting.is_empty()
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
            .propose(order, &host.pane.held, &host.sizes.sizes)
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
    ) -> Option<bool> {
        let host = self.panes[side].as_mut()?;
        if host.pane.busy() || host.stopped {
            return None;
        }
        match reply {
            Reply::Filesystem { path, class } if path == host.path => {
                let answer = (path, class);
                if host.sizes.class.as_ref() != Some(&answer) {
                    host.sizes.class = Some(answer);
                    host.sizes.key = None;
                    cx.notify();
                    return Some(false);
                }
            }
            Reply::Sized {
                listing,
                row,
                size,
                took,
            } if host.sizes.mode == size.mode()
                && host.sizes.held.listing == host.pane.held.listing
                && host.sizes.path == host.path
                && listing.is_none_or(|listing| listing == host.pane.held.listing) =>
            {
                let at = host.sizes.waiting.iter().position(|asked| *asked == row)?;
                host.sizes.waiting.swap_remove(at);
                host.sizes.sizes.remember(row, size, CAP);
                let now = cx.background_executor().now();
                host.sizes.rests.answered(&host.pane.held, row, took, now);
                let mut list = host.list.borrow_mut();
                list.view.folder_size(host.pane.held.listing, row, size);
                list.retain_folder_sizes(&host.sizes.sizes);
                let finished = host.sizes.mode == flea::ui_logic_settings_pages::FolderSize::Size
                    && host.nav.order.key == "size"
                    && host.sizes.waiting.is_empty();
                host.sizes.size_order.owed |= finished;
                return Some(finished);
            }
            _ => {}
        }
        None
    }
}

#[cfg(test)]
#[path = "sizes_order_tests.rs"]
mod tests;
