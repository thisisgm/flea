//! Queued key buffer state and last-painted snapshot tracking for same-folder re-lists.
use crate::tui::{
    input::Key,
    model::Model,
    relist::{same_proven_target, target_snapshot, TargetSnapshot},
    render::DrawnSurface,
};
use std::{
    collections::{BTreeSet, VecDeque},
    path::{Path, PathBuf},
    time::Instant,
};

pub(super) struct QueuedKey {
    pub(super) key: Key,
    pub(super) at: Instant,
    pub(super) target: Option<TargetSnapshot>,
}

#[derive(Default)]
pub(super) enum QueuedJump {
    #[default]
    Inherit,
    None,
    Typing(Box<crate::tui::editor::Editor>),
    Standing(String),
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum JumpWait {
    #[default]
    Idle,
    AwaitingReply,
}

#[derive(Clone, PartialEq, Eq)]
struct PaintedFrame {
    surface: DrawnSurface,
    rows_rev: u64,
    path: PathBuf,
    cursor: usize,
    eligible: bool,
    snapshot: Option<TargetSnapshot>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum MarksPaint {
    #[default]
    None,
    Identified,
}

#[derive(Default)]
enum Painted {
    #[default]
    Untracked,
    Tracked(Option<Box<PaintedFrame>>),
}

#[derive(Default)]
pub(in crate::tui) struct Input {
    pub(super) active: bool,
    pub(super) keys: VecDeque<QueuedKey>,
    pub(super) queued_editor: Option<&'static str>,
    pub(super) queued_prefix: Option<String>,
    pub(super) queued_jump: QueuedJump,
    pub(super) jump_wait: JumpWait,
    painted: Painted,
    marks_paint: MarksPaint,
    unseen_marks: BTreeSet<usize>,
    pub(super) before_target: Option<TargetSnapshot>,
    pub(super) target_moved: bool,
    pub(super) locate_pending: bool,
}

impl Input {
    pub(in crate::tui) fn start(&mut self, same_folder: bool) {
        self.start_with(same_folder, None);
    }

    pub(in crate::tui) fn start_with(
        &mut self,
        same_folder: bool,
        before_target: Option<TargetSnapshot>,
    ) {
        self.active = same_folder;
        self.before_target = same_folder.then_some(before_target).flatten();
        self.target_moved = false;
        self.locate_pending = false;
        self.jump_wait = JumpWait::Idle;
        if !same_folder {
            self.clear_keys();
        }
    }

    pub(in crate::tui) fn track_paint(&mut self) {
        self.painted = Painted::Tracked(None);
        self.clear_marks_paint();
    }

    fn note_painted_hidden(&mut self) {
        self.before_target = None;
        self.painted = Painted::Tracked(None);
        self.clear_marks_paint();
    }

    pub(in crate::tui) fn clear_marks_paint(&mut self) {
        self.marks_paint = MarksPaint::None;
        self.unseen_marks.clear();
    }

    pub(in crate::tui) fn sync_marks(&mut self, selected: &BTreeSet<usize>) {
        if selected.is_empty() {
            self.clear_marks_paint();
        } else if !self.unseen_marks.is_empty() {
            self.unseen_marks.retain(|index| selected.contains(index));
        }
    }

    pub(in crate::tui) fn cursor_is_painted(&self, model: &Model) -> bool {
        match &self.painted {
            Painted::Untracked => true,
            Painted::Tracked(None) => false,
            Painted::Tracked(Some(frame)) => {
                frame.path == model.path
                    && frame.surface.cursor_drawn()
                    && frame.cursor == model.cursor
                    && frame.rows_rev == model.rows_rev
            }
        }
    }

    pub(in crate::tui) fn mark_row(&mut self, index: usize, painted: bool) {
        if !matches!(self.painted, Painted::Tracked(_)) {
            return;
        }
        if painted {
            self.unseen_marks.remove(&index);
            if self.unseen_marks.is_empty() {
                self.marks_paint = MarksPaint::Identified;
            }
        } else {
            self.unseen_marks.insert(index);
        }
    }

    pub(in crate::tui) fn unmark_row(&mut self, index: usize, empty: bool) {
        if empty {
            self.clear_marks_paint();
        } else {
            self.unseen_marks.remove(&index);
        }
    }

    pub(in crate::tui) fn delete_card_painted(&self, action_id: usize, token: usize) -> bool {
        match &self.painted {
            Painted::Untracked => true,
            Painted::Tracked(None) => false,
            Painted::Tracked(Some(frame)) => frame.surface.delete_painted(action_id, token),
        }
    }

    pub(in crate::tui) fn paste_question_painted(&self, id: usize) -> bool {
        match &self.painted {
            Painted::Untracked => true,
            Painted::Tracked(None) => false,
            Painted::Tracked(Some(frame)) => frame.surface.question_painted(id),
        }
    }

    fn painted_matches(
        &self,
        surface: DrawnSurface,
        rows_rev: u64,
        path: &Path,
        cursor: usize,
        eligible: bool,
    ) -> bool {
        matches!(
            &self.painted,
            Painted::Tracked(Some(frame))
                if frame.surface == surface
                    && frame.rows_rev == rows_rev
                    && frame.path == path
                    && frame.cursor == cursor
                    && frame.eligible == eligible
        )
    }

    fn set_painted(&mut self, frame: PaintedFrame) {
        self.painted = Painted::Tracked(Some(Box::new(frame)));
    }

    pub(in crate::tui) fn clear_painted(&mut self) {
        self.before_target = None;
        self.clear_marks_paint();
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

    fn target_is_painted(&self, model: &Model, frame: &PaintedFrame) -> bool {
        if frame.path != model.path {
            return false;
        }
        if model.selected.is_empty() {
            frame.surface.cursor_drawn()
                && if frame.rows_rev == model.rows_rev {
                    frame.cursor == model.cursor
                } else {
                    same_proven_target(frame.snapshot.as_ref(), target_snapshot(model).as_ref())
                }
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
        let needs_rows = matches!(
            action,
            "trash"
                | "trashArm"
                | "deletePermanently"
                | "rename"
                | "cut"
                | "copy"
                | "duplicate"
                | "editFile"
        );
        if !needs_listing && !needs_rows {
            return true;
        }
        match &self.painted {
            Painted::Untracked => true,
            Painted::Tracked(None) => false,
            Painted::Tracked(Some(frame)) => {
                if needs_listing {
                    frame.path == model.path
                } else {
                    self.target_is_painted(model, frame)
                }
            }
        }
    }

    pub(in crate::tui) fn is_active(&self) -> bool {
        self.active
    }

    pub(in crate::tui) fn preserved_before_target(&self) -> Option<TargetSnapshot> {
        (!self.target_moved)
            .then(|| self.before_target.clone())
            .flatten()
    }

    pub(in crate::tui) fn set_locate_pending(&mut self, pending: bool) {
        self.locate_pending = pending;
    }

    pub(in crate::tui::relist) fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub(super) fn clear_keys(&mut self) {
        self.keys.clear();
        self.queued_editor = None;
        self.queued_prefix = None;
        self.queued_jump = QueuedJump::Inherit;
        self.jump_wait = JumpWait::Idle;
    }

    #[cfg(test)]
    fn painted_snapshot_ptr(&self) -> Option<*const u8> {
        match &self.painted {
            Painted::Tracked(Some(frame)) => frame.snapshot.as_ref().map(TargetSnapshot::path_ptr),
            _ => None,
        }
    }
}

impl Model {
    pub(in crate::tui) fn track_paint(&mut self) {
        self.relist.input.track_paint();
    }

    pub(in crate::tui) fn note_painted_surface(&mut self, surface: DrawnSurface) {
        if surface == DrawnSurface::Hidden {
            self.relist.input.note_painted_hidden();
            return;
        }
        if self.selected.is_empty() {
            self.relist.input.clear_marks_paint();
        } else {
            self.relist.input.sync_marks(&self.selected);
            if !self.relist.input.unseen_marks.is_empty() {
                for index in self.visible().into_iter().take(surface.uncovered_slots()) {
                    if self.rows.contains_key(&index) {
                        self.relist.input.unseen_marks.remove(&index);
                    }
                }
            }
            if surface.marked_drawn() && self.relist.input.unseen_marks.is_empty() {
                self.relist.input.marks_paint = MarksPaint::Identified;
            }
        }
        let eligible = surface.cursor_drawn()
            && self.selected.is_empty()
            && self.rows.contains_key(&self.cursor)
            && !crate::tui::trashview::hides(self)
            && crate::tui::contents::displayed_operable(self, self.cursor);
        if self.relist.input.painted_matches(
            surface,
            self.rows_rev,
            &self.path,
            self.cursor,
            eligible,
        ) {
            return;
        }
        let snapshot = eligible.then(|| target_snapshot(self)).flatten();
        self.relist.input.set_painted(PaintedFrame {
            surface,
            rows_rev: self.rows_rev,
            path: self.path.clone(),
            cursor: self.cursor,
            eligible,
            snapshot,
        });
    }

    pub(in crate::tui) fn clear_painted(&mut self) {
        self.relist.input.clear_painted();
    }
}

#[cfg(test)]
#[path = "relist_queue_tests.rs"]
mod tests;
