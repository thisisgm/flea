// Lock-free disk symlink store and component-edge trie overlay for redo rebasing.
use super::trie::{has_parent_dir, PathTrie};
use crate::backend::iomount;
use crate::backend::link::{relative_target, LinkKind};
use crate::backend::mountinfo::MountTable;
use crate::backend::opsreq::destdir::spelled;
use crate::backend::undo::ItemIdentity;
use crate::backend::undorebase::CompactPath;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::ErrorKind;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

pub(super) const MAX_SYMLINK_HOPS: usize = 40;

// POSIX directory resolution follows a final symlink when the raw path ends with `/` or `/.`.
pub(crate) fn follows_final_symlink(path: &Path) -> bool {
    let bytes = path.as_os_str().as_bytes();
    bytes.len() > 1 && (bytes.ends_with(b"/") || bytes.ends_with(b"/."))
}

pub(super) fn push_components(target: &Path, into: &mut Vec<OsString>) {
    for comp in target.components() {
        match comp {
            Component::RootDir => into.push(OsString::from("/")),
            Component::CurDir => {}
            Component::ParentDir => into.push(OsString::from("..")),
            Component::Normal(s) => into.push(s.to_os_string()),
            Component::Prefix(p) => into.push(p.as_os_str().to_os_string()),
        }
    }
}

pub(super) fn stops_probe(path: &Path, mounts: &MountTable) -> bool {
    crate::backend::extclass::gvfs_class(path).is_some()
        || mounts
            .enclosing_raw(path)
            .is_some_and(|e| e.can_wedge() || e.is_autofs())
}

pub(super) fn disk_read_link(path: &Path) -> std::io::Result<PathBuf> {
    #[cfg(test)]
    {
        let held = crate::backend::undoshare::lock_is_held();
        crate::backend::undoprobe::disk_read_link(held);
        assert!(
            !held,
            "DiskLinks must never call read_link under undosharelock ({})",
            path.display()
        );
    }
    std::fs::read_link(path)
}

pub(super) fn disk_lstat(path: &Path) -> std::io::Result<std::fs::Metadata> {
    #[cfg(test)]
    {
        let held = crate::backend::undoshare::lock_is_held();
        crate::backend::undoprobe::disk_lstat(held);
        assert!(
            !held,
            "Capture must never call lstat under undosharelock ({})",
            path.display()
        );
    }
    path.symlink_metadata()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ExpectedListMeta {
    pub dev: u64,
    pub ino: u64,
    pub uid: u32,
    pub len: u64,
}

// Holds at most one verified directory descriptor for undo-lists plus lightweight expected file metadata.
#[derive(Clone)]
pub(crate) struct ListStream {
    pub dir_path: PathBuf,
    pub dir_fd: Option<Arc<File>>,
    pub pending_meta: HashMap<String, ExpectedListMeta>,
    pub known_meta: HashMap<String, (u64, ExpectedListMeta)>,
}

// Pre-captured local-mount disk symlinks, proven live hard-link aliases, and 1-FD list stream state,
// all built strictly outside undosharelock.
#[derive(Clone, Default)]
pub(crate) struct DiskLinks {
    // Only actual on-disk symlinks stored in a compact component-edge trie (zero path duplication at depth).
    links: PathTrie,
    // Extra live hard-link source paths proven via lock-free lstat to share a hard-linked inode.
    hardlink_aliases: Vec<(CompactPath, ItemIdentity, ItemIdentity)>,
    // Single verified undo-lists directory fd plus expected per-file metadata (0 held list fds).
    list_stream: Option<ListStream>,
}

impl DiskLinks {
    #[cfg(test)]
    pub(crate) fn has_links(&self) -> bool {
        self.links.has_links()
    }
    pub(super) fn get_link(&self, path: &Path) -> Option<&Path> {
        self.links.lookup(path)
    }
    pub(super) fn insert_link(&mut self, path: &Path, target: PathBuf) {
        self.links.set_live(path, target, false);
    }
    pub(super) fn push_hardlink_alias(
        &mut self,
        path: CompactPath,
        old: ItemIdentity,
        new: ItemIdentity,
    ) {
        self.hardlink_aliases.push((path, old, new));
    }
    pub(super) fn take_hardlink_aliases(
        &mut self,
    ) -> Vec<(CompactPath, ItemIdentity, ItemIdentity)> {
        std::mem::take(&mut self.hardlink_aliases)
    }
    pub(crate) fn set_list_stream(&mut self, stream: ListStream) {
        self.list_stream = Some(stream);
    }
    pub(crate) fn with_list_stream(stream: ListStream) -> Self {
        Self {
            list_stream: Some(stream),
            ..Self::default()
        }
    }
    pub(super) fn take_list_stream(&mut self) -> Option<ListStream> {
        self.list_stream.take()
    }

    pub(crate) fn probe_dirs(&mut self, dirs: impl IntoIterator<Item = PathBuf>) {
        let Ok(mounts) = iomount::mount_table() else {
            return;
        };
        let mut nonlinks = HashSet::new();
        for dir in dirs {
            self.probe_dir(&dir, &mounts, &mut nonlinks);
        }
    }

    fn probe_dir(&mut self, dir: &Path, mounts: &MountTable, nonlinks: &mut HashSet<PathBuf>) {
        let dir = spelled(dir);
        if dir.as_os_str().is_empty() {
            return;
        }
        let mut init = Vec::new();
        push_components(dir.as_ref(), &mut init);
        let mut queue: VecDeque<OsString> = init.into();
        let (mut cur, mut hops) = (PathBuf::new(), 0usize);
        while let Some(part) = queue.pop_front() {
            if part == "/" {
                cur = PathBuf::from("/");
                continue;
            }
            if part == ".." {
                cur.pop();
                continue;
            }
            if part == "." || part.is_empty() {
                continue;
            }
            cur.push(&part);
            if stops_probe(&cur, mounts) {
                break;
            }
            let target = if let Some(t) = self.links.lookup(&cur) {
                Some(t.to_path_buf())
            } else if nonlinks.contains(&cur) {
                None
            } else {
                match disk_read_link(&cur) {
                    Ok(t) => {
                        self.links.set_live(&cur, t.clone(), false);
                        Some(t)
                    }
                    Err(e)
                        if e.kind() == ErrorKind::NotFound
                            || e.raw_os_error() == Some(libc::ENOTDIR) =>
                    {
                        nonlinks.insert(cur.clone());
                        break;
                    }
                    Err(_) => {
                        nonlinks.insert(cur.clone());
                        None
                    }
                }
            };
            if let Some(target) = target {
                hops += 1;
                if hops > MAX_SYMLINK_HOPS {
                    break;
                }
                cur.pop();
                if target.is_absolute() {
                    cur.clear();
                }
                let mut prefix = Vec::new();
                push_components(&target, &mut prefix);
                for item in prefix.into_iter().rev() {
                    queue.push_front(item);
                }
            }
        }
    }
}

// Unified read-only disk snapshot + component-edge trie overlay; performs ZERO disk I/O.
#[derive(Default)]
pub(super) struct SymlinkView {
    disk: DiskLinks,
    trie: PathTrie,
}

impl SymlinkView {
    pub(super) fn new(disk: DiskLinks) -> Self {
        let trie = disk.links.clone();
        Self { disk, trie }
    }

    pub(super) fn reset(&mut self) {
        self.trie = self.disk.links.clone();
    }

    pub(super) fn has_links(&self) -> bool {
        self.trie.has_links()
    }
    pub(super) fn has_links_in_dir(&self, dir: &Path) -> bool {
        self.trie.has_links_in_dir(dir)
    }

    #[cfg(test)]
    pub(super) fn live_links(&self) -> usize {
        self.trie.live_links()
    }
    #[cfg(test)]
    pub(super) fn node_count(&self) -> usize {
        self.trie.node_count()
    }
    #[cfg(test)]
    pub(super) fn retained_bytes(&self) -> usize {
        self.trie.unique_backing_stats_with(&self.disk.links).2
    }

    pub(super) fn resolve_dir<'a>(&self, dir: &'a Path) -> Cow<'a, Path> {
        self.trie.resolve_dir(dir)
    }

    // Resolves ONLY parent directory components, preserving the final filename verbatim (never follows a leaf symlink),
    // except when the raw path ends with `/` or `/.`, where POSIX resolves the final symlink as a directory.
    pub(super) fn resolve_parent_only<'a>(&self, path: &'a Path) -> Cow<'a, Path> {
        if follows_final_symlink(path) {
            return self.trie.resolve_dir(path);
        }
        self.resolve_parent_keep_leaf(path)
    }

    // Resolves ONLY parent directory components, keeping the final leaf unfollowed even on trailing `/` or `/.`.
    fn resolve_parent_keep_leaf<'a>(&self, path: &'a Path) -> Cow<'a, Path> {
        let norm = spelled(path);
        if !norm.is_absolute() {
            return norm;
        }
        let (Some(parent), Some(name)) = (norm.parent(), norm.file_name()) else {
            return if has_parent_dir(norm.as_ref()) {
                Cow::Owned(self.trie.resolve_dir(norm.as_ref()).into_owned())
            } else {
                norm
            };
        };
        if !self.has_links() && !has_parent_dir(parent) {
            return norm;
        }
        match self.trie.resolve_dir(parent) {
            Cow::Borrowed(resolved) if resolved == parent => norm,
            resolved => Cow::Owned(resolved.join(name)),
        }
    }

    pub(super) fn record_link(&mut self, resolved_path: &Path, source: &Path, kind: &LinkKind) {
        let target = match kind {
            LinkKind::Absolute => Some(spelled(source).into_owned()),
            LinkKind::Relative => {
                let dest_dir = resolved_path.parent().unwrap_or(Path::new("/"));
                let resolved_src = self.resolve_parent_keep_leaf(source);
                Some(relative_target(dest_dir, resolved_src.as_ref()))
            }
            LinkKind::Hard => {
                let resolved_src = self.resolve_parent_only(source);
                self.trie
                    .lookup(resolved_src.as_ref())
                    .map(Path::to_path_buf)
            }
        };
        match target {
            Some(t) => self.trie.set_live(resolved_path, t, false),
            None => self.trie.remove_live(resolved_path),
        }
    }

    pub(super) fn clear_link_parts(&mut self, resolved_dir: &Path, name: &OsStr) {
        self.trie.clear_link_parts(resolved_dir, name);
    }

    pub(super) fn expire_subtree(&mut self, resolved_path: &Path) {
        self.trie.expire_subtree(resolved_path, false);
    }

    pub(super) fn move_path(&mut self, resolved_from: &Path, resolved_to: &Path) {
        self.trie.move_subtree(resolved_from, resolved_to, false);
    }

    pub(super) fn copy_path(&mut self, resolved_from: &Path, resolved_to: &Path) {
        self.trie.copy_subtree(resolved_from, resolved_to, false);
    }

    // Copies a single list record's symlink target text into resolved_dst_dir/dst_name, or clears any prior link there.
    pub(super) fn copy_link_parts(
        &mut self,
        resolved_src_dir: &Path,
        src_name: &OsStr,
        resolved_dst_dir: &Path,
        dst_name: &OsStr,
    ) {
        match self
            .trie
            .lookup_parts(resolved_src_dir, src_name)
            .map(Path::to_path_buf)
        {
            Some(t) => self
                .trie
                .set_live_parts(resolved_dst_dir, dst_name, t, false),
            None => self.trie.clear_link_parts(resolved_dst_dir, dst_name),
        }
    }
}
