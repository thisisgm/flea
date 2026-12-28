//! A refresh may select a row and hand it to inline rename only on its own landing.
use super::{
    anchor,
    history::{parent_of, select_match},
    Navigator, Refusal,
};
use crate::pane::{swap::Options, Pane};
use flea::protocol::OpenFolder;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreationTarget {
    pub(crate) path: String,
    pub(crate) expected_parent: (u64, u64),
    pub(crate) rename: bool,
}

impl CreationTarget {
    fn parent_in(&self, base: &str, open: &[OpenFolder]) -> bool {
        let Some(name) = parent_of(&self.path)
            .strip_prefix(base.trim_end_matches('/'))
            .and_then(|name| name.strip_prefix('/'))
        else {
            return false;
        };
        open.iter()
            .any(|folder| folder.name == name && folder.identity == Some(self.expected_parent))
    }

    fn parent_matches(&self, pane: &Pane) -> bool {
        self.parent_in(pane.path(), &pane.open_folders)
    }

    fn leaf_name(&self, folder: &str) -> Option<String> {
        std::path::Path::new(&self.path)
            .strip_prefix(folder)
            .ok()
            .map(|name| name.to_string_lossy().into_owned())
    }
}

enum RefreshTarget {
    Select(Option<String>),
    Created(CreationTarget),
}

impl RefreshTarget {
    fn path(&self) -> Option<&str> {
        match self {
            Self::Select(path) => path.as_deref(),
            Self::Created(target) => Some(&target.path),
        }
    }
}

pub(super) struct OwedRefresh {
    path: String,
    target: RefreshTarget,
}

impl Navigator {
    // An operation changed the listing: re-read in place, re-selecting the path it produced.
    pub fn refresh(&mut self, pane: &mut Pane, select: Option<String>) -> Result<bool, Refusal> {
        self.refresh_selected(pane, RefreshTarget::Select(select))
    }

    pub(crate) fn refresh_created(
        &mut self,
        pane: &mut Pane,
        target: CreationTarget,
    ) -> Result<bool, Refusal> {
        self.refresh_selected(pane, RefreshTarget::Created(target))
    }

    fn refresh_selected(
        &mut self,
        pane: &mut Pane,
        target: RefreshTarget,
    ) -> Result<bool, Refusal> {
        let path = pane.path().to_owned();
        if pane.busy() {
            if pane.place() != path {
                return Err(Refusal::Busy);
            }
            pane.swap.own();
            // Let the older listing finish before issuing the selected refresh.
            self.cancel_refresh_rename();
            self.refresh_owed = Some(OwedRefresh { path, target });
            return Ok(false);
        }
        let creation = self.select_refresh_target(target);
        let options = Options {
            kept_query: pane.state.query.clone(),
            in_place: true,
            independent_viewport: self.viewport.is_some(),
            restore_name: if creation.is_some() {
                pane.held.row(pane.cursor).map(|row| row.name.to_owned())
            } else {
                self.pending_select
                    .as_deref()
                    .and_then(|target| std::path::Path::new(target).strip_prefix(&path).ok())
                    .map(|name| name.to_string_lossy().into_owned())
            },
            ..Options::default()
        };
        let opened = self.open_without_history(pane, &path, options, None, false)?;
        if opened {
            self.creation_select = creation.map(|target| (pane.list_requests, target));
        }
        Ok(opened)
    }

    // The listed line carries the parent facts before the rows choose their landing window.
    pub(super) fn settle_creation_listed(&mut self, pane: &mut Pane) {
        let Some((request, target)) = self.creation_select.clone() else {
            return;
        };
        if request != pane.list_requests {
            return;
        }
        let Some(pending) = pane.swap.pending.as_mut() else {
            return;
        };
        if pending.ready.is_none() && target.parent_in(&pending.path, &pending.folder.open) {
            pending.options.restore_name = target.leaf_name(&pending.path);
        }
    }

    fn select_refresh_target(&mut self, target: RefreshTarget) -> Option<CreationTarget> {
        self.discard_anchor();
        self.drop_select();
        match target {
            RefreshTarget::Select(path) => {
                self.pending_select = path;
                None
            }
            RefreshTarget::Created(target) => {
                self.pending_select = Some(target.path.clone());
                Some(target)
            }
        }
    }

    // Pays a refresh queued behind the older list before restoring that list's anchor.
    pub(super) fn pay_refresh(&mut self, pane: &mut Pane) -> bool {
        let Some(owed) = self
            .refresh_owed
            .take()
            .filter(|owed| owed.path == pane.path())
        else {
            return false;
        };
        let held = owed.target.path().is_some_and(|target| {
            let names = pane.held.rows.iter().map(|row| row.name.as_str());
            select_match(names, target, &owed.path).is_some()
        });
        if held && self.watch.stale {
            self.creation_select = self
                .select_refresh_target(owed.target)
                .map(|target| (pane.list_requests, target));
            self.watch.owe(pane.now());
            false
        } else {
            let _ = self.refresh_selected(pane, owed.target);
            true
        }
    }

    pub(crate) fn take_refresh_rename(&mut self, pane: &Pane) -> Option<String> {
        let (request, path) = self.rename_landed.take()?;
        (request == pane.list_requests).then_some(path)
    }

    pub(crate) fn cancel_refresh_rename(&mut self) {
        if let Some(OwedRefresh {
            target: RefreshTarget::Created(target),
            ..
        }) = &mut self.refresh_owed
        {
            target.rename = false;
        }
        if let Some((_, target)) = &mut self.creation_select {
            target.rename = false;
        }
        self.rename_landed = None;
    }

    pub(super) fn check_creation_parent(&mut self, pane: &Pane) {
        if self
            .creation_select
            .as_ref()
            .is_some_and(|(request, target)| {
                self.pending_select.as_ref() == Some(&target.path)
                    && (*request != pane.list_requests || !target.parent_matches(pane))
            })
        {
            self.drop_select();
        }
    }

    pub(crate) fn landing_select(&mut self, pane: &mut Pane, selected: &mut Vec<usize>) {
        // A search arms its return while the query stands, so its own landings leave it armed.
        if pane.state.search {
            return;
        }
        self.check_creation_parent(pane);
        let Some(target) = self.pending_select.clone() else {
            self.climb = None;
            return;
        };
        if anchor::apply_select(pane, &target, selected) {
            self.landed = Some((pane.held.listing, pane.cursor));
            self.owe_line(pane, self.climb_line(&target));
            let rename = self
                .creation_select
                .take()
                .is_some_and(|(request, creation)| {
                    request == pane.list_requests && creation.path == target && creation.rename
                });
            self.drop_select();
            if rename {
                self.rename_landed = Some((pane.list_requests, target));
            }
        } else if pane.held.total == 0 {
            self.drop_select();
        } else {
            self.locate_select(pane, &target);
        }
    }
}
