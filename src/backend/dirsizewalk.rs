use super::stat::{self, open_same, Entry, Identity};
use super::{Arm, DevLookup, PinFolder, Progress, Stop, Tally};
use foldhash::{HashMap, HashMapExt};
use std::ffi::{CStr, OsStr};
use std::fs::File;
use std::ops::Range;
use std::os::{fd::AsRawFd, unix::ffi::OsStrExt};
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

#[path = "dirsizeentries.rs"]
mod entries;
pub(in crate::backend) use entries::{for_each_entry, for_each_held};
#[path = "dirsizeparallel.rs"]
mod parallel;

// Linked files one walk accounts for, about 4 MiB of map at most; one past it and the tree is never kept. Tests take 4 to reach it.
pub(super) const LINKED_CAP: usize = if cfg!(test) { 4 } else { 65_536 };

struct Folder {
    name: Range<usize>,
    identity: Identity,
    size: u64,
}

#[derive(Default)]
struct Folders {
    entries: Vec<Folder>,
    names: Vec<u8>,
}

impl Folders {
    fn push(&mut self, name: &CStr, identity: Identity, size: u64) {
        let start = self.names.len();
        self.names.extend_from_slice(name.to_bytes_with_nul());
        self.entries.push(Folder {
            name: start..self.names.len(),
            identity,
            size,
        });
    }
}

struct Level {
    pending: std::vec::IntoIter<Folder>,
    names: Vec<u8>,
    identity: Identity,
    entered: Option<Folder>,
}

fn folder_name<'a>(names: &'a [u8], folder: &Folder) -> &'a CStr {
    CStr::from_bytes_with_nul(&names[folder.name.clone()]).expect("names come from getdents64")
}

#[derive(Default)]
struct Links {
    // For each linked regular file: its st_nlink and the number of names seen.
    names: HashMap<Identity, (u64, u64)>,
    unaccounted: bool,
}

impl Links {
    fn saw_link(&mut self, meta: &Entry) {
        if self.unaccounted {
            return;
        }
        let key = meta.identity();
        if self.names.len() >= LINKED_CAP && !self.names.contains_key(&key) {
            self.unaccounted = true;
            self.names = HashMap::new();
            return;
        }
        let (nlink, seen) = self.names.entry(key).or_insert((meta.nlink, 0));
        *seen += 1;
        if *nlink != meta.nlink {
            self.unaccounted = true;
        }
    }

    // A name past the walk's own count (a bind mount seen twice) or one short of st_nlink both leave a name the watches may miss.
    fn linked_outside(&self) -> bool {
        self.unaccounted || self.names.values().any(|&(nlink, seen)| seen != nlink)
    }
}
struct Walk<'a, 'links> {
    tally: Tally,
    stop: Stop<'a>,
    start_dev: Option<u64>,
    start_mount: Option<u64>,
    dev_of: DevLookup<'a>,
    progress: Option<Progress<'a>>,
    arm: Arm<'a>,
    pin: PinFolder<'a>,
    sync: bool,
    reported: Instant,
    links: &'links Mutex<Links>,
}

impl Walk<'_, '_> {
    fn count(&mut self, size: u64) {
        self.tally.bytes += size;
        self.tally.items += 1;
    }

    fn report(&mut self) {
        if let Some(p) = self.progress.as_mut()
            && self.reported.elapsed() >= p.every
        {
            (p.report)(&self.tally);
            self.reported = Instant::now();
        }
    }
}

#[cfg(test)]
pub(crate) fn walk_core<'a>(
    path: &Path,
    stop: &'a dyn Fn() -> bool,
    dev_of: DevLookup<'a>,
    progress: Option<Progress<'a>>,
) -> Tally {
    walk_core_expected(path, None, stop, dev_of, progress)
}

pub(crate) fn walk_core_expected<'a>(
    path: &Path,
    expected_dev_ino: Option<(u64, u64)>,
    stop: &'a dyn Fn() -> bool,
    dev_of: DevLookup<'a>,
    progress: Option<Progress<'a>>,
) -> Tally {
    walk_from(
        path,
        Options {
            stop: Stop::Local(stop),
            dev_of,
            progress,
            arm: None,
            pin: None,
            sync: true,
            expected_dev_ino,
        },
        stat::probe(path, true),
    )
}

pub(in crate::backend) trait Pin: Sync {
    fn recording(&self) -> bool;
    fn enter(&self, dir: &File, identity: Identity);
    fn leave(
        &self,
        identity: Identity,
        self_bytes: u64,
        files_bytes: u64,
        children: &[(&CStr, u64)],
    );
    fn saw_link(&self);
}

pub(super) struct Options<'a> {
    pub stop: Stop<'a>,
    pub dev_of: DevLookup<'a>,
    pub progress: Option<Progress<'a>>,
    pub arm: Arm<'a>,
    pub pin: PinFolder<'a>,
    pub sync: bool,
    pub expected_dev_ino: Option<(u64, u64)>,
}

pub(super) fn walk_from(path: &Path, options: Options<'_>, start: Option<Entry>) -> Tally {
    let Options {
        stop,
        dev_of,
        progress,
        arm,
        pin,
        sync,
        expected_dev_ino,
    } = options;
    if let Some((exp_dev, exp_ino)) = expected_dev_ino
        && !start
            .as_ref()
            .is_some_and(|m| m.dev == exp_dev && m.ino == exp_ino && m.is_dir())
    {
        return Tally {
            bytes: 0,
            items: 0,
            partial: true,
            linked: false,
        };
    }
    let start_dev = start.as_ref().map(|m| m.dev);
    let start_mount = start.as_ref().and_then(|m| m.mount);
    let expected = start.as_ref().map(Entry::identity);
    let tally = match start {
        Some(meta) => Tally {
            bytes: meta.size,
            items: 0,
            partial: false,
            linked: false,
        },
        None => Tally {
            bytes: 0,
            items: 0,
            partial: true,
            linked: false,
        },
    };
    let links = Mutex::new(Links::default());
    let mut walk = Walk {
        tally,
        stop,
        start_dev,
        start_mount,
        dev_of,
        progress,
        arm,
        pin,
        sync,
        reported: Instant::now(),
        links: &links,
    };
    let root_bytes = start.as_ref().map_or(0, |meta| meta.size);
    if let Some((dir, identity)) = expected.and_then(|id| Some((open_same(path, id)?, id))) {
        if walk_into(dir, identity, root_bytes, path, &mut walk, true).is_none() {
            walk.tally.partial = true;
        }
    } else {
        walk.tally.partial = true;
    }
    if stat::at(path).as_ref().map(Entry::identity) != expected {
        walk.tally.partial = true;
    }
    walk.tally.linked = links
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .linked_outside();
    walk.tally
}

pub(super) fn same_device(start: Option<u64>, child: u64) -> bool {
    match start {
        Some(device) => device == child,
        None => true,
    }
}

// One held descriptor at any depth, returning through each checked parent, with the folders left to visit on the heap.
fn walk_into(
    mut dir: File,
    mut identity: Identity,
    mut self_bytes: u64,
    path: &Path,
    walk: &mut Walk<'_, '_>,
    parallel: bool,
) -> Option<File> {
    let needs_path = walk.arm.is_some()
        || walk.dev_of.is_some()
        || walk.progress.as_ref().is_some_and(|p| p.entering.is_some());
    let mut path_buf = needs_path.then(|| path.to_path_buf());
    let mut buf = [0; 32 * 1024];
    // Per open folder: the folders left to visit in it, its identity, and the folder it was entered through.
    let mut open: Vec<Level> = Vec::new();
    let mut entered = None;
    loop {
        let mut folders = Folders::default();
        let path = path_buf.as_deref().unwrap_or(path);
        entries::list_into(&dir, identity, self_bytes, path, walk, &mut folders, &mut buf);
        if parallel && parallel::walk_folders(&dir, &folders, walk) {
            folders.entries.clear();
        }
        open.push(Level {
            pending: folders.entries.into_iter(),
            names: folders.names,
            identity,
            entered: entered.take(),
        });
        loop {
            let level = open.last_mut()?;
            let next = match level.pending.next() {
                Some(_) if walk.stop.requested() => {
                    walk.tally.partial = true;
                    None
                }
                next => next,
            };
            if let Some(folder) = next {
                let name = folder_name(&level.names, &folder);
                let Some(child) = stat::open_same_at(dir.as_raw_fd(), name, folder.identity) else {
                    walk.tally.partial = true;
                    continue;
                };
                dir = child;
                identity = folder.identity;
                self_bytes = folder.size;
                if let Some(path) = &mut path_buf {
                    path.push(OsStr::from_bytes(name.to_bytes()));
                }
                entered = Some(folder);
                break;
            }
            let Some(folder) = open.pop()?.entered else {
                return Some(dir);
            };
            let parent_level = open.last()?;
            let parent = stat::open_same_at(dir.as_raw_fd(), c"..", parent_level.identity);
            let Some(parent) = parent else {
                walk.tally.partial = true;
                return None;
            };
            dir = parent;
            if let Some(path) = &mut path_buf {
                path.pop();
            }
            let name = folder_name(&parent_level.names, &folder);
            if stat::child(&dir, name, false).as_ref().map(Entry::identity) != Some(folder.identity)
            {
                walk.tally.partial = true;
            }
        }
    }
}

#[cfg(test)]
#[path = "dirsize_open_tests.rs"]
mod open_tests;
