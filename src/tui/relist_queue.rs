//! Queued key buffer state and last-painted snapshot tracking for same-folder re-lists.
#[path = "relist_marks.rs"]
mod marks;
#[path = "relist_paint.rs"]
mod paint;

use crate::tui::{
    input::Key,
    relist::{RowIdentity, TargetSnapshot},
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
}

#[cfg(test)]
#[path = "relist_queue_tests.rs"]
mod tests;
