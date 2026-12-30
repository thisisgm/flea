//! Mark-proof state transitions and identity checks for marked TUI rows.
#[path = "unseen_marks.rs"]
mod unseen;
pub(super) use unseen::UnseenMarks;

use super::{Input, Painted};
use crate::tui::{
    model::{Model, Row},
    relist::RowIdentity,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum MarksPaint {
    #[default]
    None,
    BulkUnseen,
    BulkPainted,
    Identified,
}

impl Input {
    pub(in crate::tui) fn is_tracking_paint(&self) -> bool {
        matches!(self.painted, Painted::Tracked(_))
    }

    pub(in crate::tui) fn clear_marks_paint(&mut self) {
        if self.marks_paint != MarksPaint::None
            || !self.unseen_marks.is_empty()
            || !self.seen_marks.is_empty()
        {
            self.marks_paint = MarksPaint::None;
            self.unseen_marks.clear();
            self.seen_marks.clear();
            self.marks_rev = self.marks_rev.wrapping_add(1);
        }
    }

    pub(in crate::tui) fn mark_bulk_selection(&mut self, empty: bool) {
        if empty {
            self.clear_marks_paint();
        } else {
            self.marks_paint = MarksPaint::BulkUnseen;
            self.unseen_marks.clear();
            self.seen_marks.clear();
            self.marks_rev = self.marks_rev.wrapping_add(1);
        }
    }

    pub(super) fn demote_bulk_to_unseen(&mut self, selected: &BTreeSet<usize>) {
        self.marks_paint = MarksPaint::None;
        self.unseen_marks = UnseenMarks::from_sorted(
            selected
                .iter()
                .copied()
                .filter(|idx| !self.seen_marks.contains_key(idx)),
        );
        self.marks_rev = self.marks_rev.wrapping_add(1);
    }

    pub(in crate::tui) fn sync_marks(&mut self, selected: &BTreeSet<usize>) {
        if selected.is_empty() {
            self.clear_marks_paint();
            return;
        }
        let mut changed = false;
        if !self.unseen_marks.is_empty() {
            #[cfg(test)]
            let probes = &mut self.unseen_sync_probes;
            changed |= self.unseen_marks.retain_selected(
                selected,
                #[cfg(test)]
                probes,
            );
        }
        let seen_before = self.seen_marks.len();
        self.seen_marks.retain(|index, _| selected.contains(index));
        if self.seen_marks.len() != seen_before {
            changed = true;
        }
        if self.marks_paint == MarksPaint::BulkPainted && self.seen_marks.is_empty() {
            self.demote_bulk_to_unseen(selected);
            return;
        }
        if changed {
            self.marks_rev = self.marks_rev.wrapping_add(1);
        }
    }

    pub(in crate::tui) fn check_incoming_mark(
        &mut self,
        path: &Path,
        index: usize,
        row: &Row,
        source: Option<&str>,
        prev_row: Option<&Row>,
        prev_source: Option<&str>,
    ) {
        let incoming = RowIdentity::from_row(path, row, source);
        let contradicted = if let Some(seen) = self.seen_marks.get(&index) {
            incoming.source.is_none() || seen != &incoming
        } else if let Some(prev) = prev_row {
            let prior = RowIdentity::from_row(path, prev, prev_source);
            let same_facts = prior.path == incoming.path
                && prior.directory == incoming.directory
                && prior.mode == incoming.mode
                && prior.size == incoming.size
                && prior.modified == incoming.modified
                && prior.link == incoming.link;
            !same_facts || (prior.source.is_some() && prior.source != incoming.source)
        } else {
            false
        };
        if contradicted {
            self.seen_marks.remove(&index);
            self.unseen_marks.insert(index);
            self.marks_rev = self.marks_rev.wrapping_add(1);
        }
    }

    pub(super) fn note_painted_marks(
        &mut self,
        path: &Path,
        selected: &BTreeSet<usize>,
        rows: &BTreeMap<usize, Row>,
        row_sources: &BTreeMap<usize, String>,
        painted_slots: &[Option<usize>],
        marked_drawn: bool,
    ) {
        let mut changed = false;
        let check_unseen = !self.unseen_marks.is_empty();
        for index in painted_slots.iter().copied().flatten() {
            if check_unseen {
                #[cfg(test)]
                {
                    self.unseen_viewport_probes += 1;
                }
                if self.unseen_marks.remove(index) {
                    changed = true;
                }
            }
            if selected.contains(&index)
                && let Some(row) = rows.get(&index)
            {
                let id = RowIdentity::from_row(
                    path,
                    row,
                    row_sources.get(&index).map(String::as_str),
                );
                if self.seen_marks.get(&index) != Some(&id) {
                    self.seen_marks.insert(index, id);
                    changed = true;
                }
            }
        }
        if marked_drawn && self.unseen_marks.is_empty() {
            let next = match self.marks_paint {
                MarksPaint::BulkUnseen => MarksPaint::BulkPainted,
                MarksPaint::None => MarksPaint::Identified,
                other => other,
            };
            if next != self.marks_paint {
                self.marks_paint = next;
                changed = true;
            }
        }
        if changed {
            self.marks_rev = self.marks_rev.wrapping_add(1);
        }
    }

    pub(super) fn marks_are_painted(&self) -> bool {
        matches!(self.marks_paint, MarksPaint::Identified | MarksPaint::BulkPainted)
            && self.unseen_marks.is_empty()
    }

    #[cfg(test)]
    pub(in crate::tui::relist) fn unseen_marks_len(&self) -> usize {
        self.unseen_marks.len()
    }

    #[cfg(test)]
    pub(in crate::tui::relist) fn unseen_marks_runs(&self) -> usize {
        self.unseen_marks.runs()
    }
}

impl Model {
    pub(in crate::tui) fn publish_checked_rows(
        &mut self,
        keep: impl Fn(usize) -> bool,
        incoming: impl IntoIterator<Item = (usize, Row, Option<String>)>,
    ) {
        let mut arrived = BTreeSet::new();
        for (index, row, source) in incoming {
            if self.selected.contains(&index) {
                self.relist.input.check_incoming_mark(
                    &self.path,
                    index,
                    &row,
                    source.as_deref(),
                    self.rows.get(&index).or_else(|| self.selected_rows.get(&index)),
                    self.row_sources.get(&index).map(String::as_str),
                );
            }
            arrived.insert(index);
            self.rows.insert(index, row);
            if let Some(source) = source {
                self.row_sources.insert(index, source);
            } else {
                self.row_sources.remove(&index);
            }
        }
        self.rows.retain(|&i, _| arrived.contains(&i) || keep(i));
        self.row_sources.retain(|&i, _| arrived.contains(&i) || keep(i));
    }

    pub(in crate::tui) fn mark_row(&mut self, index: usize, painted: bool) {
        if !self.relist.input.is_tracking_paint() {
            return;
        }
        if matches!(
            self.relist.input.marks_paint,
            MarksPaint::BulkUnseen | MarksPaint::BulkPainted
        ) {
            self.relist.input.demote_bulk_to_unseen(&self.selected);
        }
        let identity = painted
            .then(|| {
                self.rows.get(&index).map(|row| {
                    RowIdentity::from_row(
                        &self.path,
                        row,
                        self.row_sources.get(&index).map(String::as_str),
                    )
                })
            })
            .flatten();
        if let Some(id) = identity {
            let mut changed = self.relist.input.unseen_marks.remove(index);
            if self.relist.input.seen_marks.get(&index) != Some(&id) {
                self.relist.input.seen_marks.insert(index, id);
                changed = true;
            }
            if self.relist.input.marks_paint == MarksPaint::None
                && self.relist.input.unseen_marks.is_empty()
            {
                self.relist.input.marks_paint = MarksPaint::Identified;
                changed = true;
            }
            if changed {
                self.relist.input.marks_rev = self.relist.input.marks_rev.wrapping_add(1);
            }
        } else if !self.relist.input.seen_marks.contains_key(&index)
            && self.relist.input.unseen_marks.insert(index)
        {
            self.relist.input.marks_rev = self.relist.input.marks_rev.wrapping_add(1);
        }
    }

    pub(in crate::tui) fn unmark_row(&mut self, index: usize) {
        if self.selected.is_empty() {
            self.relist.input.clear_marks_paint();
            return;
        }
        if !self.relist.input.is_tracking_paint() {
            return;
        }
        let mut changed = self.relist.input.seen_marks.remove(&index).is_some();
        changed |= self.relist.input.unseen_marks.remove(index);
        if self.relist.input.marks_paint == MarksPaint::BulkUnseen
            || (self.relist.input.marks_paint == MarksPaint::BulkPainted
                && self.relist.input.seen_marks.is_empty())
        {
            self.relist.input.demote_bulk_to_unseen(&self.selected);
            return;
        }
        if changed {
            self.relist.input.marks_rev = self.relist.input.marks_rev.wrapping_add(1);
        }
    }

    pub(in crate::tui) fn mark_range_selection(&mut self, lo: usize, hi: usize) {
        if !self.relist.input.is_tracking_paint() {
            return;
        }
        self.relist.input.clear_marks_paint();
        if self.selected.is_empty() {
            return;
        }
        if self.filter.is_empty() {
            self.relist.input.unseen_marks.insert_range(lo, hi);
        } else {
            self.relist.input.unseen_marks =
                UnseenMarks::from_sorted(self.selected.iter().copied());
        }
        let painted_indices: Vec<usize> = self
            .relist
            .input
            .painted_slots_if_matching(self)
            .into_iter()
            .filter(|idx| self.selected.contains(idx))
            .collect();
        for idx in painted_indices {
            if let Some(row) = self.rows.get(&idx) {
                self.relist.input.unseen_marks.remove(idx);
                let id = RowIdentity::from_row(
                    &self.path,
                    row,
                    self.row_sources.get(&idx).map(String::as_str),
                );
                self.relist.input.seen_marks.insert(idx, id);
            }
        }
        self.relist.input.marks_rev = self.relist.input.marks_rev.wrapping_add(1);
    }
}
