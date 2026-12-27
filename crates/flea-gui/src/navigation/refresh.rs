//! A refresh may select a row and hand it to inline rename only on its own landing.
use super::{anchor, history::select_match, Navigator, Refusal};
use crate::pane::{swap::Options, Pane};

pub(super) struct OwedRefresh {
    path: String,
    select: Option<String>,
    rename: bool,
}

impl Navigator {
    // An operation changed the listing: re-read in place, re-selecting the path it produced.
    pub fn refresh(&mut self, pane: &mut Pane, select: Option<String>) -> Result<bool, Refusal> {
        self.refresh_selected(pane, select, false)
    }

    pub(crate) fn refresh_created(
        &mut self,
        pane: &mut Pane,
        path: String,
    ) -> Result<bool, Refusal> {
        self.refresh_selected(pane, Some(path), true)
    }

    fn refresh_selected(
        &mut self,
        pane: &mut Pane,
        select: Option<String>,
        rename: bool,
    ) -> Result<bool, Refusal> {
        let path = pane.path().to_owned();
        if pane.busy() {
            if pane.place() != path {
                return Err(Refusal::Busy);
            }
            pane.swap.own();
            // The older list did not ask for this target; let its pair finish before issuing the selected list.
            self.rename_select = None;
            self.refresh_owed = Some(OwedRefresh {
                path,
                select,
                rename,
            });
            return Ok(false);
        }
        self.discard_anchor();
        self.drop_select();
        self.pending_select = select;
        let options = Options {
            kept_query: pane.state.query.clone(),
            in_place: true,
            independent_viewport: self.viewport.is_some(),
            restore_name: self
                .pending_select
                .as_deref()
                .and_then(|target| std::path::Path::new(target).strip_prefix(&path).ok())
                .map(|name| name.to_string_lossy().into_owned()),
            ..Options::default()
        };
        let opened = self.open_without_history(pane, &path, options, None, false)?;
        if opened && rename {
            self.arm_refresh_rename(pane);
        }
        Ok(opened)
    }

    fn arm_refresh_rename(&mut self, pane: &Pane) {
        self.rename_select = self
            .pending_select
            .clone()
            .map(|path| (pane.list_requests, path));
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
        let held = owed.select.as_deref().is_some_and(|target| {
            let names = pane.held.rows.iter().map(|row| row.name.as_str());
            select_match(names, target, &owed.path).is_some()
        });
        if held && self.watch.stale {
            self.pending_select = owed.select;
            if owed.rename {
                self.arm_refresh_rename(pane);
            }
            self.watch.owe(pane.now());
            false
        } else {
            let _ = self.refresh_selected(pane, owed.select, owed.rename);
            true
        }
    }

    pub(crate) fn take_refresh_rename(&mut self, pane: &Pane) -> Option<String> {
        let (request, path) = self.rename_landed.take()?;
        (request == pane.list_requests).then_some(path)
    }

    pub(crate) fn cancel_refresh_rename(&mut self) {
        if let Some(owed) = &mut self.refresh_owed {
            owed.rename = false;
        }
        self.rename_select = None;
        self.rename_landed = None;
    }

    pub(crate) fn landing_select(&mut self, pane: &mut Pane, selected: &mut Vec<usize>) {
        // A search arms its return while the query stands, so its own landings leave it armed.
        if pane.state.search {
            return;
        }
        let Some(target) = self.pending_select.clone() else {
            self.climb = None;
            return;
        };
        if anchor::apply_select(pane, &target, selected) {
            if self
                .rename_select
                .as_ref()
                .is_some_and(|(request, path)| *request == pane.list_requests && path == &target)
            {
                self.rename_landed = Some((pane.list_requests, target.clone()));
            }
            self.landed = Some((pane.held.listing, pane.cursor));
            self.owe_line(pane, self.climb_line(&target));
            self.drop_select();
        } else if pane.held.total == 0 {
            self.drop_select();
        } else {
            self.locate_select(pane, &target);
        }
    }
}
