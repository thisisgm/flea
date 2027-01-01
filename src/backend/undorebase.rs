// A batch of moves applied to a stored document in one walk, by the identity each move replaced.
use super::undo::ItemIdentity;
use std::collections::HashSet;
use std::ffi::OsStr;
use std::path::Path;

#[path = "undorebasepairs.rs"]
mod pairs;
use pairs::Pairs;
#[path = "undorebasestep.rs"]
mod step;
pub(crate) use step::{rebase_replay_step, rebase_step};
#[path = "undorebasecap.rs"]
mod cap;
#[path = "undorebasepath.rs"]
mod path;
#[path = "undorebasesym.rs"]
mod sym;
#[path = "undorebasetrie.rs"]
mod trie;
pub(crate) use cap::{Capture, ListCapture, ScanOutcome};
use path::Recreated;
pub(crate) use path::{split_path, CompactPath, PathPool};
pub(crate) use sym::{DiskLinks, ExpectedListMeta, ListStream};

// Applies moved pairs in order and path-qualified recreated pairs at most once, keeping recreated items off undo entries.
pub(crate) struct RebaseMap {
    changes: Pairs,
    recreated: Recreated,
    rebased_lists: HashSet<u64>,
    failed_lists: HashSet<u64>,
    list_stream: Option<ListStream>,
    rebases_lists: bool,
    list_update_failed: bool,
}

impl RebaseMap {
    pub(crate) fn new<'a>(
        pairs: impl IntoIterator<Item = (&'a ItemIdentity, &'a ItemIdentity)>,
    ) -> RebaseMap {
        RebaseMap {
            changes: Pairs::new(pairs),
            recreated: Recreated::default(),
            rebased_lists: HashSet::new(),
            failed_lists: HashSet::new(),
            list_stream: None,
            rebases_lists: false,
            list_update_failed: false,
        }
    }

    #[cfg(test)]
    pub(crate) fn split<'a>(
        changes: impl IntoIterator<Item = (&'a ItemIdentity, &'a ItemIdentity)>,
        recreated: impl IntoIterator<Item = (&'a Path, &'a ItemIdentity, &'a ItemIdentity)>,
    ) -> RebaseMap {
        Self::split_with_links(changes, recreated, DiskLinks::default())
    }

    pub(crate) fn split_with_links<'a>(
        changes: impl IntoIterator<Item = (&'a ItemIdentity, &'a ItemIdentity)>,
        recreated: impl IntoIterator<Item = (&'a Path, &'a ItemIdentity, &'a ItemIdentity)>,
        mut disk: DiskLinks,
    ) -> RebaseMap {
        let list_stream = disk.take_list_stream();
        RebaseMap {
            changes: Pairs::new(changes),
            recreated: Recreated::new(recreated, disk),
            rebased_lists: HashSet::new(),
            failed_lists: HashSet::new(),
            list_stream,
            rebases_lists: true,
            list_update_failed: false,
        }
    }

    pub(crate) fn split_compact_with_links<'a>(
        changes: impl IntoIterator<Item = (&'a ItemIdentity, &'a ItemIdentity)>,
        recreated: impl IntoIterator<Item = (&'a CompactPath, &'a ItemIdentity, &'a ItemIdentity)>,
        mut disk: DiskLinks,
    ) -> RebaseMap {
        let list_stream = disk.take_list_stream();
        RebaseMap {
            changes: Pairs::new(changes),
            recreated: Recreated::new_compact(recreated, disk),
            rebased_lists: HashSet::new(),
            failed_lists: HashSet::new(),
            list_stream,
            rebases_lists: true,
            list_update_failed: false,
        }
    }

    pub(crate) fn for_local_redo(
        changes: &[(ItemIdentity, ItemIdentity)],
        recreated: &[(CompactPath, ItemIdentity, ItemIdentity)],
        hardlinks: &[(ItemIdentity, ItemIdentity)],
        redo: &[Result<super::redo::Replay, crate::error::FleaError>],
    ) -> (RebaseMap, bool) {
        let (disk, incomplete) = if !recreated.is_empty() && !redo.is_empty() {
            Capture::for_local_redo(redo, recreated, hardlinks)
        } else {
            (DiskLinks::default(), false)
        };
        let active = if incomplete { &[][..] } else { recreated };
        let map = Self::split_compact_with_links(
            changes.iter().map(|(old, new)| (old, new)),
            active.iter().map(|(path, old, new)| (path, old, new)),
            disk,
        );
        (map, incomplete)
    }

    // The map of an operation that moved nothing.
    pub(crate) fn unmoved() -> RebaseMap {
        RebaseMap {
            changes: Pairs::default(),
            recreated: Recreated::default(),
            rebased_lists: HashSet::new(),
            failed_lists: HashSet::new(),
            list_stream: None,
            rebases_lists: false,
            list_update_failed: false,
        }
    }

    // Whether any pair affecting undo entries starts at this item.
    pub(crate) fn names_undo(&self, item: (u64, u64, u32)) -> bool {
        self.changes.names(item)
    }

    // Whether any initial pair affecting redo entries starts at this item (used by canonical scanning).
    pub(crate) fn names_redo(&self, item: (u64, u64, u32)) -> bool {
        self.changes.names(item) || self.recreated.names_initial(item)
    }

    // Whether any currently active redo pair starts at this item (identity-first guard for copy-list records).
    pub(crate) fn names_live_redo(&self, item: (u64, u64, u32)) -> bool {
        self.changes.names(item) || self.recreated.names_live(item)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.changes.is_empty() && self.recreated.is_empty()
    }
    pub(crate) fn has_changes(&self) -> bool {
        !self.changes.is_empty()
    }
    pub(crate) fn has_recreated(&self) -> bool {
        !self.recreated.is_empty()
    }
    pub(crate) fn has_live_recreated(&self) -> bool {
        self.recreated.has_live()
    }
    pub(crate) fn has_links(&self) -> bool {
        self.recreated.has_links()
    }
    pub(crate) fn has_links_in_dir(&self, dir: &Path) -> bool {
        self.recreated.has_links_in_dir(dir)
    }
    pub(crate) fn resolve_dir<'a>(&self, dir: &'a Path) -> std::borrow::Cow<'a, Path> {
        self.recreated.resolve_dir(dir)
    }
    pub(crate) fn has_active_under(&self, dir: &Path) -> bool {
        self.recreated.has_active_under(dir)
    }
    #[cfg(test)]
    pub(crate) fn live_link_count(&self) -> usize {
        self.recreated.live_link_count()
    }
    #[cfg(test)]
    pub(crate) fn link_trie_nodes(&self) -> usize {
        self.recreated.link_trie_nodes()
    }
    #[cfg(test)]
    pub(crate) fn link_trie_retained_bytes(&self) -> usize {
        self.recreated.link_trie_retained_bytes()
    }
    pub(crate) fn rebases_lists(&self) -> bool {
        self.rebases_lists
    }
    pub(crate) fn list_stream(&self) -> Option<&ListStream> {
        self.list_stream.as_ref()
    }
    pub(crate) fn reset_walk(&mut self) {
        self.recreated.reset();
        self.rebased_lists.clear();
        self.failed_lists.clear();
        self.list_update_failed = false;
    }
    pub(crate) fn mark_list_rebased(&mut self, nonce: u64) {
        self.rebased_lists.insert(nonce);
    }
    pub(crate) fn is_list_rebased(&self, nonce: u64) -> bool {
        self.rebased_lists.contains(&nonce)
    }
    pub(crate) fn mark_list_failed(&mut self, nonce: Option<u64>) {
        self.list_update_failed = true;
        if let Some(nonce) = nonce {
            self.failed_lists.insert(nonce);
        }
    }
    pub(crate) fn is_list_failed(&self, nonce: u64) -> bool {
        self.failed_lists.contains(&nonce)
    }
    pub(crate) fn list_update_failed(&self) -> bool {
        self.list_update_failed
    }
    pub(crate) fn expire_in_dir_resolved(&mut self, resolved_dir: &Path, name: &OsStr) {
        self.recreated.expire_in_dir_resolved(resolved_dir, name);
    }
    pub(crate) fn copy_link_in_list(
        &mut self,
        resolved_base: &Path,
        from: &[u8],
        resolved_dest: &Path,
        name: &OsStr,
    ) {
        self.recreated
            .copy_link_in_list(resolved_base, from, resolved_dest, name);
    }
    fn expire_path(&mut self, path: &Path) {
        self.recreated.expire_path(path);
    }
    fn copy_path(&mut self, from: &Path, to: &Path) {
        self.recreated.copy_path(from, to);
    }
    fn record_link(&mut self, path: &Path, source: &Path, kind: &super::link::LinkKind) {
        self.recreated.record_link(path, source, kind);
    }
    fn expire_subtree(&mut self, path: &Path) {
        self.recreated.expire_subtree(path);
    }
    fn move_path(&mut self, from: &Path, to: &Path) {
        self.recreated.move_path(from, to);
    }

    // The test an undo entry step uses: only moved items, unchanged since the old record.
    pub(crate) fn moved(&self, identity: &mut ItemIdentity) {
        self.changes
            .chase(identity, ItemIdentity::unchanged_for_move);
    }

    // The test a redo entry step or input uses: moved items chain, recreated items map at most once at the live path.
    pub(crate) fn redo_moved_at(&self, path: Option<&Path>, identity: &mut ItemIdentity) {
        if !self
            .changes
            .chase(identity, ItemIdentity::unchanged_for_move)
            && let Some(path) = path
        {
            let _ = self
                .recreated
                .once_path(path, identity, ItemIdentity::unchanged_for_move);
        }
    }

    // Zero-allocation lookup for copy-list records already split into (dir, name).
    pub(crate) fn redo_moved_at_parts(
        &self,
        parts: Option<(&Path, &OsStr)>,
        identity: &mut ItemIdentity,
    ) {
        if !self
            .changes
            .chase(identity, ItemIdentity::unchanged_for_move)
            && let Some((dir, name)) = parts
        {
            let _ =
                self.recreated
                    .once_parts(dir, name, identity, ItemIdentity::unchanged_for_move);
        }
    }

    // Fast path for common-base copy-list records whose base directory was resolved once per manifest.
    pub(crate) fn redo_moved_at_resolved(
        &self,
        resolved_dir: &Path,
        name: &OsStr,
        identity: &mut ItemIdentity,
    ) {
        if !self
            .changes
            .chase(identity, ItemIdentity::unchanged_for_move)
        {
            let _ = self.recreated.once_resolved_parts(
                resolved_dir,
                name,
                identity,
                ItemIdentity::unchanged_for_move,
            );
        }
    }

    // The looser test a redo's parent folder uses: the same item, whatever changed in it.
    pub(crate) fn redo_item_at(&self, path: Option<&Path>, identity: &mut ItemIdentity) {
        if !self.changes.chase(identity, ItemIdentity::same_item)
            && let Some(path) = path
        {
            let _ = self
                .recreated
                .once_path(path, identity, ItemIdentity::same_item);
        }
    }

    // Link folder lookup: checks lexical parent first, then resolves symlinked parent folders without matching unrelated dirs.
    fn redo_folder_at(&self, path: Option<&Path>, identity: &mut ItemIdentity) {
        if !self.changes.chase(identity, ItemIdentity::same_item)
            && let Some(path) = path
        {
            let _ = self
                .recreated
                .once_folder(path, identity, ItemIdentity::same_item);
        }
    }
}

#[cfg(test)]
#[path = "undorebase_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "undorebase_stack_tests.rs"]
mod stack_tests;

#[cfg(test)]
#[path = "undorebase_r3_tests.rs"]
mod r3_tests;

#[cfg(test)]
#[path = "undorebase_r4_tests.rs"]
mod r4_tests;

#[cfg(test)]
#[path = "undorebase_r4_lock_tests.rs"]
mod r4_lock_tests;

#[cfg(test)]
#[path = "undorebase_r5_tests.rs"]
mod r5_tests;

#[cfg(test)]
#[path = "undorebase_r6_tests.rs"]
mod r6_tests;

#[cfg(test)]
#[path = "undorebase_r6_perf_tests.rs"]
mod r6_perf_tests;

#[cfg(test)]
#[path = "undorebase_r7_tests.rs"]
mod r7_tests;

#[cfg(test)]
#[path = "undorebase_r7_retry_tests.rs"]
mod r7_retry_tests;

#[cfg(test)]
#[path = "undorebase_r7_perf_tests.rs"]
mod r7_perf_tests;

#[cfg(test)]
#[path = "undorebase_r7_cow_tests.rs"]
mod r7_cow_tests;

#[cfg(test)]
#[path = "undorebase_r8_tests.rs"]
mod r8_tests;

#[cfg(test)]
#[path = "undorebase_r8_scan_tests.rs"]
mod r8_scan_tests;

#[cfg(test)]
#[path = "undorebase_r8_cow_tests.rs"]
mod r8_cow_tests;

#[cfg(test)]
#[path = "undorebase_r9_scan_tests.rs"]
mod r9_scan_tests;

#[cfg(test)]
#[path = "undorebase_r9_write_tests.rs"]
mod r9_write_tests;

#[cfg(test)]
#[path = "undorebase_r10_local_tests.rs"]
mod r10_local_tests;
