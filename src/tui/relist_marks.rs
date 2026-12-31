//! Mark-proof state transitions and identity checks for marked TUI rows.
#[path = "unseen_marks.rs"]
mod unseen;
pub(super) use unseen::UnseenMarks;

use super::{Input, Painted};
use crate::jsondoc::Json;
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

fn row_contradicts(
    prev: &Row,
    prev_source: Option<&str>,
    next: &Row,
    next_source: Option<&str>,
) -> bool {
    let same_facts = flea::bytename::text_path(&prev.name)
        == flea::bytename::text_path(&next.name)
        && prev.directory == next.directory
        && prev.mode == next.mode
        && prev.size == next.size
        && prev.modified == next.modified
        && prev.link == next.link;
    !same_facts || (prev_source.is_some() && prev_source != next_source)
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
    ) -> bool {
        let contradicted = if let Some(seen) = self.seen_marks.get(&index) {
            source.is_none() || !seen.matches_row(path, row, source)
        } else if let Some(prev) = prev_row {
            row_contradicts(prev, prev_source, row, source)
        } else {
            false
        };
        if contradicted {
            self.seen_marks.remove(&index);
            self.unseen_marks.insert(index);
            self.marks_rev = self.marks_rev.wrapping_add(1);
        }
        contradicted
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
                let source = row_sources.get(&index).map(String::as_str);
                if !self
                    .seen_marks
                    .get(&index)
                    .is_some_and(|seen| seen.matches_row(path, row, source))
                {
                    self.seen_marks
                        .insert(index, RowIdentity::from_row(path, row, source));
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
    pub(in crate::tui) fn check_discarded_reply_rows(
        &mut self,
        start: usize,
        value: &Json,
        skip: impl Fn(usize) -> bool,
    ) {
        if (self.selected.is_empty() && self.rows.is_empty())
            || !self.relist.input.is_tracking_paint()
        {
            return;
        }
        let Some(values) = value.get("rows").and_then(Json::as_array) else {
            return;
        };
        if values.len() > 4096 || start.checked_add(values.len()).is_none() {
            return;
        }
        let kinds = value.get("kinds").and_then(Json::as_array).unwrap_or(&[]);
        let mut invalidated = false;
        let mut evicted = false;
        for (i, row) in values.iter().enumerate() {
            let index = start + i;
            let is_selected = self.selected.contains(&index);
            let is_held = self.rows.contains_key(&index);
            if (!is_selected && !is_held) || skip(index) {
                continue;
            }
            let (parsed, source) = Row::parse_with_source(row, kinds);
            let prev_row = self.rows.get(&index).or_else(|| self.selected_rows.get(&index));
            let prev_source = self.row_sources.get(&index).map(String::as_str);
            let contradicted = if is_selected {
                self.relist.input.check_incoming_mark(
                    &self.path,
                    index,
                    &parsed,
                    source.as_deref(),
                    prev_row,
                    prev_source,
                )
            } else {
                prev_row.is_some_and(|prev| {
                    row_contradicts(prev, prev_source, &parsed, source.as_deref())
                })
            };
            if contradicted {
                invalidated = true;
                if self.rows.remove(&index).is_some() {
                    evicted = true;
                }
                self.row_sources.remove(&index);
                self.selected_rows.remove(&index);
                self.find.matches.remove(&index);
            }
        }
        if evicted {
            self.rows_rev = self.rows_rev.wrapping_add(1);
            self.detail.invalidate();
        }
        if invalidated {
            self.clear_key_arm();
        }
    }

    pub(in crate::tui) fn publish_checked_rows(
        &mut self,
        keep: impl Fn(usize) -> bool,
        incoming: impl IntoIterator<Item = (usize, Row, Option<String>)>,
    ) {
        let mut arrived = BTreeSet::new();
        let mut invalidated = false;
        for (index, row, source) in incoming {
            if self.selected.contains(&index) {
                invalidated |= self.relist.input.check_incoming_mark(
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
        if invalidated {
            self.clear_key_arm();
        }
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
        if painted && let Some(row) = self.rows.get(&index) {
            let source = self.row_sources.get(&index).map(String::as_str);
            let mut changed = self.relist.input.unseen_marks.remove(index);
            if !self
                .relist
                .input
                .seen_marks
                .get(&index)
                .is_some_and(|seen| seen.matches_row(&self.path, row, source))
            {
                self.relist
                    .input
                    .seen_marks
                    .insert(index, RowIdentity::from_row(&self.path, row, source));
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
