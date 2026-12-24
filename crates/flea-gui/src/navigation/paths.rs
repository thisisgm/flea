//! The backend answers row paths in order without a request ID.
use super::{Anchor, Command, Navigator};
use crate::pane::Pane;
use std::collections::HashMap;

impl Navigator {
    pub(crate) fn discard_anchor(&mut self) {
        self.reread_after_paths = None;
        self.outline_reread = false;
        if self
            .anchor
            .take()
            .is_some_and(|anchor| anchor.need_paths.is_some())
        {
            self.gate.paths_orphans += 1;
        }
    }

    /// The re-read an outline line rides on, which leaves with that line for as long as it waits for names.
    pub(crate) fn outline_reread(&mut self, pane: &mut Pane, selected: &[usize]) -> bool {
        let asked = self.reread(pane, selected, false, false);
        self.outline_reread = asked && self.awaits_names();
        asked
    }

    /// Drops the re-read an outline line asked for; one that anything else asked for stays, and answers false.
    pub(crate) fn discard_outline_reread(&mut self) -> bool {
        let own = self.outline_reread && self.awaits_names();
        if own {
            self.discard_anchor();
        }
        own
    }

    pub(crate) fn awaits_names(&self) -> bool {
        self.reread_after_paths.is_some()
            || self
                .anchor
                .as_ref()
                .is_some_and(|anchor| anchor.need_paths.is_some())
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

impl Anchor {
    // The batched paths answer fills the names outside the held window before the re-list.
    pub fn fill_paths(&mut self, paths: &[String]) {
        let need = self.need_paths.take().unwrap_or_default();
        let prefix = self.path.trim_end_matches('/');
        let names: HashMap<_, _> = need
            .into_iter()
            .zip(paths)
            .filter_map(|(index, path)| {
                // The backend joins outline rows to this same listing base.
                let name = path
                    .strip_prefix(prefix)
                    .and_then(|rest| rest.strip_prefix('/'))
                    .unwrap_or_else(|| path.rsplit('/').next().unwrap_or(path));
                (!name.is_empty()).then_some((index, name))
            })
            .collect();
        if self.size_sort.is_some()
            && let Some(&name) = names.get(&self.index)
        {
            self.name = name.to_owned();
        }
        for mark in &mut self.marks {
            if mark.name.is_none() {
                mark.name = names.get(&mark.index).map(|name| (*name).to_owned());
            }
        }
    }
}
