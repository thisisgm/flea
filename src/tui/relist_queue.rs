//! Queued key buffer state and last-painted snapshot tracking for same-folder re-lists.
#[path = "relist_marks.rs"]
mod marks;
#[path = "relist_paint.rs"]
mod paint;

use crate::tui::{
    input::Key,
    model::Model,
    relist::{arm_still_valid, arm_targets, ArmTargets, RowIdentity, TargetSnapshot},
};
use marks::{MarksPaint, UnseenMarks};
use paint::PaintedFrame;
use std::{
    collections::{BTreeMap, VecDeque},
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

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum PointerTarget {
    #[default]
    Clear,
    Rejected,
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
    pointer_target: PointerTarget,
    menu_target: Option<ArmTargets>,
    marks_paint: MarksPaint,
    unseen_marks: UnseenMarks,
    seen_marks: BTreeMap<usize, RowIdentity>,
    marks_rev: u64,
    #[cfg(test)]
    unseen_sync_probes: usize,
    #[cfg(test)]
    unseen_viewport_probes: usize,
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

    pub(in crate::tui) fn has_queued_non_pointer_key(&self) -> bool {
        self.keys.iter().any(|queued| queued.key.pointer.is_none())
    }

    pub(super) fn clear_queued_keys(&mut self) {
        self.keys.clear();
        self.queued_editor = None;
        self.queued_prefix = None;
        self.queued_jump = QueuedJump::Inherit;
    }

    pub(super) fn clear_keys(&mut self) {
        self.clear_queued_keys();
        self.jump_wait = JumpWait::Idle;
    }

    pub(in crate::tui) fn take_menu_target(&mut self) -> Option<ArmTargets> {
        self.menu_target.take()
    }

    pub(in crate::tui) fn clear_menu_target(&mut self) {
        self.menu_target = None;
    }

    pub(in crate::tui) fn note_rejected_pointer_press(&mut self) {
        if self.is_tracking_paint() {
            self.pointer_target = PointerTarget::Rejected;
        }
    }

    pub(in crate::tui) fn clear_missed_pointer_target(&mut self) {
        self.pointer_target = PointerTarget::Clear;
    }

    pub(super) fn pointer_target_rejected(&self) -> bool {
        self.pointer_target == PointerTarget::Rejected
    }

    pub(in crate::tui) fn can_act_on_rows_with_proof(
        &self,
        model: &Model,
        action: &str,
        menu_proof: Option<&ArmTargets>,
    ) -> bool {
        if self.can_act_on_rows(model, action) {
            return true;
        }
        let Some(proof) = menu_proof else {
            return false;
        };
        if self.pointer_target_rejected() || matches!(self.painted, Painted::Tracked(None)) {
            return false;
        }
        if !model.selected.is_empty() && !self.marks_are_painted() {
            return false;
        }
        if action == "editFile" && !matches!(proof, ArmTargets::Cursor { .. }) {
            return false;
        }
        arm_still_valid(model, proof)
    }
}

impl Model {
    pub(in crate::tui) fn capture_menu_target(&mut self) {
        self.relist.input.menu_target = (self.selected.is_empty()
            && self.relist.input.menu_target_is_painted(self))
        .then(|| arm_targets(self, "trashArm"))
        .flatten();
    }
}

#[cfg(test)]
#[path = "relist_queue_tests.rs"]
mod tests;
