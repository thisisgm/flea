// Unified lock-free replay-order capture session for local and shared redo rebasing.
use super::sym::{DiskLinks, ExpectedListMeta, ListStream};
use crate::backend::iomount;
use crate::backend::mountinfo::MountTable;
use crate::backend::opsreq::destdir::spelled;
use crate::backend::redo::Replay;
use crate::backend::undo::{list, ItemIdentity};
use crate::backend::undorebase::CompactPath;
use crate::error::FleaError;
use crate::jsondoc::Json;
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[path = "undorebasewalk.rs"]
mod walk;
use walk::Walker;

const MAX_LOCAL_CAPTURE_RETRIES: usize = 3;

// Explicit scan result so failed or truncated scans are never cached as complete.
#[derive(Clone)]
pub(crate) enum ScanOutcome {
    Complete(ListCapture),
    Incomplete,
}

// Compact summary of one fully scanned pending copy-list manifest plus lightweight fstat metadata (0 held fds).
#[derive(Clone, Default)]
pub(crate) struct ListCapture {
    pub base: PathBuf,
    pub explicit_dirs: Vec<PathBuf>,
    pub symlinks: Vec<(Option<PathBuf>, OsString)>,
    pub hardlink_sources: Vec<(Option<PathBuf>, OsString, ItemIdentity)>,
    pub expected: Option<ExpectedListMeta>,
}

impl ListCapture {
    pub(super) fn matches_source(&self, src: &ItemIdentity) -> bool {
        self.expected.is_some_and(|exp| {
            src.parts() == (exp.dev, exp.ino, list::REGULAR) && src.to_parts().3 == exp.len
        })
    }
}

// Lock-free capture session shared across local redo and shared-journal retry attempts.
pub(crate) struct Capture {
    disk: DiskLinks,
    // Disk paths confirmed not to be symlinks; value is true when ENOENT/ENOTDIR (children cannot exist on disk).
    nonlinks: HashMap<PathBuf, bool>,
    mounts: Option<Arc<MountTable>>,
    // ONLY lists scanned in full for pending redo replay; never populated with unscanned known lists.
    probed_lists: HashMap<PathBuf, ListCapture>,
    lists_dir_path: Option<PathBuf>,
    lists_dir_fd: Option<Arc<File>>,
    // Known move-only list metadata keyed by filename, kept strictly separate from probed_lists.
    known_list_meta: HashMap<String, (u64, ExpectedListMeta)>,
    probed_hardlinks: HashSet<PathBuf>,
}

impl Capture {
    pub(crate) fn new() -> Self {
        Self {
            disk: DiskLinks::default(),
            nonlinks: HashMap::new(),
            mounts: iomount::mount_table().ok(),
            probed_lists: HashMap::new(),
            lists_dir_path: None,
            lists_dir_fd: None,
            known_list_meta: HashMap::new(),
            probed_hardlinks: HashSet::new(),
        }
    }

    pub(crate) fn new_shared(shared_dir: &Path, lists_dir: Option<Arc<File>>) -> Self {
        let mut cap = Self::new();
        cap.lists_dir_path = Some(list::folder_in(shared_dir));
        cap.lists_dir_fd = lists_dir;
        cap
    }

    fn ensure_lists_dir_fd(&mut self) -> Option<Arc<File>> {
        if self.lists_dir_fd.is_some() {
            return self.lists_dir_fd.clone();
        }
        let dir = self.lists_dir_path.as_deref()?;
        self.lists_dir_fd = list::open_lists_dir(dir);
        self.lists_dir_fd.clone()
    }

    pub(crate) fn scan_known_lists(&mut self) {
        let Some(dir_path) = self.lists_dir_path.clone() else {
            return;
        };
        let Some(dir_fd) = self.ensure_lists_dir_fd() else {
            return;
        };
        let probed = &self.probed_lists;
        list::scan_known_lists_in(&dir_path, &dir_fd, &mut self.known_list_meta, |name| {
            probed
                .get(&dir_path.join(name))
                .and_then(|cap| cap.expected)
        });
    }

    fn scan_pending_list(
        &mut self,
        manifest_path: &Path,
        recorded: Option<&ItemIdentity>,
        want_hardlink: impl Fn(&ItemIdentity) -> bool,
    ) -> ScanOutcome {
        let norm = spelled(manifest_path);
        if let Some(dir_path) = self.lists_dir_path.as_deref()
            && norm.parent() == Some(spelled(dir_path).as_ref())
            && let Some(name) = norm.file_name().and_then(OsStr::to_str)
        {
            return match self.ensure_lists_dir_fd() {
                Some(dir_fd) => list::scan_list_at(&dir_fd, name, recorded, want_hardlink),
                None => ScanOutcome::Incomplete,
            };
        }
        list::scan_list_for_capture(manifest_path, recorded, want_hardlink)
    }

    fn take_list_stream(&mut self) -> Option<ListStream> {
        let dir_path = self.lists_dir_path.take()?;
        let norm_dir = spelled(&dir_path).into_owned();
        let mut pending_meta = HashMap::new();
        for (path, cap) in std::mem::take(&mut self.probed_lists) {
            let norm = spelled(&path);
            if norm.parent() == Some(norm_dir.as_path())
                && let Some(name) = norm.file_name().and_then(OsStr::to_str)
                && let Some(expected) = cap.expected
            {
                pending_meta.insert(name.to_owned(), expected);
            }
        }
        Some(ListStream {
            dir_path,
            dir_fd: self.lists_dir_fd.take(),
            pending_meta,
            known_meta: std::mem::take(&mut self.known_list_meta),
        })
    }

    pub(crate) fn into_disk(mut self) -> DiskLinks {
        if let Some(stream) = self.take_list_stream() {
            self.disk.set_list_stream(stream);
        }
        self.disk
    }

    pub(crate) fn into_lists_only_disk(mut self) -> DiskLinks {
        let mut disk = DiskLinks::default();
        if let Some(stream) = self.take_list_stream() {
            disk.set_list_stream(stream);
        }
        disk
    }

    pub(crate) fn probe_recreated_dirs(
        &mut self,
        recreated: &[(CompactPath, ItemIdentity, ItemIdentity)],
    ) {
        let mut walker = Walker::new(self, &[], true);
        for (p, _, _) in recreated {
            let _ = walker.resolve_dir(p.dir());
        }
    }

    pub(crate) fn for_local_redo(
        redo: &[Result<Replay, FleaError>],
        recreated: &[(CompactPath, ItemIdentity, ItemIdentity)],
        hardlinks: &[(ItemIdentity, ItemIdentity)],
    ) -> (DiskLinks, bool) {
        let mut cap = Self::new();
        for _ in 0..MAX_LOCAL_CAPTURE_RETRIES {
            let missing = {
                let mut walker = Walker::new(&mut cap, hardlinks, true);
                for (p, _, _) in recreated {
                    let _ = walker.resolve_dir(p.dir());
                }
                for replay in redo.iter().rev().flatten() {
                    for (step, input, parent, _) in replay.steps_data().1 {
                        if let Some((p, _)) = &parent {
                            let _ = walker.resolve_dir(p);
                        }
                        walker.step_local(&step, input.as_ref());
                    }
                }
                walker.record_trie_stats();
                walker.missing
            };
            if !missing {
                return (cap.into_disk(), false);
            }
        }
        (DiskLinks::default(), true)
    }

    pub(crate) fn walk_json_redos(
        &mut self,
        redos: &[Json],
        recreated: &[(CompactPath, ItemIdentity, ItemIdentity)],
        hardlinks: &[(ItemIdentity, ItemIdentity)],
        probe: bool,
    ) -> bool {
        let mut walker = Walker::new(self, hardlinks, probe);
        for (p, _, _) in recreated {
            let _ = walker.resolve_dir(p.dir());
        }
        walker.walk_json_redos(redos);
        walker.record_trie_stats();
        walker.missing
    }
}
