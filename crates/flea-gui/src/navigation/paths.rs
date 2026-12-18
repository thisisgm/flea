//! The backend answers row paths in order without a request ID.
use super::{Anchor, Command, Navigator};
use crate::pane::Pane;

impl Navigator {
    pub(crate) fn discard_anchor(&mut self) {
        self.reread_after_paths = None;
        if self
            .anchor
            .take()
            .is_some_and(|anchor| anchor.need_paths.is_some())
        {
            self.gate.paths_orphans += 1;
        }
    }

    pub(crate) fn reset_paths(&mut self) {
        self.discard_anchor();
        self.gate.paths_orphans = 0;
        self.gate.paths_pending = false;
    }

    pub(crate) fn consume_orphan_paths(&mut self) -> bool {
        if self.gate.paths_orphans == 0 {
            return false;
        }
        self.gate.paths_orphans -= 1;
        if self.gate.paths_orphans == 0
            && !self
                .anchor
                .as_ref()
                .is_some_and(|anchor| anchor.need_paths.is_some())
        {
            self.gate.paths_pending = false;
        }
        true
    }

    pub(crate) fn resume_reread_after_paths(&mut self, pane: &mut Pane) {
        if self.gate.paths_pending || self.gate.clip_pending {
            return;
        }
        if let Some(anchor) = self.reread_after_paths.take()
            && !pane.busy()
            && anchor.path == pane.path()
        {
            self.request_reread(pane, anchor);
        }
    }

    pub(super) fn request_reread(&mut self, pane: &mut Pane, mut anchor: Anchor) -> bool {
        let need = anchor.unnamed();
        if !need.is_empty() && (self.gate.paths_pending || self.gate.clip_pending) {
            self.reread_after_paths = Some(anchor);
            return true;
        }
        if let Some(action) = pane.row_action(need) {
            anchor.need_paths = Some(action.rows.clone());
            self.gate.paths_pending = true;
            self.anchor = Some(anchor);
            self.emit(Command::Paths(action));
            return true;
        }
        self.start_anchor(pane, anchor)
    }
}
