// Replay-order symlink and hard-link walker driving lock-free Capture over local and JSON redo steps.
use super::super::path::split_path;
use super::super::sym::{
    disk_lstat, disk_read_link, follows_final_symlink, push_components, stops_probe,
    MAX_SYMLINK_HOPS,
};
use super::super::trie::{LinkState, Origin, PathTrie};
use super::{Capture, ScanOutcome};
use crate::backend::link::{relative_target, LinkKind};
use crate::backend::opsreq::destdir::spelled;
use crate::backend::undo::ItemIdentity;
use crate::backend::undorebase::CompactPath;
use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

#[path = "undorebasewalk_json.rs"]
mod json;

const S_IFDIR: u32 = 0o040000;
const S_IFLNK: u32 = 0o120000;
const REGULAR_KIND: &str = "32768";

pub(super) struct Walker<'a> {
    cap: &'a mut Capture,
    // Single authoritative component-edge trie holding both directory origins and live symlink states.
    trie: PathTrie,
    hardlinks: HashMap<(u64, u64, u32), Vec<(ItemIdentity, ItemIdentity)>>,
    probe: bool,
    pub(super) missing: bool,
}

impl<'a> Walker<'a> {
    pub(super) fn new(
        cap: &'a mut Capture,
        hardlinks: &[(ItemIdentity, ItemIdentity)],
        probe: bool,
    ) -> Self {
        let mut by_item: HashMap<_, Vec<_>> = HashMap::new();
        for (old, new) in hardlinks {
            by_item
                .entry(old.parts())
                .or_default()
                .push((old.clone(), new.clone()));
        }
        Self {
            cap,
            trie: PathTrie::default(),
            hardlinks: by_item,
            probe,
            missing: false,
        }
    }

    pub(super) fn record_trie_stats(&self) {
        #[cfg(test)]
        {
            let (nodes, map_nodes, bytes) = self.trie.unique_backing_stats();
            crate::backend::undoprobe::trie_backing(nodes, map_nodes, bytes);
        }
    }

    // Returns (Some(target), false) on symlink, (None, true) if absent/ENOTDIR on disk, (None, false) otherwise.
    fn probe_disk_link(&mut self, dc: &Path, virtual_cur: &Path) -> (Option<PathBuf>, bool) {
        if let Some(target) = self.cap.disk.get_link(dc).map(Path::to_path_buf) {
            self.trie.set_live(virtual_cur, target.clone(), false);
            return (Some(target), false);
        }
        if let Some(&absent) = self.cap.nonlinks.get(dc) {
            return (None, absent);
        }
        if !self.probe {
            self.missing = true;
            return (None, false);
        }
        let Some(mounts) = self.cap.mounts.as_deref() else {
            return (None, false);
        };
        if stops_probe(dc, mounts) {
            self.cap.nonlinks.insert(dc.to_path_buf(), true);
            return (None, true);
        }
        match disk_read_link(dc) {
            Ok(target) => {
                self.cap.disk.insert_link(dc, target.clone());
                self.trie.set_live(virtual_cur, target.clone(), false);
                (Some(target), false)
            }
            Err(e)
                if e.kind() == ErrorKind::NotFound || e.raw_os_error() == Some(libc::ENOTDIR) =>
            {
                self.cap.nonlinks.insert(dc.to_path_buf(), true);
                (None, true)
            }
            Err(_) => {
                self.cap.nonlinks.insert(dc.to_path_buf(), false);
                (None, false)
            }
        }
    }

    fn probe_leaf(&mut self, res: &Path, disk: Option<&Path>) {
        let (origin, link) = self.trie.step_info(res);
        if link != LinkState::Unset {
            return;
        }
        let effective = match origin {
            Origin::Inherit => disk.map(Path::to_path_buf),
            Origin::Disk(base) => Some((*base).clone()),
            Origin::Created | Origin::Absent => None,
        };
        if let Some(dc) = effective {
            let _ = self.probe_disk_link(&dc, res);
        }
    }

    // Resolves `dir` through the unified trie, probing missing local disk components on demand.
    pub(super) fn resolve_dir(&mut self, dir: &Path) -> (PathBuf, Option<PathBuf>) {
        let norm = spelled(dir);
        if !norm.is_absolute() {
            return (norm.into_owned(), None);
        }
        let mut init = Vec::new();
        push_components(norm.as_ref(), &mut init);
        let mut queue: VecDeque<OsString> = init.into();
        let (mut cur, mut disk_cur, mut hops) = (PathBuf::new(), Some(PathBuf::new()), 0usize);
        while let Some(part) = queue.pop_front() {
            if part == "/" {
                cur = PathBuf::from("/");
                disk_cur = Some(PathBuf::from("/"));
                continue;
            }
            if part == ".." {
                cur.pop();
                disk_cur = self.trie.effective_origin(&cur);
                continue;
            }
            if part == "." || part.is_empty() {
                continue;
            }
            cur.push(&part);
            let (origin, link) = self.trie.step_info(&cur);
            match origin {
                Origin::Inherit => {
                    if let Some(dc) = &mut disk_cur {
                        dc.push(&part);
                    }
                }
                Origin::Disk(base) => disk_cur = Some((*base).clone()),
                Origin::Created | Origin::Absent => disk_cur = None,
            }
            let target = match link {
                LinkState::Live(t) => Some(t),
                LinkState::NotLink => None,
                LinkState::Unset => match disk_cur.clone() {
                    Some(dc) => {
                        let (hit, gone) = self.probe_disk_link(&dc, &cur);
                        if gone {
                            disk_cur = None;
                        }
                        hit
                    }
                    None => None,
                },
            };
            if let Some(target) = target {
                hops += 1;
                if hops > MAX_SYMLINK_HOPS {
                    return (norm.into_owned(), None);
                }
                cur.pop();
                if target.is_absolute() {
                    cur.clear();
                }
                disk_cur = self.trie.effective_origin(&cur);
                let mut prefix = Vec::new();
                push_components(&target, &mut prefix);
                for item in prefix.into_iter().rev() {
                    queue.push_front(item);
                }
            }
        }
        (cur, disk_cur)
    }

    fn resolve_parent(&mut self, path: &Path) -> (PathBuf, Option<PathBuf>) {
        self.resolve_parent_mode(path, true)
    }

    fn resolve_parent_mode(&mut self, path: &Path, follow: bool) -> (PathBuf, Option<PathBuf>) {
        if follow && follows_final_symlink(path) {
            return self.resolve_dir(path);
        }
        let norm = spelled(path);
        let (parent, name) = split_path(&norm);
        if name.is_empty() {
            return self.resolve_dir(&norm);
        }
        let (res_dir, disk_dir) = self.resolve_dir(parent);
        (res_dir.join(name), disk_dir.map(|d| d.join(name)))
    }

    fn check_hardlink(&mut self, disk_path: Option<&Path>, recorded: Option<&ItemIdentity>) {
        if self.hardlinks.is_empty() {
            return;
        }
        let (Some(dc), Some(id)) = (disk_path, recorded) else {
            return;
        };
        let Some(pairs) = self.hardlinks.get(&id.parts()) else {
            return;
        };
        let Some((old, new)) = pairs
            .iter()
            .rev()
            .find(|(old, _)| id.unchanged_for_move(old))
            .cloned()
        else {
            return;
        };
        if self.cap.probed_hardlinks.contains(dc) {
            return;
        }
        if !self.probe {
            self.missing = true;
            return;
        }
        self.cap.probed_hardlinks.insert(dc.to_path_buf());
        let Some(mounts) = self.cap.mounts.as_deref() else {
            return;
        };
        if stops_probe(dc, mounts) {
            return;
        }
        if let Ok(meta) = disk_lstat(dc) {
            let live = ItemIdentity::record(&meta);
            if live.unedited(&new) && !new.changed_after(&live) {
                self.cap
                    .disk
                    .push_hardlink_alias(CompactPath::from_path(dc), old, new);
            }
        }
    }

    fn on_moved(
        &mut self,
        from: &Path,
        to: &Path,
        before_kind: Option<u32>,
        input: Option<&ItemIdentity>,
    ) {
        let (res_from, disk_from) = self.resolve_parent(from);
        let (res_to, _) = self.resolve_parent(to);
        self.check_hardlink(disk_from.as_deref(), input);
        if before_kind == Some(S_IFLNK) || before_kind.is_none() {
            self.probe_leaf(&res_from, disk_from.as_deref());
        }
        match before_kind {
            Some(S_IFDIR) | None => self.trie.move_subtree(&res_from, &res_to, true),
            Some(S_IFLNK) => {
                let target = self.trie.lookup(&res_from).map(Path::to_path_buf);
                self.trie.set_nonlink(&res_from, Origin::Absent);
                match target {
                    Some(t) => self.trie.set_live(&res_to, t, true),
                    None => self.trie.set_nonlink(&res_to, Origin::Created),
                }
            }
            Some(_) => {
                self.trie.set_nonlink(&res_from, Origin::Absent);
                self.trie.set_nonlink(&res_to, Origin::Created);
            }
        }
    }

    fn on_copied_inline(
        &mut self,
        from: &Path,
        to: &Path,
        src_kind: Option<u32>,
        input: Option<&ItemIdentity>,
    ) {
        let (res_from, disk_from) = self.resolve_parent(from);
        let (res_to, _) = self.resolve_parent(to);
        self.check_hardlink(disk_from.as_deref(), input);
        if src_kind == Some(S_IFLNK) {
            self.probe_leaf(&res_from, disk_from.as_deref());
        }
        match src_kind {
            Some(S_IFDIR) => self.trie.copy_subtree(&res_from, &res_to, true),
            Some(S_IFLNK) => match self.trie.lookup(&res_from).map(Path::to_path_buf) {
                Some(t) => self.trie.set_live(&res_to, t, true),
                None => self.trie.set_nonlink(&res_to, Origin::Created),
            },
            _ => self.trie.set_nonlink(&res_to, Origin::Created),
        }
    }

    fn on_copied_list(&mut self, manifest_path: &Path, to: &Path, recorded: Option<&ItemIdentity>) {
        let (res_dest, _) = self.resolve_dir(to);
        let summary = if let Some(cached) = self
            .cap
            .probed_lists
            .get(manifest_path)
            .filter(|cap| recorded.is_none_or(|src| cap.matches_source(src)))
        {
            cached.clone()
        } else if !self.probe {
            self.missing = true;
            return;
        } else {
            let need_hl = !self.hardlinks.is_empty();
            let hardlinks = &self.hardlinks;
            match self.cap.scan_pending_list(manifest_path, recorded, |id| {
                need_hl && hardlinks.contains_key(&id.parts())
            }) {
                ScanOutcome::Complete(summary) => {
                    self.cap
                        .probed_lists
                        .insert(manifest_path.to_path_buf(), summary.clone());
                    summary
                }
                ScanOutcome::Incomplete => {
                    self.missing = true;
                    return;
                }
            }
        };
        let (res_base, disk_base) = if summary.base.is_absolute() {
            self.resolve_dir(&summary.base)
        } else {
            (PathBuf::new(), None)
        };
        for dir in &summary.explicit_dirs {
            let _ = self.resolve_dir(dir);
        }
        for (explicit, name) in &summary.symlinks {
            let (res_src, disk_src) = match explicit {
                Some(p) => self.resolve_parent(p),
                None => (
                    res_base.join(name),
                    disk_base.as_ref().map(|d| d.join(name)),
                ),
            };
            self.probe_leaf(&res_src, disk_src.as_deref());
            if let Some(target) = self.trie.lookup(&res_src).map(Path::to_path_buf) {
                self.trie.set_live_parts(&res_dest, name, target, true);
            }
        }
        for (explicit, name, id) in &summary.hardlink_sources {
            let disk_src = match explicit {
                Some(p) => self.resolve_parent(p).1,
                None => disk_base.as_ref().map(|d| d.join(name)),
            };
            self.check_hardlink(disk_src.as_deref(), Some(id));
        }
    }

    fn on_linked(
        &mut self,
        path: &Path,
        source: &Path,
        kind: &LinkKind,
        src_is_sym: bool,
        input: Option<&ItemIdentity>,
    ) {
        let (res_path, _) = self.resolve_parent(path);
        let (res_src, disk_src) = self.resolve_parent(source);
        self.check_hardlink(disk_src.as_deref(), input);
        if *kind == LinkKind::Hard && src_is_sym {
            self.probe_leaf(&res_src, disk_src.as_deref());
        }
        let target = match kind {
            LinkKind::Absolute => Some(spelled(source).into_owned()),
            LinkKind::Relative => {
                let (rel_src, _) = self.resolve_parent_mode(source, false);
                let dest_dir = res_path.parent().unwrap_or(Path::new("/"));
                Some(relative_target(dest_dir, &rel_src))
            }
            LinkKind::Hard => self.trie.lookup(&res_src).map(Path::to_path_buf),
        };
        match target {
            Some(t) => self.trie.set_live(&res_path, t, true),
            None => self.trie.set_nonlink(&res_path, Origin::Created),
        }
    }

    fn on_create_nonlink(&mut self, path: &Path, origin: Origin) {
        let (res_path, _) = self.resolve_parent(path);
        self.trie.set_nonlink(&res_path, origin);
    }

    fn on_trashed(&mut self, original: &Path, input: Option<&ItemIdentity>) {
        let (res_orig, disk_orig) = self.resolve_parent(original);
        self.check_hardlink(disk_orig.as_deref(), input);
        self.trie.expire_subtree(&res_orig, true);
    }
}
