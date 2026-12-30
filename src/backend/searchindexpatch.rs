// Directory reconciliation visits contiguous and extra spans and moves only the dense tail when a row goes.
use super::*;

#[path = "searchindexpatch_rows.rs"]
pub(super) mod rows;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Patch {
    Skipped,
    Unchanged,
    Changed,
}

impl Index {
    fn abort_patch(&mut self, reason: Refusal) -> Patch {
        self.survivors = self.rows.len();
        self.mark_partial(reason);
        Patch::Changed
    }

    // A moved or replaced directory must discard its old descendants even when its name and kind agree.
    #[cfg(test)]
    pub(crate) fn reset_tree(
        &mut self, root: &Path, rel: &Path, hidden: bool, body: &str, watch: Option<&super::super::searchwatch::Core>,
    ) -> bool {
        self.reset_tree_impact(root, rel, hidden, body, watch, None)
    }

    pub(crate) fn reset_tree_impact(
        &mut self, root: &Path, rel: &Path, hidden: bool, body: &str,
        watch: Option<&super::super::searchwatch::Core>,
        mut impact: Option<&mut super::super::searchdelta::PatchImpact>,
    ) -> bool {
        let parent = match self.parent(rel.as_os_str().as_bytes()) {
            Ok(parent) => parent,
            Err(reason) => {
                self.mark_partial(reason);
                return false;
            }
        };
        if !hidden && !self.has_directory(parent) {
            return false;
        }
        self.begin_patch();
        if let Some(impact) = impact.as_deref_mut() {
            impact.push_bytes(rel.as_os_str().as_bytes());
        }
        if let Err(reason) = self.drop_block_watched(parent, impact.as_deref_mut()) {
            let _ = self.abort_patch(reason);
            return true;
        }
        self.survivors = self.rows.len();
        let path = root.join(rel);
        let probe = path.clone();
        let directory = super::super::iomount::call(&path, body, "search", move || {
            match probe.symlink_metadata() {
                Ok(meta) => Ok(meta.is_dir()),
                Err(error) if matches!(error.raw_os_error(), Some(2 | 20 | 40)) => Ok(false),
                Err(error) => Err(error),
            }
        });
        match directory {
            Ok(Ok(true)) => {
                let before = self.rows.len();
                self.fill_subtrees(root, &[rel.as_os_str().as_bytes().to_vec()], hidden, body, watch);
                if let Some(impact) = impact {
                    self.record_added_impact(before, impact);
                }
            }
            Ok(Ok(false)) => {}
            _ if watch.is_none_or(|watch| watch.note_refusal(rel, body, true)) => {
                self.mark_partial("unreadable");
            }
            _ => {}
        }
        self.reclaim();
        true
    }

    #[cfg(test)]
    pub(crate) fn patch_dir(&mut self, root: &Path, rel: &Path, hidden: bool, body: &str) -> bool {
        self.patch_watched(root, rel, hidden, body, None)
    }

    #[cfg(test)]
    pub(crate) fn patch_watched(
        &mut self,
        root: &Path,
        rel: &Path,
        hidden: bool,
        body: &str,
        watch: Option<&super::super::searchwatch::Core>,
    ) -> bool {
        self.patch_watched_outcome(root, rel, hidden, body, watch) != Patch::Skipped
    }

    #[cfg(test)]
    pub(crate) fn patch_watched_outcome(
        &mut self,
        root: &Path,
        rel: &Path,
        hidden: bool,
        body: &str,
        watch: Option<&super::super::searchwatch::Core>,
    ) -> Patch {
        self.patch_watched_inner(root, rel, hidden, body, watch, None, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn patch_watched_inner(
        &mut self,
        root: &Path,
        rel: &Path,
        hidden: bool,
        body: &str,
        watch: Option<&super::super::searchwatch::Core>,
        impact: Option<&mut super::super::searchdelta::PatchImpact>,
        ready: Option<super::super::searchpatch::Read>,
    ) -> Patch {
        let parent = match self.parent(rel.as_os_str().as_bytes()) {
            Ok(parent) => parent,
            Err(reason) => {
                self.mark_partial(reason);
                return Patch::Skipped;
            }
        };
        // A queued event or own write can still name a directory hidden by the parent patch.
        if !hidden && !self.has_directory(parent) {
            return Patch::Skipped;
        }
        let Ok(listing) = self.read_watched(root, rel, body, watch, ready) else {
            return Patch::Skipped;
        };
        self.apply_directory_patch_impact(parent, root, rel, hidden, body, watch, listing, impact)
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_directory_patch(
        &mut self, parent: u32, root: &Path, rel: &Path, hidden: bool, body: &str,
        watch: Option<&super::super::searchwatch::Core>, listing: Option<super::super::searchread::Directory>,
    ) -> Patch {
        self.apply_directory_patch_impact(parent, root, rel, hidden, body, watch, listing, None)
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_directory_patch_impact(
        &mut self, parent: u32, root: &Path, rel: &Path, hidden: bool, body: &str,
        watch: Option<&super::super::searchwatch::Core>, listing: Option<super::super::searchread::Directory>,
        mut impact: Option<&mut super::super::searchdelta::PatchImpact>,
    ) -> Patch {
        if let Some(reason) = listing.as_ref().and_then(|listing| listing.partial) {
            self.mark_partial(reason);
            return Patch::Skipped;
        }
        let epoch_before = self.epoch;
        let partial_before = self.partial;
        self.begin_patch();
        let Some(listing) = listing else {
            if let Some(impact) = impact.as_deref_mut() {
                impact.push_bytes(rel.as_os_str().as_bytes());
            }
            if let Err(reason) = self.drop_block_watched(parent, impact.as_deref_mut()) {
                return self.abort_patch(reason);
            }
            if let Some((container, name)) = self.blocks.identity(parent) {
                let mut found = None;
                for row in self.blocks.dir_rows(container) {
                    #[cfg(test)]
                    self.scanned
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if self.rows[row as usize].name == name {
                        found = Some(row as usize);
                        break;
                    }
                }
                if let Some(row) = found
                    && let Err(reason) = self.remove_row(row)
                {
                    return self.abort_patch(reason);
                }
            }
            self.survivors = self.rows.len();
            if self.moves.is_empty() && !self.needs_reclaim() && self.partial == partial_before {
                self.epoch = epoch_before;
                return Patch::Unchanged;
            }
            self.reclaim();
            return Patch::Changed;
        };
        let mut wanted = HashMap::new();
        let mut wanted_gio = HashMap::new();
        let has_gio = listing.has_gio();
        for (name, flags, stat, target) in listing.visible_entries_gio(hidden) {
            if !self.includes(name.as_bytes(), flags) {
                continue;
            }
            match self.names.intern(name.as_bytes()) {
                Ok(name) => {
                    wanted.insert(name, flags);
                    if has_gio && let Some(stat) = stat {
                        wanted_gio.insert(name, (stat, target.to_string()));
                    }
                }
                Err(reason) => {
                    self.mark_partial(reason);
                    return Patch::Skipped;
                }
            }
        }
        let mut removed_trees = Vec::new();
        for row in self.blocks.dir_rows(parent) {
            let entry = self.rows[row as usize];
            if entry.flags().is_dir()
                && !wanted.get(&entry.name).is_some_and(|flags| flags.is_dir())
            {
                removed_trees.push(entry.name);
            }
        }
        let mut mutated = !removed_trees.is_empty();
        for name in removed_trees {
            if let Some(watch) = watch {
                watch.forget(&rel.join(OsStr::from_bytes(self.names.get(name))));
            }
            let dir = match self.blocks.directory(&self.names, parent, name) {
                Ok(dir) => dir,
                Err(reason) => return self.abort_patch(reason),
            };
            if let Err(reason) = self.drop_block_watched(dir, impact.as_deref_mut()) {
                return self.abort_patch(reason);
            }
        }
        let spans = match self.blocks.dir_spans_desc(parent) {
            Ok(spans) => spans,
            Err(reason) => return self.abort_patch(reason),
        };
        // Descending order guarantees swap_remove never moves an unvisited row of `parent`.
        for (start, end) in spans {
            for row in (start..end).rev() {
                #[cfg(test)]
                self.scanned
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let entry = self.rows[row as usize];
                let name = entry.name;
                if let Some(&flags) = wanted
                    .get(&name)
                    .filter(|flags| flags.is_dir() == entry.flags().is_dir())
                {
                    if entry.flags().0 != flags.0 {
                        self.visible.invalidate(row as usize);
                        self.set_flags(row as usize, flags);
                        if let Some(impact) = impact.as_deref_mut() {
                            impact.push_child(rel, self.names.get(name));
                        }
                        mutated = true;
                    }
                    if let Some((stat, target)) = wanted_gio.remove(&name)
                        && self.gio.insert(parent, name, stat, &target)
                    {
                        self.visible.invalidate(row as usize);
                        if let Some(impact) = impact.as_deref_mut() {
                            impact.push_child(rel, self.names.get(name));
                        }
                        mutated = true;
                    }
                    if let Some(impact) = impact.as_deref_mut() {
                        impact.recheck_child(rel, self.names.get(name));
                    }
                    wanted.remove(&name);
                } else {
                    if let Some(impact) = impact.as_deref_mut() {
                        impact.push_child(rel, self.names.get(name));
                    }
                    if let Err(reason) = self.remove_row(row as usize) {
                        return self.abort_patch(reason);
                    }
                    mutated = true;
                }
            }
        }
        self.survivors = self.rows.len();
        mutated |= !wanted.is_empty();
        let mut added_dirs = Vec::new();
        for (name, flags) in wanted {
            let bytes = self.names.get(name).to_vec();
            if let Err(reason) = self.push_name(parent, &bytes, flags) {
                self.mark_partial(reason);
                break;
            }
            if let Some(impact) = impact.as_deref_mut() {
                impact.push_child(rel, &bytes);
            }
            if let Some((stat, target)) = wanted_gio.remove(&name) {
                self.gio.insert(parent, name, stat, &target);
            }
            if flags.is_dir() {
                added_dirs.push(
                    rel.join(OsStr::from_bytes(&bytes))
                        .as_os_str()
                        .as_bytes()
                        .to_vec(),
                );
            }
        }
        if !mutated && !self.needs_reclaim() && self.partial == partial_before {
            self.epoch = epoch_before;
            return Patch::Unchanged;
        }
        let before_subtrees = self.rows.len();
        self.fill_subtrees(root, &added_dirs, hidden, body, watch);
        if let Some(impact) = impact {
            self.record_added_impact(before_subtrees, impact);
        }
        self.reclaim();
        Patch::Changed
    }

    fn read_watched(
        &mut self, root: &Path, rel: &Path, body: &str,
        watch: Option<&super::super::searchwatch::Core>,
        ready: Option<super::super::searchpatch::Read>,
    ) -> super::super::searchpatch::Read {
        let watch_failed = watch.is_some_and(|watch| !watch.arm_local(rel, body));
        let read = ready.unwrap_or_else(|| read_bounded(&root.join(rel), body, rel.as_os_str().is_empty()));
        let reason = if watch_failed { Some("watch_failed") } else if read.is_err() { Some("unreadable") } else { None };
        if watch.is_none_or(|watch| watch.note_refusal(rel, body, reason.is_some()))
            && let Some(reason) = reason
        {
            self.mark_partial(reason);
        }
        read
    }

    fn fill_subtrees(
        &mut self,
        root: &Path,
        added: &[Vec<u8>],
        hidden: bool,
        body: &str,
        watch: Option<&super::super::searchwatch::Core>,
    ) {
        let mut pending = added.to_vec();
        while let Some(raw) = pending.pop() {
            if self.storage_refused() {
                return;
            }
            let rel = Path::new(OsStr::from_bytes(&raw));
            let entries = match self.read_watched(root, rel, body, watch, None) {
                Ok(Some(entries)) => entries,
                // The walk's rule: a local directory gone since its parent was read is not unreadable, and the parent's watch reports it.
                Ok(None)
                    if !rel.as_os_str().is_empty()
                        && !super::super::iomount::is_remote(&root.join(rel), body) =>
                {
                    continue
                }
                Ok(None) => {
                    self.mark_partial("unreadable");
                    continue;
                }
                Err(_) => continue,
            };
            if let Some(reason) = entries.partial {
                self.mark_partial(reason);
            }
            if !self.push_directory_read(rel.as_os_str(), &entries, hidden) {
                return;
            }
            for (name, flags) in entries.visible_entries(hidden) {
                if flags.is_dir() {
                    pending.push(rel.join(name).as_os_str().as_bytes().to_vec());
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "searchindexpatch_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "searchindexpatch_dot_hidden_tests.rs"]
mod dot_hidden_tests;
