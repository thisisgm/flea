// The repository's own metadata, watched so a commit, checkout, stage or stash from elsewhere refreshes the marks; see docs/protocol.md "gitchanged".
use crate::backend::events::{Event, Sender};
use crate::backend::inotifyburst::each_named;
use crate::backend::iomount;
use crate::backend::peekpump::{read_burst, wait, Pump, Wake, POLL_FOREVER};
use crate::backend::watch::{
    BUF, IN_CREATE, IN_DELETE, IN_IGNORED, IN_MOVED_TO, IN_ONLYDIR, IN_Q_OVERFLOW,
};
use crate::backend::{mountinfo, netfs, wake};
use std::ffi::{c_int, CString};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

// Git replaces metadata by rename and may create a ref directory on an unborn branch's first commit.
const MASK: u32 = IN_MOVED_TO | IN_CREATE | IN_DELETE | IN_ONLYDIR;
// The kernel sets this bit in an event for a directory entry.
const IN_ISDIR: u32 = 0x4000_0000;
// One Git command touches several of these files within a few milliseconds; the line waits for the burst to settle.
const QUIET: Duration = Duration::from_millis(150);
// A repository written without pause still refreshes, once per cap.
const CAP: Duration = Duration::from_secs(1);
// Never two lines closer than this, so a busy Git loop costs at most one status a second.
const GAP: Duration = Duration::from_secs(1);

unsafe extern "C" {
    fn inotify_add_watch(fd: c_int, path: *const std::ffi::c_char, mask: u32) -> c_int;
    fn inotify_rm_watch(fd: c_int, wd: c_int) -> c_int;
}

// What the pump thread reads: the descriptors that count and the directory a line names.
#[derive(Default)]
struct Shared {
    wds: Vec<c_int>,
    path: String,
    overflowed: bool,
    // Counts every burst that touched the metadata, so a snapshot knows whether one came after it.
    changes: u64,
}

// Off until the first repository, and inert with no sender, so the protocol tests answer without a thread.
#[derive(Default)]
pub struct RepoWatch {
    replies: Option<Sender<Event>>,
    pump: Option<Pump>,
    dirs: Vec<PathBuf>,
    shared: Arc<Mutex<Shared>>,
    read_at: u64,
}

impl RepoWatch {
    pub fn new(replies: Sender<Event>) -> Self {
        Self {
            replies: Some(replies),
            ..Self::default()
        }
    }

    // The changes counted so far, all of which a status that starts now sees.
    pub fn changes(&self) -> u64 {
        self.shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .changes
    }

    // A status that began at this count was read whole.
    pub fn mark_read(&mut self, at: u64) {
        self.read_at = at;
    }

    // Whether these are the watched directories and none of them changed since the last status began.
    pub fn is_unchanged(&self, dirs: &[PathBuf]) -> bool {
        let mounts = iomount::mount_body();
        // Another kernel's writes raise no event here, so a quiet watch on such a mount proves nothing.
        let blind = |dir: &PathBuf| {
            mountinfo::mount_type_in(dir, &mounts).is_none_or(|kind| netfs::inotify_blind(&kind))
        };
        if dirs.is_empty() || dirs != self.dirs || dirs.iter().any(blind) {
            return false;
        }
        let shared = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        // An event the pump has not read yet is a change too; checking under shared's lock pairs it with shared.changes.
        let unread = |pump: &Pump| wake::wait(&mut [wake::watch(pump.fd)], 0);
        if self.pump.as_ref().is_none_or(unread) {
            return false;
        }
        shared.wds.len() == dirs.len() && !shared.overflowed && shared.changes == self.read_at
    }

    // Outside a repository nothing is watched; the same repository keeps its descriptors and only renames its line.
    pub fn follow(&mut self, mut dirs: Vec<PathBuf>, path: &str) {
        if !dirs.is_empty() {
            let mounts = iomount::mount_body();
            // Inotify cannot see remote writes, and adding a watch on a stalled mount can block.
            dirs.retain(|dir| !iomount::is_remote(dir, &mounts));
        }
        let mut shared = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        shared.path = if dirs.is_empty() {
            String::new()
        } else {
            path.to_string()
        };
        if !shared.overflowed && dirs == self.dirs && shared.wds.len() == dirs.len() {
            return;
        }
        shared.overflowed = false;
        if dirs.is_empty() {
            shared.wds.clear();
            drop(shared);
            self.dirs.clear();
            self.pump = None;
            return;
        }
        if self.pump.is_none() {
            let Some(replies) = self.replies.clone() else {
                return;
            };
            let state = Arc::clone(&self.shared);
            self.pump = Some(Pump::start(move |fd, stop| {
                pump(fd, stop, &state, &replies)
            }));
        }
        let fd = self.pump.as_ref().map_or(-1, |pump| pump.fd);
        let wds = if fd < 0 {
            Vec::new()
        } else {
            add_all(fd, &dirs)
        };
        // A retained directory keeps its descriptor, including HEAD while the branch watch changes.
        for wd in std::mem::replace(&mut shared.wds, wds) {
            if !shared.wds.contains(&wd) {
                unsafe { inotify_rm_watch(fd, wd) };
            }
        }
        let armed = !shared.wds.is_empty();
        drop(shared);
        // With no descriptors, drop the pump and retry on the next status.
        if !armed {
            self.pump = None;
            self.dirs.clear();
            return;
        }
        self.dirs = dirs;
    }

    #[cfg(test)]
    pub fn watched(&self) -> &[PathBuf] {
        if self
            .shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .wds
            .is_empty()
        {
            &[]
        } else {
            &self.dirs
        }
    }
}

fn add_all(fd: c_int, dirs: &[PathBuf]) -> Vec<c_int> {
    dirs.iter()
        .filter_map(|dir| CString::new(dir.as_os_str().as_bytes()).ok())
        .map(|name| unsafe { inotify_add_watch(fd, name.as_ptr(), MASK) })
        .filter(|wd| *wd >= 0)
        .collect()
}

// Sample input: wd 3 IN_MOVED_TO "index" counts; "index.lock" or a descriptor no longer held does not.
fn record_changes(burst: &[u8], shared: &mut Shared) -> bool {
    let mut seen = false;
    each_named(burst, |wd, mask, name| {
        let created_dir = mask & (IN_CREATE | IN_ISDIR) == (IN_CREATE | IN_ISDIR);
        let named =
            (created_dir || mask & (IN_MOVED_TO | IN_DELETE) != 0) && !name.ends_with(b".lock");
        let dropped = mask & IN_IGNORED != 0;
        // An overflow may have lost IN_IGNORED as well as changes, so the next status re-arms every directory.
        let overflowed = mask & IN_Q_OVERFLOW != 0;
        shared.overflowed |= overflowed;
        seen |= overflowed || shared.wds.contains(&wd) && (named || dropped);
        if dropped {
            shared.wds.retain(|held| *held != wd);
        }
    });
    shared.changes += u64::from(seen);
    seen
}

// When the gathered burst is answered: once quiet or at the cap, and never inside the gap after the last line.
fn due(first: Instant, latest: Instant, last: Option<Instant>) -> Instant {
    let settled = (latest + QUIET).min(first + CAP);
    last.map_or(settled, |last| settled.max(last + GAP))
}

fn changed_line(path: &str) -> String {
    format!("{{\"t\":\"gitchanged\",\"path\":{}}}", super::quote(path))
}

// Read queued events and bump shared.changes under one lock, so is_unchanged never sees a drained fd with the old count.
fn drain_and_record(fd: c_int, buf: &mut [u8], shared: &Mutex<Shared>) -> Option<bool> {
    let mut shared = shared.lock().unwrap_or_else(PoisonError::into_inner);
    if !wake::wait(&mut [wake::watch(fd)], 0) {
        return Some(false);
    }
    let n = read_burst(fd, buf)?;
    Some(n > 0 && record_changes(&buf[..n], &mut shared))
}

// One settled burst is one line; a descriptor that ends still answers the change it already saw.
fn pump(fd: c_int, stop: c_int, shared: &Mutex<Shared>, tx: &Sender<Event>) {
    let mut buf = [0u8; BUF];
    let mut last = None;
    while wait(fd, stop, POLL_FOREVER) == Wake::Ready {
        match drain_and_record(fd, &mut buf, shared) {
            Some(true) => {}
            Some(false) => continue,
            None => return,
        }
        let first = Instant::now();
        let mut latest = first;
        let mut ended = false;
        while !ended {
            let left = due(first, latest, last).saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            match wait(
                fd,
                stop,
                left.as_millis().clamp(1, CAP.as_millis()) as c_int,
            ) {
                Wake::Stop => return,
                Wake::Timeout => break,
                Wake::Ready => match drain_and_record(fd, &mut buf, shared) {
                    Some(true) => latest = Instant::now(),
                    Some(false) => {}
                    None => ended = true,
                },
            }
        }
        let path = shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .path
            .clone();
        if !path.is_empty() && tx.send(Event::Git(changed_line(&path))).is_err() {
            return;
        }
        if ended {
            return;
        }
        last = Some(Instant::now());
    }
}

#[cfg(test)]
#[path = "gitwatch_tests.rs"]
mod tests;
