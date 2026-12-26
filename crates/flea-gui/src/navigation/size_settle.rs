//! A silent correction anchors the latest input until the sorted window replaces its row indices.
use super::{
    anchor::{Anchor, Mark, SizeSort},
    history::join,
    sort::AnchoredWindow,
    Command, Navigator,
};
use crate::pane::Pane;
use std::collections::HashSet;

impl Navigator {
    pub(super) fn sort_flags(
        &self,
    ) -> (bool, bool, bool, flea::ui_logic_settings_pages::FolderSize) {
        let folders = self.folders.borrow();
        (
            folders.folders_first,
            folders.group_by_kind,
            folders.hidden_last,
            folders.folder_size,
        )
    }

    pub(crate) fn has_size_sort(&self) -> bool {
        self.anchor
            .as_ref()
            .is_some_and(|anchor| anchor.size_sort.is_some())
    }

    pub(super) fn clear_size_sort(&mut self) {
        if self.has_size_sort() {
            self.discard_anchor();
        }
    }

    pub(crate) fn settle_size_order(&mut self, pane: &mut Pane, selected: &[usize]) {
        let sort = SizeSort {
            listing: pane.held.listing,
            order: self.order,
        };
        let anchor = Anchor::capture_size_sort(pane, selected, sort);
        let need = anchor.size_paths();
        self.start_size_sort(pane, anchor, need);
    }

    pub(super) fn resume_size_sort(
        &mut self,
        pane: &mut Pane,
        mut anchor: Anchor,
        selected: &[usize],
    ) {
        let before = anchor.size_paths();
        anchor.refresh_size_targets(pane, selected);
        let queried: HashSet<_> = before.into_iter().collect();
        let need = anchor
            .size_paths()
            .into_iter()
            .filter(|row| !queried.contains(row))
            .collect();
        self.start_size_sort(pane, anchor, need);
    }

    fn start_size_sort(&mut self, pane: &mut Pane, mut anchor: Anchor, need: Vec<usize>) {
        if anchor.size_sort
            != Some(SizeSort {
                listing: pane.held.listing,
                order: self.order,
            })
            || anchor.path != pane.path()
            || self.order.key != "size"
            || self.busy(pane)
            || self.sort_snapshot(pane).is_err()
        {
            return;
        }
        if let Some(action) = pane.row_action(need) {
            anchor.need_paths = Some(action.rows.clone());
            self.gate.paths_pending = true;
            self.anchor = Some(anchor);
            self.emit(Command::Paths(action));
            return;
        }
        let Some(path) = anchor.target().or_else(|| {
            pane.held
                .rows
                .first()
                .map(|row| join(pane.path(), &row.name))
        }) else {
            return;
        };
        let (folders_first, group_by_kind, hidden_last, folder_size) = self.sort_flags();
        let count = pane.first_count();
        pane.requests.cancel();
        pane.swap.sorts_out.push_back(count);
        self.orders.path = pane.path().into();
        self.queue_sort(self.order, false);
        self.anchor = Some(anchor);
        self.emit(Command::Sort {
            order: self.order,
            folders_first,
            group_by_kind,
            hidden_last,
            folder_size,
            first: Some(AnchoredWindow { path, count }),
        });
    }

    pub(crate) fn refresh_size_anchor(&mut self, pane: &Pane, selected: &[usize]) {
        if let Some(anchor) = self.anchor.as_mut().filter(|anchor| {
            anchor
                .size_sort
                .is_some_and(|sort| sort.listing == pane.held.listing)
                && anchor.need_paths.is_none()
                && anchor.locate.is_none()
        }) {
            anchor.refresh_size_targets(pane, selected);
        }
    }

    pub(super) fn carry_locating_marks(&self, pane: &Pane, selected: &[usize], next: &mut Anchor) {
        // Only an in-flight lookup for this folder still owes marks to the replacement reread.
        let Some(old) = self.anchor.as_ref().filter(|anchor| {
            anchor.locate.is_some() && !anchor.locate_done && anchor.path == pane.path()
        }) else {
            return;
        };
        let landed = if old.size_sort.is_none() {
            old.landed_marks.as_slice()
        } else {
            &[]
        };
        let before = next.marks.len();
        if !next.all_selected && (!old.marks.is_empty() || !landed.is_empty()) {
            // Named marks can have stale indices. Only unnamed marks still use current row indices.
            let held = landed.iter().map(|&index| {
                let name = pane.held.row(index).map(|row| row.name.as_str());
                (index, name.ok_or(index))
            });
            let pending = old
                .marks
                .iter()
                .filter_map(|mark| mark.name.as_deref().map(|name| (mark.index, Ok(name))));
            let carried = held.chain(pending);
            let mut missing: HashSet<_> = carried.clone().map(|(_, key)| key).collect();
            for mark in &next.marks {
                missing.remove(&mark.name.as_deref().ok_or(mark.index));
            }
            let new_marks: Vec<_> = carried
                .filter(|(_, key)| missing.remove(key))
                .map(|(index, key)| Mark {
                    index,
                    name: key.ok().map(str::to_owned),
                })
                .collect();
            next.marks.extend(new_marks);
        }
        if next.marks.len() > before {
            next.had_marks = true;
            if selected.is_empty() && next.marks.len() == 1 {
                next.lone = old.lone;
            } else if next.marks.len() != 1 {
                next.lone = false;
            }
        }
        if old.locate_cursor == Some(pane.cursor) && !old.name.is_empty() {
            next.name.clone_from(&old.name);
            next.offset = old.offset;
        }
    }

    pub(crate) fn clear_locating_size_marks(&mut self) -> bool {
        self.anchor.as_mut().is_some_and(|anchor| {
            if anchor.size_sort.is_none() || anchor.locate.is_none() || anchor.marks.is_empty() {
                return false;
            }
            anchor.marks.clear();
            anchor.lone = false;
            true
        })
    }

    pub(crate) fn size_sort_locating(&self) -> bool {
        self.anchor
            .as_ref()
            .is_some_and(|anchor| anchor.size_sort.is_some() && anchor.locate.is_some())
    }

    pub(crate) fn has_locating_size_marks(&self) -> bool {
        self.size_sort_locating()
            && self
                .anchor
                .as_ref()
                .is_some_and(|anchor| !anchor.marks.is_empty())
    }

    pub(crate) fn is_locating_size_mark(&self, name: &str) -> bool {
        self.size_sort_locating()
            && self.anchor.as_ref().is_some_and(|anchor| {
                anchor
                    .marks
                    .iter()
                    .any(|mark| mark.name.as_deref() == Some(name))
            })
    }

    pub(crate) fn take_locating_size_mark(&mut self, name: &str) -> bool {
        self.anchor
            .as_mut()
            .filter(|anchor| anchor.size_sort.is_some() && anchor.locate.is_some())
            .is_some_and(|anchor| {
                let before = anchor.marks.len();
                anchor
                    .marks
                    .retain(|mark| mark.name.as_deref() != Some(name));
                anchor.marks.len() != before
            })
    }

    pub(crate) fn size_sort_landing(&self, pane: &Pane) -> bool {
        self.sort_landing(pane)
            && self.anchor.as_ref().is_some_and(|anchor| {
                anchor.path == pane.path()
                    && anchor
                        .size_sort
                        .is_some_and(|sort| sort.listing != pane.held.listing)
                    && anchor.need_paths.is_none()
                    && anchor.locate.is_none()
            })
    }
}
