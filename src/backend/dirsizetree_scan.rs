// Directory scanning and bounded-descriptor subtree walks used by incremental tree refresh.
use super::{push_name, Node, Tree, NONE};
use crate::backend::dirsize::stat::{self, Entry, Identity};
use crate::backend::dirsize::{for_each_entry, Stop};
use crate::backend::dirsizewatch::TreeWatch;
use std::ffi::CStr;
use std::fs::File;
use std::ops::Range;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

pub(in crate::backend::dirsizewatch) type SubMount = (PathBuf, String, String, String);

pub(super) struct ScannedDir {
    pub(super) files_bytes: u64,
    pub(super) dirs: Vec<(Range<usize>, u64, u64)>,
    pub(super) names: Vec<u8>,
}

struct PendingLevel {
    idx: u32,
    id: Identity,
    entered_name: Option<Range<usize>>,
    entered_id: Identity,
    pending: std::vec::IntoIter<(Range<usize>, u64, u64)>,
    names: Vec<u8>,
}

#[cfg(test)]
thread_local! {
    pub(super) static SUB_MOUNTS_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(super) fn sub_mounts(root: &Path, mounts: &str) -> Vec<SubMount> {
    #[cfg(test)]
    SUB_MOUNTS_CALLS.with(|calls| calls.set(calls.get() + 1));
    let canonical = std::fs::canonicalize(root).ok();
    let spelled = crate::backend::opsreq::destdir::spelled(root);
    let base = canonical.as_deref().unwrap_or(spelled.as_ref());
    let mut under: Vec<SubMount> = mounts
        .lines()
        .filter_map(|line| {
            let id = line.split_whitespace().next()?;
            let (mount, fstype, majmin, _) = crate::mount_fields::parse_line(line)?;
            (mount != base && mount.starts_with(base))
                .then(|| (mount, majmin, fstype, id.to_owned()))
        })
        .collect();
    under.sort_unstable();
    under
}

pub(super) fn watchable_root(path: &Path, entry: &Entry, mounts: &str) -> bool {
    let by_path = crate::backend::mountinfo::mount_type_in(path, mounts);
    if by_path.as_deref() == Some("autofs") || entry.automount {
        return false;
    }
    if crate::backend::extclass::gvfs_class(path)
        .is_some_and(crate::backend::extclass::refuses_folder_sizes)
    {
        return false;
    }
    let kinds = [
        by_path,
        crate::backend::mountinfo::fstype_for_dev(entry.dev, mounts),
    ];
    !kinds.iter().flatten().any(|kind| {
        kind == "autofs"
            || crate::backend::netfs::is_network_fstype(kind)
            || crate::backend::netfs::inotify_blind(kind)
    })
}

pub(super) fn scan_dir(
    dir: &File,
    dev: u64,
    mount: Option<u64>,
    stop: Stop<'_>,
    buf: &mut [u8],
) -> Option<ScannedDir> {
    let mut files_bytes = 0u64;
    let mut dirs = Vec::new();
    let mut names = Vec::new();
    let ok = for_each_entry(dir, buf, stop, |name| {
        let Some(meta) = stat::child(dir, name, false) else {
            return false;
        };
        if meta.is_file() && meta.nlink > 1 {
            return false;
        }
        let same_mount = mount.zip(meta.mount).is_none_or(|(a, b)| a == b);
        if meta.is_dir() && !meta.automount && meta.dev == dev && same_mount {
            let start = names.len();
            names.extend_from_slice(name.to_bytes_with_nul());
            dirs.push((start..names.len(), meta.ino, meta.size));
        } else {
            let Some(sum) = files_bytes.checked_add(meta.size) else {
                return false;
            };
            files_bytes = sum;
        }
        true
    });
    ok.then_some(ScannedDir {
        files_bytes,
        dirs,
        names,
    })
}

pub(super) struct SubtreeRoot<'a> {
    pub(super) parent_dir: &'a File,
    pub(super) parent_idx: u32,
    pub(super) name_nul: &'a [u8],
    pub(super) ino: u64,
}

impl Tree {
    pub(super) fn add_subtree(
        &mut self,
        root: SubtreeRoot<'_>,
        stop: Stop<'_>,
        watch: &TreeWatch,
        buf: &mut [u8],
    ) -> Option<u32> {
        let SubtreeRoot {
            parent_dir,
            parent_idx,
            name_nul,
            ino: root_ino,
        } = root;
        let cap = watch.cap_limit();
        let name_cstr = CStr::from_bytes_with_nul(name_nul).ok()?;
        let root_id = (self.dev, root_ino, self.mount);
        let mut dir = stat::open_same_at(parent_dir.as_raw_fd(), name_cstr, root_id)?;
        let mut stack: Vec<PendingLevel> = Vec::new();
        let mut cur_parent = parent_idx;
        let mut cur_name = name_nul.to_vec();
        let mut cur_ino = root_ino;
        let mut cur_entered: Option<Range<usize>> = None;
        let mut added_root = NONE;
        loop {
            if stop.requested() || self.live >= cap || self.nodes.len() >= cap.saturating_mul(2) {
                return None;
            }
            let idx = u32::try_from(self.nodes.len()).ok()?;
            if idx == NONE {
                return None;
            }
            let wd = watch.arm_fd(&dir)?;
            let (name_start, name_len) = push_name(&mut self.names, &cur_name)?;
            self.nodes.push(Node {
                ino: cur_ino,
                self_bytes: 0,
                files_bytes: 0,
                wd,
                parent: cur_parent,
                first_child: NONE,
                next_sibling: NONE,
                name_start,
                name_len,
                alive: true,
            });
            self.live += 1;
            if added_root == NONE {
                added_root = idx;
            } else {
                self.nodes[idx as usize].next_sibling = self.nodes[cur_parent as usize].first_child;
                self.nodes[cur_parent as usize].first_child = idx;
            }
            let scanned = scan_dir(&dir, self.dev, self.mount, stop, buf)?;
            let cur_id = (self.dev, cur_ino, self.mount);
            // Read the folder's own size after arming its watch so growth before arming is never lost.
            let entry = stat::of(&dir)?;
            if entry.identity() != cur_id || entry.nlink == 0 {
                return None;
            }
            let added_bytes = entry.size.checked_add(scanned.files_bytes)?;
            self.total_bytes = self.total_bytes.checked_add(added_bytes)?;
            self.nodes[idx as usize].self_bytes = entry.size;
            self.nodes[idx as usize].files_bytes = scanned.files_bytes;
            stack.push(PendingLevel {
                idx,
                id: cur_id,
                entered_name: cur_entered.take(),
                entered_id: cur_id,
                pending: scanned.dirs.into_iter(),
                names: scanned.names,
            });
            loop {
                let level = stack.last_mut()?;
                let level_idx = level.idx;
                if let Some((range, cino, _)) = level.pending.next() {
                    let cname = &level.names[range.clone()];
                    let cstr = CStr::from_bytes_with_nul(cname).ok()?;
                    dir = stat::open_same_at(dir.as_raw_fd(), cstr, (self.dev, cino, self.mount))?;
                    cur_parent = level_idx;
                    cur_name = cname.to_vec();
                    cur_ino = cino;
                    cur_entered = Some(range);
                    break;
                }
                let finished = stack.pop()?;
                let Some(parent_level) = stack.last() else {
                    let ok = stat::child(parent_dir, name_cstr, false)
                        .is_some_and(|meta| meta.identity() == root_id);
                    return ok.then_some(added_root);
                };
                dir = stat::open_same_at(dir.as_raw_fd(), c"..", parent_level.id)?;
                if let Some(entered) = finished.entered_name {
                    let entered_cstr =
                        CStr::from_bytes_with_nul(&parent_level.names[entered]).ok()?;
                    if stat::child(&dir, entered_cstr, false)
                        .is_none_or(|meta| meta.identity() != finished.entered_id)
                    {
                        return None;
                    }
                }
            }
        }
    }
}
