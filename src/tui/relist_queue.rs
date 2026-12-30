//! Queued key buffer state and last-painted snapshot tracking for same-folder re-lists.
use crate::tui::{input::Key, relist::TargetSnapshot};
use std::{collections::VecDeque, time::Instant};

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
    Tracked(Option<TargetSnapshot>),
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
    }

    pub(in crate::tui) fn note_painted(&mut self, snapshot: Option<TargetSnapshot>) {
        self.painted = Painted::Tracked(snapshot);
    }

    pub(in crate::tui) fn clear_painted(&mut self) {
        if matches!(self.painted, Painted::Tracked(_)) {
            self.painted = Painted::Tracked(None);
        }
    }

    pub(in crate::tui) fn painted_target(&self) -> Option<Option<TargetSnapshot>> {
        match &self.painted {
            Painted::Untracked => None,
            Painted::Tracked(snapshot) => Some(snapshot.clone()),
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
}
