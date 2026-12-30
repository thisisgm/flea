use super::folder_state::Order;
use crate::pane::Pane;
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct Orders {
    pub path: String,
    pub preferences: Option<(Order, bool)>,
    pub drawn: Option<(usize, Order)>,
    pub requests: VecDeque<RequestedOrder>,
    // An explicit choice belongs to this open folder; shared memory is for subsequent opens.
    pub explicit: bool,
    // An explicit-path listing owns no folder whose remembered order could be changed.
    pub paths: bool,
}

pub(super) struct RequestedOrder {
    pub order: Order,
    pub sort: bool,
    // A user's sort, which the window's fallback takes when it lands; a tab restoring its own order is not one.
    pub chosen: bool,
}

impl Orders {
    pub(super) fn choice_matches(&self, path: &str, order: Order) -> bool {
        !self.paths
            && self.path == path
            && self
                .requests
                .back()
                .is_some_and(|request| request.chosen && request.order == order)
    }

    pub(super) fn listed_sorts(&self, pane: &Pane) -> usize {
        if pane.swap.unheld_total.is_none() {
            return 0;
        }
        self.requests
            .iter()
            .filter(|request| request.sort)
            .count()
            .saturating_sub(pane.swap.sorts_out.len())
    }

    // Begin dropped these counts. The new list has already had a chance to take their choice.
    pub(super) fn discard_listed_sorts(&mut self, mut listed: usize) {
        if listed != 0 {
            self.requests.retain(|request| {
                if request.sort && listed > 0 {
                    listed -= 1;
                    false
                } else {
                    true
                }
            });
        }
    }
}

impl super::Navigator {
    pub(crate) fn is_folder(&self, pane: &Pane) -> bool {
        !pane.state.search && !self.orders.paths
    }

    /// Only leaving Recent ends its explicit paths, so a re-read under Recent cannot claim a folder.
    pub(crate) fn leave_paths(&mut self) {
        if std::mem::take(&mut self.orders.paths) {
            for request in &mut self.orders.requests {
                request.chosen = false;
            }
        }
    }

    /// A sorted replacement can keep select-all made after the sort cleared the old row marks.
    pub(crate) fn sort_landing(&self, pane: &Pane) -> bool {
        self.orders.path == pane.path()
            && self
                .orders
                .requests
                .front()
                .is_some_and(|request| request.sort)
    }
}
