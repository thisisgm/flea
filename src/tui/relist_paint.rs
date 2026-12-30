//! Painted terminal surface and mark-exposure tracking for same-folder re-lists.
use super::{Input, MarksPaint, Painted};
use crate::tui::{
    model::Model,
    relist::{same_proven_target, target_snapshot, TargetSnapshot},
    render::DrawnSurface,
};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct FrameKey {
    surface: DrawnSurface,
    rows_rev: u64,
    cursor: usize,
    top: usize,
    capacity: usize,
    filtered: bool,
    filter_id: usize,
    marks_rev: u64,
    selected_len: usize,
    eligible: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct PaintedFrame {
    key: FrameKey,
    path: PathBuf,
    snapshot: Option<TargetSnapshot>,
}

impl Input {
    pub(in crate::tui) fn track_paint(&mut self) {
        self.painted = Painted::Tracked(None);
        self.clear_marks_paint();
    }

    pub(super) fn note_painted_hidden(&mut self) {
        self.before_target = None;
        self.painted = Painted::Tracked(None);
    }

    pub(in crate::tui) fn clear_marks_paint(&mut self) {
        if self.marks_paint != MarksPaint::None || !self.unseen_marks.is_empty() {
            self.marks_paint = MarksPaint::None;
            self.unseen_marks.clear();
            self.marks_rev = self.marks_rev.wrapping_add(1);
        }
    }

    pub(in crate::tui) fn mark_bulk_selection(&mut self, empty: bool) {
        if empty {
            self.clear_marks_paint();
        } else {
            self.marks_paint = MarksPaint::BulkUnseen;
            self.unseen_marks.clear();
            self.marks_rev = self.marks_rev.wrapping_add(1);
        }
    }

    pub(in crate::tui) fn sync_marks(&mut self, selected: &BTreeSet<usize>) {
        if selected.is_empty() {
            self.clear_marks_paint();
        } else if !self.unseen_marks.is_empty() {
            let before = self.unseen_marks.len();
            #[cfg(test)]
            let probes = &mut self.unseen_sync_probes;
            self.unseen_marks.retain(|index| {
                #[cfg(test)]
                {
                    *probes += 1;
                }
                selected.contains(index)
            });
            if self.unseen_marks.len() != before {
                self.marks_rev = self.marks_rev.wrapping_add(1);
            }
        }
    }

    pub(in crate::tui) fn cursor_is_painted(&self, model: &Model) -> bool {
        match &self.painted {
            Painted::Untracked => true,
            Painted::Tracked(None) => false,
            Painted::Tracked(Some(frame)) => {
                frame.path == model.path
                    && frame.key.surface.cursor_drawn()
                    && frame.key.cursor == model.cursor
                    && frame.key.rows_rev == model.rows_rev
            }
        }
    }

    pub(in crate::tui) fn row_is_painted(&self, model: &Model, index: usize) -> bool {
        let Painted::Tracked(frame) = &self.painted else {
            return true;
        };
        let Some(frame) = frame.as_deref() else {
            return false;
        };
        if frame.path != model.path
            || frame.key.rows_rev != model.rows_rev
            || frame.key.filtered != !model.filter.is_empty()
            || frame.key.filter_id != model.name_filter.request_id()
            || !model.rows.contains_key(&index)
        {
            return false;
        }
        if index == frame.key.cursor && frame.key.surface.cursor_drawn() {
            return true;
        }
        let slots = frame.key.surface.uncovered_slots();
        if slots == 0 {
            return false;
        }
        if !frame.key.filtered {
            let end = frame.key.top.saturating_add(frame.key.capacity);
            model
                .rows
                .range(frame.key.top..end)
                .take(slots)
                .any(|(&i, _)| i == index)
        } else if let Some(rows) = model.name_filter.answered_rows(&model.filter) {
            let start = frame.key.top.min(rows.len());
            rows[start..]
                .iter()
                .take(frame.key.capacity.min(slots))
                .any(|&i| i == index)
        } else {
            model.visible().into_iter().take(slots).any(|i| i == index)
        }
    }

    pub(in crate::tui) fn mark_row(&mut self, index: usize, painted: bool) {
        if !matches!(self.painted, Painted::Tracked(_)) {
            return;
        }
        if painted {
            if self.unseen_marks.remove(&index) {
                self.marks_rev = self.marks_rev.wrapping_add(1);
            }
            if self.marks_paint == MarksPaint::None && self.unseen_marks.is_empty() {
                self.marks_paint = MarksPaint::Identified;
                self.marks_rev = self.marks_rev.wrapping_add(1);
            }
        } else if self.unseen_marks.insert(index) {
            self.marks_rev = self.marks_rev.wrapping_add(1);
        }
    }

    pub(in crate::tui) fn unmark_row(&mut self, index: usize, empty: bool) {
        if empty {
            self.clear_marks_paint();
        } else if self.unseen_marks.remove(&index) {
            self.marks_rev = self.marks_rev.wrapping_add(1);
        }
    }

    pub(in crate::tui) fn delete_card_painted(&self, action_id: usize, token: usize) -> bool {
        match &self.painted {
            Painted::Untracked => true,
            Painted::Tracked(None) => false,
            Painted::Tracked(Some(frame)) => frame.key.surface.delete_painted(action_id, token),
        }
    }

    pub(in crate::tui) fn paste_question_painted(&self, id: usize) -> bool {
        match &self.painted {
            Painted::Untracked => true,
            Painted::Tracked(None) => false,
            Painted::Tracked(Some(frame)) => frame.key.surface.question_painted(id),
        }
    }

    fn painted_matches(&self, key: FrameKey, path: &Path) -> bool {
        matches!(
            &self.painted,
            Painted::Tracked(Some(frame)) if frame.key == key && frame.path == path
        )
    }

    fn set_painted(&mut self, frame: PaintedFrame) {
        self.painted = Painted::Tracked(Some(Box::new(frame)));
    }

    pub(in crate::tui) fn clear_painted(&mut self) {
        self.before_target = None;
        if matches!(self.painted, Painted::Tracked(_)) {
            self.painted = Painted::Tracked(None);
        }
    }

    pub(in crate::tui) fn painted_target(&self) -> Option<Option<TargetSnapshot>> {
        match &self.painted {
            Painted::Untracked => None,
            Painted::Tracked(frame) => {
                Some(frame.as_deref().and_then(|frame| frame.snapshot.clone()))
            }
        }
    }

    fn cursor_target_is_painted(&self, model: &Model, frame: &PaintedFrame) -> bool {
        frame.path == model.path
            && frame.key.surface.cursor_drawn()
            && if frame.key.rows_rev == model.rows_rev {
                frame.key.cursor == model.cursor
            } else {
                same_proven_target(frame.snapshot.as_ref(), target_snapshot(model).as_ref())
            }
    }

    fn target_is_painted(&self, model: &Model, frame: &PaintedFrame) -> bool {
        if frame.path != model.path {
            return false;
        }
        if model.selected.is_empty() {
            self.cursor_target_is_painted(model, frame)
        } else {
            self.marks_paint == MarksPaint::Identified && self.unseen_marks.is_empty()
        }
    }

    pub(in crate::tui) fn can_arm_direct(&self, model: &Model, action: &str) -> bool {
        match &self.painted {
            Painted::Untracked => true,
            Painted::Tracked(None) => false,
            Painted::Tracked(Some(frame)) => {
                if matches!(action, "pasteArm" | "cursorFirstArm") {
                    frame.path == model.path
                } else {
                    self.target_is_painted(model, frame)
                }
            }
        }
    }

    pub(in crate::tui) fn can_act_on_rows(&self, model: &Model, action: &str) -> bool {
        let needs_listing = matches!(
            action,
            "paste" | "movePaste" | "pasteLink" | "pasteAbsoluteLink" | "pasteHardLink"
        );
        let needs_cursor = action == "editFile";
        let needs_rows = matches!(
            action,
            "trash" | "trashArm" | "deletePermanently" | "rename" | "cut" | "copy" | "duplicate"
        );
        if !needs_listing && !needs_cursor && !needs_rows {
            return true;
        }
        match &self.painted {
            Painted::Untracked => true,
            Painted::Tracked(None) => false,
            Painted::Tracked(Some(frame)) => {
                if needs_listing {
                    frame.path == model.path
                } else if needs_cursor {
                    self.cursor_target_is_painted(model, frame)
                } else {
                    self.target_is_painted(model, frame)
                }
            }
        }
    }

    #[cfg(test)]
    pub(super) fn painted_snapshot_ptr(&self) -> Option<*const u8> {
        match &self.painted {
            Painted::Tracked(Some(frame)) => frame.snapshot.as_ref().map(TargetSnapshot::path_ptr),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(super) fn take_unseen_probes(&mut self) -> (usize, usize) {
        (
            std::mem::take(&mut self.unseen_sync_probes),
            std::mem::take(&mut self.unseen_viewport_probes),
        )
    }

    #[cfg(test)]
    pub(super) fn unseen_marks_len(&self) -> usize {
        self.unseen_marks.len()
    }
}

impl Model {
    pub(in crate::tui) fn track_paint(&mut self) {
        self.relist.input.track_paint();
    }

    fn clear_visible_unseen(&mut self, filtered: bool, top: usize, capacity: usize, slots: usize) {
        let mut removed = false;
        let visible = (filtered && self.name_filter.answered_rows(&self.filter).is_none())
            .then(|| self.visible());
        let unseen = &mut self.relist.input.unseen_marks;
        #[cfg(test)]
        let probes = &mut self.relist.input.unseen_viewport_probes;
        let mut visit = |index: usize| {
            #[cfg(test)]
            {
                *probes += 1;
            }
            removed |= unseen.remove(&index);
        };
        if !filtered {
            for (&index, _) in self.rows.range(top..top.saturating_add(capacity)).take(slots) {
                visit(index);
            }
        } else if let Some(rows) = self.name_filter.answered_rows(&self.filter) {
            let start = top.min(rows.len());
            for &index in rows[start..].iter().take(capacity.min(slots)) {
                if self.rows.contains_key(&index) {
                    visit(index);
                }
            }
        } else if let Some(visible) = visible {
            for index in visible.into_iter().take(slots) {
                if self.rows.contains_key(&index) {
                    visit(index);
                }
            }
        }
        if removed {
            self.relist.input.marks_rev = self.relist.input.marks_rev.wrapping_add(1);
        }
    }

    pub(in crate::tui) fn note_painted_surface(&mut self, surface: DrawnSurface) {
        if surface == DrawnSurface::Hidden {
            self.relist.input.note_painted_hidden();
            return;
        }
        if self.selected.is_empty() {
            self.relist.input.clear_marks_paint();
        }
        let filtered = !self.filter.is_empty();
        let top = if filtered { self.name_filter.top } else { self.top };
        let capacity = self.file_capacity();
        let eligible = surface.cursor_drawn()
            && self.selected.is_empty()
            && self.rows.contains_key(&self.cursor)
            && !crate::tui::trashview::hides(self)
            && crate::tui::contents::displayed_operable(self, self.cursor);
        let mut key = FrameKey {
            surface,
            rows_rev: self.rows_rev,
            cursor: self.cursor,
            top,
            capacity,
            filtered,
            filter_id: self.name_filter.request_id(),
            marks_rev: self.relist.input.marks_rev,
            selected_len: self.selected.len(),
            eligible,
        };
        let filter_wait_unseen =
            filtered && self.name_filter.waiting && !self.relist.input.unseen_marks.is_empty();
        if !filter_wait_unseen && self.relist.input.painted_matches(key, &self.path) {
            return;
        }
        if !self.selected.is_empty() {
            let slots = surface.uncovered_slots();
            if !self.relist.input.unseen_marks.is_empty() && slots > 0 {
                self.clear_visible_unseen(filtered, top, capacity, slots);
            }
            if surface.marked_drawn()
                && self.relist.input.unseen_marks.is_empty()
                && self.relist.input.marks_paint != MarksPaint::Identified
            {
                self.relist.input.marks_paint = MarksPaint::Identified;
                self.relist.input.marks_rev = self.relist.input.marks_rev.wrapping_add(1);
            }
            key.marks_rev = self.relist.input.marks_rev;
        }
        let snapshot = eligible.then(|| target_snapshot(self)).flatten();
        self.relist.input.set_painted(PaintedFrame {
            key,
            path: self.path.clone(),
            snapshot,
        });
    }

    pub(in crate::tui) fn clear_painted(&mut self) {
        self.relist.input.clear_painted();
    }
}
