// A slow mount's statfs is a network round trip (about 800 ms on the NAS), so it runs on a worker, never the loop.
use super::events::Event;
use super::extclass::{classify_entry_with_magic, fstype_is_network, gvfs_class, gvfs_root, resolved_in};
use super::fsinfo::Info;
use super::mountinfo::{mount_entry_in, on_system_volume, MountEntry};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use crate::backend::events::Sender;
use std::sync::Arc;
use std::time::{Duration, Instant};

// A statfs outstanding this long is presumed hung, so the next ask for its mount starts another.
pub const FSINFO_DEADLINE: Duration = Duration::from_secs(10);
// corner: past this many folders the remembered figures are dropped whole; the next visit reads them again.
const KNOWN_MAX: usize = 64;

// Sample input: root "/run/user/1000/gvfs/smb-share:server=n,share=x", dir root + "/photos", info Some(fuse, 7).
pub struct Done {
    pub root: PathBuf,
    pub dir: PathBuf,
    // Which statfs this is, so a hung one landing late is told apart from its replacement.
    pub seq: u64,
    pub info: Option<Info>,
    // The folder's tag probe, taken on the worker beside the statfs so a share is never asked on the loop.
    pub tagable: bool,
}

// Mount identity from mountinfo (or bare gvfs root), distinguishing different shares mounted at the same path.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct MountId {
    mount: PathBuf,
    fstype: String,
    majmin: String,
    source: String,
}

impl MountId {
    fn gvfs(mount: PathBuf) -> Self {
        Self { mount, fstype: String::new(), majmin: String::new(), source: String::new() }
    }

    fn from_entry(entry: MountEntry) -> Self {
        Self { mount: entry.mount, fstype: entry.fstype, majmin: entry.majmin, source: entry.source }
    }
}

struct Known {
    mount: MountId,
    seq: u64,
    info: Option<Info>,
}

enum ActiveSlow {
    Running { dir: PathBuf, mount: MountId, seq: u64 },
    Pending { dir: PathBuf, mount: MountId },
}

impl ActiveSlow {
    fn dir(&self) -> &Path {
        match self {
            Self::Running { dir, .. } | Self::Pending { dir, .. } => dir,
        }
    }

    fn mount(&self) -> &MountId {
        match self {
            Self::Running { mount, .. } | Self::Pending { mount, .. } => mount,
        }
    }
}

struct Inflight {
    dir: PathBuf,
    mount: MountId,
    seq: u64,
    started: Instant,
    retired: bool,
}

struct Tagged {
    dir: PathBuf,
    // None for synchronous local probes, Some(mount) for slow-mount worker results.
    mount: Option<MountId>,
    supported: bool,
}

// The test seam: production reads statfs once for figures and magic, a test sleeps or counts instead.
type Reader = Arc<dyn Fn(PathBuf) -> (Option<Info>, Option<i64>) + Send + Sync>;

pub struct FsInfo {
    events: Sender<Event>,
    reader: Reader,
    // Figures per folder keyed by answering MountId and seq, so a replaced or older mount never leaks cached facts.
    known: HashMap<PathBuf, Known>,
    // One statfs per mount point at a time, holding its owner directory, mount, seq, start time, and retirement flag.
    inflight: HashMap<PathBuf, Inflight>,
    // Mount points with a queued follow-up probe to start once the current occupying worker drains.
    waiting: HashMap<PathBuf, (PathBuf, MountId)>,
    // Active slow-mount probe (running or queued behind a draining worker) for the current answer/listing.
    active_slow: Option<ActiveSlow>,
    // The number of the last statfs started; the next one takes one more.
    seq: u64,
    // Set by the first fsinfo ask; the TUI never asks, so its listings start no statfs, as in 0.3.5.
    asked: bool,
    // The newest listing's first plain file: statfs of a folder on an SMB share lists the whole folder again, of a file opens that file.
    probe: Option<PathBuf>,
    // The folder and mount the tag probe last answered for, so repeated local asks skip xattr calls without leaking across mounts.
    tagged: Option<Tagged>,
}

impl FsInfo {
    pub fn new(events: Sender<Event>) -> Self {
        Self::with_reader(events, Arc::new(|path: PathBuf| super::fsinfo::read_with_magic(&path)))
    }

    pub fn with_reader(events: Sender<Event>, reader: Reader) -> Self {
        FsInfo {
            events,
            reader,
            known: HashMap::new(),
            inflight: HashMap::new(),
            waiting: HashMap::new(),
            active_slow: None,
            seq: 0,
            asked: false,
            probe: None,
            tagged: None,
        }
    }

    // After a share's rows are out, so the statfs never competes with its gio listing; a kernel mount waits for fsinfo.
    pub fn list_arrived(&mut self, path: &Path, listing: &super::listing::Listing) {
        self.probe = listing.first_plain_file().map(|name| path.join(name));
        if !self.asked {
            return;
        }
        if let Some(root) = gvfs_root(path) {
            self.refresh(MountId::gvfs(root), path.to_path_buf());
        }
    }

    // Never blocked on a slow mount: class, last known figures and, for a local dir, the system flag now; fresh figures later.
    pub fn answer(&mut self, path: &Path) -> (Option<Info>, &'static str, bool) {
        let body = if gvfs_root(path).is_some() { String::new() } else { flea::mount_table::read().unwrap_or_default() };
        self.answer_in(path, &body)
    }

    // The test seam: body is one /proc/self/mountinfo read, ignored for a gvfs path.
    fn answer_in(&mut self, path: &Path, body: &str) -> (Option<Info>, &'static str, bool) {
        self.asked = true;
        if let Some(root) = gvfs_root(path) {
            return self.slow_answer(MountId::gvfs(root), path, slow_class(path));
        }
        // The raw path's own mount first, so a kernel share whose server died is decided with no syscall on the loop.
        let raw_mount = match super::mountinfo::mount_entry_raw(&crate::backend::opsreq::destdir::spelled(path), body) {
            Some(entry) if fstype_is_network(&entry.fstype) => {
                return self.slow_answer(MountId::from_entry(entry), path, "network");
            }
            entry => entry.map(|e| e.mount),
        };
        let owned = resolved_in(path, body);
        if let Some(root) = gvfs_root(&owned) {
            return self.slow_answer(MountId::gvfs(root), path, slow_class(&owned));
        }
        match mount_entry_in(&owned, body) {
            Some(entry) if fstype_is_network(&entry.fstype) => self.slow_answer(MountId::from_entry(entry), path, "network"),
            entry => {
                self.active_slow = None;
                self.known.remove(path);
                self.retire_conflicting(
                    path,
                    &owned,
                    None,
                    raw_mount.as_deref(),
                    entry.as_ref().map(|e| e.mount.as_path()),
                );
                if self.tagged.as_ref().is_some_and(|t| t.dir == path && t.mount.is_some()) {
                    self.tagged = None;
                }
                let (info, magic) = (self.reader)(path.to_path_buf());
                // By the owning mount's number in the mount table, so a symlink, a bind mount or a btrfs subvolume names its real volume.
                (info, classify_entry_with_magic(&owned, entry.as_ref(), magic), entry.as_ref().is_some_and(|e| on_system_volume(e, body)))
            }
        }
    }

    fn retire_conflicting(
        &mut self,
        dir: &Path,
        resolved: &Path,
        current_mount: Option<&MountId>,
        raw_local_mount: Option<&Path>,
        resolved_local_mount: Option<&Path>,
    ) {
        if self.inflight.is_empty() {
            return;
        }
        for slot in self.inflight.values_mut() {
            if slot.retired {
                continue;
            }
            let covered = |p: &Path, m: Option<&Path>| {
                p.starts_with(&slot.mount.mount) && m.is_some_and(|m| slot.mount.mount.starts_with(m))
            };
            let conflict = match current_mount {
                None => slot.dir == dir || covered(dir, raw_local_mount) || covered(resolved, resolved_local_mount),
                Some(mount) => {
                    (slot.mount.mount == mount.mount && slot.mount != *mount)
                        || (slot.dir == dir && slot.mount != *mount)
                }
            };
            if conflict {
                slot.retired = true;
            }
        }
    }

    fn slow_answer(&mut self, mount: MountId, path: &Path, class: &'static str) -> (Option<Info>, &'static str, bool) {
        self.retire_conflicting(path, path, Some(&mount), None, None);
        let figures = match self.known.get(path) {
            Some(cached) if cached.mount == mount => cached.info.clone(),
            Some(_) => {
                self.known.remove(path);
                None
            }
            None => None,
        };
        if self.tagged.as_ref().is_some_and(|t| t.dir == path && t.mount.as_ref() != Some(&mount)) {
            self.tagged = None;
        }
        self.refresh(mount, path.to_path_buf());
        (figures, class, false)
    }

    fn refresh(&mut self, mount: MountId, dir: PathBuf) {
        let root = mount.mount.clone();
        if let Some(slot) = self.inflight.get(&root)
            && slot.started.elapsed() < FSINFO_DEADLINE
        {
            if !slot.retired && slot.mount == mount && slot.dir == dir {
                self.waiting.remove(&root);
                self.active_slow = Some(ActiveSlow::Running { dir, mount, seq: slot.seq });
            } else {
                self.waiting.insert(root, (dir.clone(), mount.clone()));
                self.active_slow = Some(ActiveSlow::Pending { dir, mount });
            }
            return;
        }
        self.waiting.remove(&root);
        self.seq += 1;
        let (events, reader, key, seq) = (self.events.clone(), Arc::clone(&self.reader), root.clone(), self.seq);
        // Only a share's own file stands in for its folder; a file gone since the listing falls back to the folder.
        let probe = self.probe.clone().filter(|file| gvfs_root(&dir).is_some() && file.parent() == Some(dir.as_path()));
        let target = dir.clone();
        let worker = std::thread::Builder::new().name("flea-fsinfo".into()).spawn(move || {
            let info = probe.and_then(|file| reader(file).0).or_else(|| reader(dir.clone()).0);
            let tagable = super::tags::dir_supports(&dir);
            let _ = events.send(Event::FsInfo(Done { root: key, dir, seq, info, tagable }));
        });
        // corner: a spawn that fails records nothing, so the next ask tries again and answers unknown meanwhile.
        if worker.is_ok() {
            self.inflight.insert(
                root,
                Inflight { dir: target.clone(), mount: mount.clone(), seq, started: Instant::now(), retired: false },
            );
            self.active_slow = Some(ActiveSlow::Running { dir: target, mount, seq });
        } else {
            self.active_slow = None;
        }
    }

    fn dispatch_waiting(&mut self, done: &Done, slot: &Inflight, next_dir: PathBuf, next_mount: MountId, base: &Path) {
        let should_spawn = matches!(
            self.active_slow.as_ref(),
            Some(ActiveSlow::Pending { dir, mount })
                if *mount == next_mount
                    && (dir == base || base.starts_with(&next_mount.mount))
                    && (slot.retired || next_dir != done.dir || next_mount != slot.mount || base != done.dir)
        );
        if should_spawn {
            let target = if next_dir == base || !base.starts_with(&next_mount.mount) {
                next_dir
            } else {
                base.to_path_buf()
            };
            self.refresh(next_mount, target);
        }
    }

    fn is_active_slow(&self, done: &Done, mount: &MountId) -> bool {
        matches!(
            self.active_slow.as_ref(),
            Some(ActiveSlow::Running { dir, mount: active, seq })
                if *dir == done.dir && active == mount && *seq == done.seq
        )
    }

    // The figures to print, only for the folder on screen and only when they moved since its last answer.
    pub fn finish(&mut self, done: Done, base: &Path) -> Option<Option<Info>> {
        let (done_mount, was_retired) = if done.seq == 0 {
            (MountId::gvfs(done.root.clone()), false)
        } else {
            // Only the worker currently owning the mount slot may drain it, dispatch a follow-up, or populate caches.
            if !self.inflight.get(&done.root).is_some_and(|slot| slot.seq == done.seq) {
                return None;
            }
            let slot = self.inflight.remove(&done.root)?;
            if let Some((next_dir, next_mount)) = self.waiting.remove(&done.root) {
                self.dispatch_waiting(&done, &slot, next_dir, next_mount, base);
            }
            (slot.mount, slot.retired)
        };
        // Reject retired or older results before cache insertion, both on screen and off screen.
        if was_retired || self.known.get(&done.dir).is_some_and(|cached| done.seq < cached.seq) {
            return None;
        }
        // Discard obsolete slow-mount completions once a newer local or different-mount answer superseded this probe.
        if done.dir == base && !self.is_active_slow(&done, &done_mount) {
            return None;
        }
        // A share's tag answer that differs from the one shown is news too, so the line goes out again.
        let moved = self
            .known
            .get(&done.dir)
            .is_none_or(|cached| cached.mount != done_mount || cached.info != done.info)
            || (done.dir == base && done.tagable != self.slow_tagable_shown(base));
        if done.dir == base {
            self.tagged = Some(Tagged {
                dir: done.dir.clone(),
                mount: Some(done_mount.clone()),
                supported: done.tagable,
            });
        }
        if self.known.len() >= KNOWN_MAX && !self.known.contains_key(&done.dir) {
            self.known.clear();
        }
        self.known.insert(done.dir.clone(), Known { mount: done_mount, seq: done.seq, info: done.info.clone() });
        if moved && done.dir == base {
            return Some(done.info);
        }
        None
    }
}

impl FsInfo {
    // Once per folder: a local one is probed here, a share answers its worker's probe or true until it lands.
    pub fn tagable(&mut self, base: &Path, class: &str) -> bool {
        if matches!(class, "network" | "phone") {
            return self.slow_tagable_shown(base);
        }
        if let Some(t) = self.tagged.as_ref()
            && t.dir == base
            && t.mount.is_none()
        {
            return t.supported;
        }
        let supported = super::tags::dir_supports(base);
        self.tagged = Some(Tagged { dir: base.to_path_buf(), mount: None, supported });
        supported
    }

    fn slow_tagable_shown(&self, base: &Path) -> bool {
        let expected = self.active_slow.as_ref().filter(|active| active.dir() == base).map(ActiveSlow::mount);
        !self.tagged.as_ref().is_some_and(|t| {
            t.dir == base
                && !t.supported
                && t.mount.is_some()
                && expected.is_none_or(|mount| t.mount.as_ref() == Some(mount))
        })
    }

    // The answer last shown for this folder, true when none is known, as a transient probe error answers.
    pub fn tagable_shown(&self, base: &Path) -> bool {
        !self.tagged.as_ref().is_some_and(|t| t.dir == base && !t.supported)
    }
}

// A slow mount is a gvfs share or phone by its path, else a kernel network mount; answer passes a resolved path.
pub fn slow_class(path: &Path) -> &'static str {
    gvfs_class(path).unwrap_or("network")
}

#[cfg(test)]
#[path = "fsinforeq_tests.rs"]
mod tests;
