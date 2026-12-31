//! Painted terminal surface and exact slot-exposure tracking for same-folder re-lists.
use super::{Input, Painted};
use crate::tui::{
    model::Model,
    relist::{same_proven_target, target_snapshot, TargetSnapshot},
    render::{DrawnSurface, SurfaceMeta},
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct FrameKey {
    surface: SurfaceMeta,
    rows_rev: u64,
    cursor: usize,
    top: usize,
    capacity: usize,
    row_height: usize,
    filtered: bool,
    filter_waiting: bool,
    filter_id: usize,
    marks_rev: u64,
    selected_len: usize,
    eligible: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct PaintedFrame {
    key: FrameKey,
    path: PathBuf,
    filter: String,
    painted_slots: Arc<[Option<usize>]>,
    snapshot: Option<TargetSnapshot>,
}

impl Input {
    pub(in crate::tui) fn track_paint(&mut self) {
        self.clear_missed_pointer_target();
        self.painted = Painted::Tracked(None);
        self.clear_marks_paint();
    }

    pub(super) fn note_painted_hidden(&mut self) {
        self.clear_missed_pointer_target();
        self.before_target = None;
        self.menu_target = None;
        self.painted = Painted::Tracked(None);
    }

    pub(in crate::tui) fn cursor_is_painted(&self, model: &Model) -> bool {
        match &self.painted {
            Painted::Untracked => true,
            Painted::Tracked(None) => false,
            Painted::Tracked(Some(frame)) => {
                frame.path == model.path
                    && frame.key.surface.cursor
                    && frame.key.cursor == model.cursor
                    && frame.key.rows_rev == model.rows_rev
            }
        }
    }

    fn frame_viewport_matches(&self, frame: &PaintedFrame, model: &Model) -> bool {
        let filtered = !model.filter.is_empty();
        let top = if filtered {
            model.name_filter.top
        } else {
            model.top
        };
        frame.path == model.path
            && frame.key.rows_rev == model.rows_rev
            && frame.key.filtered == filtered
            && frame.key.filter_waiting == model.name_filter.waiting
            && frame.key.filter_id == model.name_filter.request_id()
            && frame.key.top == top
            && frame.key.row_height == crate::tui::contents::row_height(model)
            && (!filtered || frame.filter == model.filter)
    }

    pub(in crate::tui) fn painted_hit_row(
        &self,
        model: &Model,
        x: usize,
        body_y: usize,
    ) -> Option<usize> {
        match &self.painted {
            Painted::Untracked => {
                let offset = body_y / crate::tui::contents::row_height(model);
                let index = if model.filter.is_empty() {
                    model.top + offset
                } else {
                    model.visible().get(offset).copied()?
                };
                model.rows.contains_key(&index).then_some(index)
            }
            Painted::Tracked(None) => None,
            Painted::Tracked(Some(frame)) => {
                if !self.frame_viewport_matches(frame, model)
                    || !frame.key.surface.contains_pane_x(x)
                    || body_y >= frame.key.surface.uncovered_lines
                {
                    return None;
                }
                let offset = body_y / frame.key.row_height;
                let index = frame.painted_slots.get(offset).copied().flatten()?;
                model.rows.contains_key(&index).then_some(index)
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
        self.frame_viewport_matches(frame, model)
            && model.rows.contains_key(&index)
            && frame.painted_slots.contains(&Some(index))
    }

    pub(super) fn painted_slots_if_matching(&self, model: &Model) -> Vec<usize> {
        let Painted::Tracked(Some(frame)) = &self.painted else {
            return Vec::new();
        };
        if !self.frame_viewport_matches(frame, model) {
            return Vec::new();
        }
        frame.painted_slots.iter().copied().flatten().collect()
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

    fn painted_matches(
        &self,
        key: FrameKey,
        path: &Path,
        filter: &str,
        slots: &Arc<[Option<usize>]>,
    ) -> bool {
        matches!(
            &self.painted,
            Painted::Tracked(Some(frame))
                if frame.key == key
                    && frame.path == path
                    && frame.filter == filter
                    && (Arc::ptr_eq(&frame.painted_slots, slots)
                        || frame.painted_slots.as_ref() == slots.as_ref())
        )
    }

    fn set_painted(&mut self, frame: PaintedFrame) {
        self.painted = Painted::Tracked(Some(Box::new(frame)));
    }

    pub(in crate::tui) fn clear_painted(&mut self) {
        self.clear_missed_pointer_target();
        self.before_target = None;
        self.menu_target = None;
        if matches!(self.painted, Painted::Tracked(_)) {
            self.painted = Painted::Tracked(None);
        }
    }

    pub(super) fn menu_target_is_painted(&self, model: &Model) -> bool {
        if self.pointer_target_rejected() {
            return false;
        }
        let Painted::Tracked(Some(frame)) = &self.painted else {
            return false;
        };
        if frame.path != model.path {
            return false;
        }
        if model.selected.is_empty() {
            self.cursor_target_is_painted(model, frame) || self.row_is_painted(model, model.cursor)
        } else {
            self.marks_are_painted()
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
            && frame.key.surface.cursor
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
            self.marks_are_painted()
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
                    !self.pointer_target_rejected() && self.target_is_painted(model, frame)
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
                    !self.pointer_target_rejected() && self.cursor_target_is_painted(model, frame)
                } else {
                    !self.pointer_target_rejected() && self.target_is_painted(model, frame)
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
    pub(in crate::tui::relist) fn take_unseen_probes(&mut self) -> (usize, usize) {
        (
            std::mem::take(&mut self.unseen_sync_probes),
            std::mem::take(&mut self.unseen_viewport_probes),
        )
    }
}

impl Model {
    pub(in crate::tui) fn track_paint(&mut self) {
        self.relist.input.track_paint();
    }

    pub(in crate::tui) fn note_painted_surface(&mut self, surface: DrawnSurface) {
        let DrawnSurface::Visible {
            meta,
            slots: painted_slots,
        } = surface
        else {
            self.relist.input.note_painted_hidden();
            return;
        };
        self.relist.input.clear_missed_pointer_target();
        if self.selected.is_empty() {
            self.relist.input.clear_marks_paint();
        }
        let filtered = !self.filter.is_empty();
        let top = if filtered { self.name_filter.top } else { self.top };
        let capacity = self.file_capacity();
        let row_height = crate::tui::contents::row_height(self);
        let eligible = meta.cursor
            && self.selected.is_empty()
            && self.rows.contains_key(&self.cursor)
            && !crate::tui::trashview::hides(self)
            && crate::tui::contents::displayed_operable(self, self.cursor);
        let mut key = FrameKey {
            surface: meta,
            rows_rev: self.rows_rev,
            cursor: self.cursor,
            top,
            capacity,
            row_height,
            filtered,
            filter_waiting: self.name_filter.waiting,
            filter_id: self.name_filter.request_id(),
            marks_rev: self.relist.input.marks_rev,
            selected_len: self.selected.len(),
            eligible,
        };
        if self
            .relist
            .input
            .painted_matches(key, &self.path, &self.filter, &painted_slots)
        {
            return;
        }
        if !self.selected.is_empty() {
            self.relist.input.note_painted_marks(
                &self.path,
                &self.selected,
                &self.rows,
                &self.row_sources,
                &painted_slots,
                meta.marked,
            );
            key.marks_rev = self.relist.input.marks_rev;
        }
        let snapshot = eligible.then(|| target_snapshot(self)).flatten();
        self.relist.input.set_painted(PaintedFrame {
            key,
            path: self.path.clone(),
            filter: self.filter.clone(),
            painted_slots,
            snapshot,
        });
    }

    pub(in crate::tui) fn clear_painted(&mut self) {
        self.relist.input.clear_painted();
    }
}
