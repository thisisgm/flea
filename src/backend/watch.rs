// The listed directory, watched so an outside change reaches the client; see docs/protocol.md.
use crate::backend::events::{Event, Sender};
use crate::backend::inotifyburst::each_named;
use crate::json::escape;
use flea::bytename::ExactText as _;
use std::collections::{hash_map::Entry, HashMap};
use std::ffi::{c_int, CString};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

#[path = "watch_loop.rs"]
pub(super) mod watch_loop;
pub(crate) use watch_loop::WatchLease;

// Exactly the events that change what a listing draws; a file still being written is not one.
pub(crate) const IN_ATTRIB: u32 = 0x0000_0004;
pub(crate) const IN_CLOSE_WRITE: u32 = 0x0000_0008;
pub(crate) const IN_MOVED_FROM: u32 = 0x0000_0040;
pub(crate) const IN_MOVED_TO: u32 = 0x0000_0080;
pub(crate) const IN_CREATE: u32 = 0x0000_0100;
pub(crate) const IN_DELETE: u32 = 0x0000_0200;
// Not IN_DELETE_SELF: the watch's own removal is reported whatever the mask holds, measured.
pub(crate) const IN_MOVE_SELF: u32 = 0x0000_0800;
pub(crate) const IN_DELETE_SELF: u32 = 0x0000_0400;
// The mount went away: the pane leaves the volume instead of re-listing a vanished path.
pub(crate) const IN_UNMOUNT: u32 = 0x0000_2000;
// IN_IGNORED reports the folder going. IN_Q_OVERFLOW has no descriptor and reports lost coverage.
pub(crate) const IN_Q_OVERFLOW: u32 = 0x0000_4000;
pub(crate) const IN_MODIFY: u32 = 0x0000_0002;
pub(crate) const IN_IGNORED: u32 = 0x0000_8000;
const MASK: u32 =
    IN_ATTRIB | IN_CLOSE_WRITE | IN_MOVED_FROM | IN_MOVED_TO | IN_CREATE | IN_DELETE | IN_MOVE_SELF;

// IN_CLOEXEC is O_CLOEXEC, so no thumbnailer child inherits this descriptor.
pub(crate) const IN_CLOEXEC: c_int = 0x0008_0000;
pub(crate) const IN_NONBLOCK: c_int = 0x0000_0800;
pub(crate) const IN_DONT_FOLLOW: u32 = 0x0200_0000;
pub(crate) const IN_ONLYDIR: u32 = 0x0100_0000;
// One burst says one thing to a client that re-reads it all, so a thousand writes cost one line.
pub(crate) const COALESCE: Duration = Duration::from_millis(100);
// A batch size and not a limit: the kernel's own drop is at max_queued_events, which this misses.
pub(crate) const BUF: usize = 8192;

// The open directory, its expanded children and the one a scan is reading; a negative descriptor is nothing watched.
pub struct Watch {
    outline: Vec<i32>,
    pub(super) hidden: bool,
    pub(super) departed: bool,
    change_pending: bool,
    pump: OnceLock<Arc<watch_loop::WatchPump>>,
    events: Sender<Event>,
    wd: c_int,
    incoming: c_int,
    mount: std::path::PathBuf,
    incoming_mount: std::path::PathBuf,
    // The listed folder and every folder above it, so a delete or move anywhere on its path moves the pane.
    pub(crate) ancestry: ancestry::Ancestry,
}

#[path = "ancestry.rs"]
pub mod ancestry;

// Sample mountinfo: "30 1 8:17 / /media/stick rw - vfat /dev/sdb1 rw" keys "/media/stick".
pub(crate) fn live_mount_of(path: &Path) -> std::path::PathBuf {
    let table =
        super::iomount::mount_table().unwrap_or_else(|_| super::mountinfo::MountTable::empty());
    super::iomount::mount_key_plain_in(path, &table)
}

impl Watch {
    // A box with no inotify still gets a file manager, as live as 0.1.4's was, and is told once.
    pub fn start(tx: Sender<Event>) -> Watch {
        let ancestry = ancestry::Ancestry::new(tx.clone());
        Watch {
            outline: Vec::new(),
            hidden: false,
            departed: false,
            change_pending: false,
            pump: OnceLock::new(),
            events: tx,
            wd: -1,
            incoming: -1,
            mount: std::path::PathBuf::new(),
            incoming_mount: std::path::PathBuf::new(),
            ancestry,
        }
    }

    // Armed beside the current watch once a pending one goes, so a scan that fails costs the open folder nothing.
    #[cfg(test)]
    pub fn begin(&mut self, path: &Path) {
        self.abandon();
        self.set_incoming(Self::add_raw(self.raw_fd(), path), live_mount_of(path));
    }

    // The folder and its expanded children land together, so going up or in keeps a descriptor the new listing reuses.
    pub fn commit(&mut self, outline: Vec<i32>) {
        self.departed = false;
        self.change_pending = false;
        let retired: Vec<c_int> = std::iter::once(self.wd)
            .chain(std::mem::replace(&mut self.outline, outline))
            .collect();
        self.wd = self.incoming;
        self.incoming = -1;
        if !self.incoming_mount.as_os_str().is_empty() {
            self.mount = std::mem::take(&mut self.incoming_mount);
        }
        retired.into_iter().for_each(|wd| self.retire(wd));
    }

    // The scan failed, so the listing did not move and neither does its watch, aliased or not.
    pub fn abandon(&mut self) {
        self.retire(self.incoming);
        self.incoming = -1;
        self.incoming_mount = std::path::PathBuf::new();
    }

    // A failed scan armed its watch on the worker, so the loop removes that descriptor too; an aliased re-list stays.
    pub fn abandon_wd(&mut self, wd: c_int) {
        self.retire(wd);
        self.abandon();
    }

    // Nothing lands after a stop, so every descriptor goes, the aliased ones included.
    pub fn stop(&mut self) {
        self.abandon();
        self.commit(Vec::new());
        self.mount = std::path::PathBuf::new();
        self.ancestry.forget();
    }

    // Sample input: open "/media/stick/photos" with mount "/media/stick" starts "/media".
    pub fn unmount_start(&self, open: &Path) -> std::path::PathBuf {
        if !self.mount.as_os_str().is_empty()
            && open.starts_with(&self.mount)
            && let Some(p) = self.mount.parent()
        {
            return p.to_path_buf();
        }
        open.parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| std::path::PathBuf::from("/"))
    }

    pub(super) fn incoming_mount_parent(&self, root: &Path) -> std::path::PathBuf {
        self.incoming_mount.parent().or_else(|| root.parent())
            .unwrap_or(Path::new("/")).to_path_buf()
    }

    // Keeps the inotify descriptor alive while off-loop or detached scan workers hold the lease.
    pub(crate) fn lease(&self) -> WatchLease {
        WatchLease::from_pump(Arc::clone(
            self.pump
                .get_or_init(|| Arc::new(watch_loop::WatchPump::start(self.events.clone()))),
        ))
    }

    // The listing worker adds the watch, so a dead mount never blocks the loop.
    #[cfg(test)]
    pub(crate) fn raw_fd(&self) -> c_int {
        self.pump
            .get_or_init(|| Arc::new(watch_loop::WatchPump::start(self.events.clone())))
            .raw_fd()
    }

    // The worker's descriptor becomes the incoming watch the commit takes over; the one it replaces goes only if unused.
    pub(crate) fn set_incoming(&mut self, wd: c_int, mount: std::path::PathBuf) {
        if self.incoming != wd {
            self.retire(self.incoming);
        }
        self.incoming = wd;
        self.incoming_mount = mount;
    }

    // One inotify_add_watch on a worker, never on the loop, keyed by mount outside.
    pub(crate) fn add_raw(fd: c_int, path: &Path) -> c_int {
        if fd < 0 {
            return -1;
        }
        match CString::new(path.as_os_str().as_encoded_bytes()) {
            Ok(c) => {
                // SAFETY: fd is a caller-owned inotify descriptor and c is NUL-terminated.
                unsafe { libc::inotify_add_watch(fd, c.as_ptr(), MASK) }
            }
            Err(_) => -1,
        }
    }

    // inotify answers one descriptor per directory however often it is added, so a descriptor still in use stays.
    fn retire(&self, wd: c_int) {
        if !self.is_current(wd) {
            self.drop_one(wd);
        }
    }

    fn drop_one(&self, wd: c_int) {
        if let Some(fd) = self
            .pump
            .get()
            .map(|pump| pump.raw_fd())
            .filter(|&fd| fd >= 0 && wd >= 0)
        {
            // SAFETY: fd is an open inotify descriptor owned by self.pump and wd is non-negative.
            unsafe { libc::inotify_rm_watch(fd, wd) };
        }
    }

    // A directory this box could have watched and did not; no inotify at all is said once on first use.
    pub fn refused(&self) -> bool {
        self.pump.get().is_some_and(|pump| pump.raw_fd() >= 0) && self.wd < 0
    }

    // Once the held listing is dirty, subsequent notices need only survive the next scan.
    pub(super) fn claim_change(&mut self) -> bool {
        !std::mem::replace(&mut self.change_pending, true)
    }

    pub(super) fn release_change(&mut self) {
        self.change_pending = false;
    }

    pub(super) fn has_open(&self) -> bool {
        self.wd >= 0
    }

    pub(super) fn depart(&mut self) {
        self.abandon();
        self.commit(Vec::new());
        self.departed = true;
    }

    // A removed watch's own IN_IGNORED arrives late, so only a matching descriptor is the listing's, open folder or expanded child.
    pub fn is_current(&self, wd: i32) -> bool {
        wd >= 0 && (wd == self.wd || self.outline.contains(&wd))
    }

    // Only the open folder's own descriptor moves the pane when its volume goes; a child's re-lists it.
    pub fn is_open_folder(&self, wd: i32) -> bool {
        wd >= 0 && wd == self.wd
    }
}

// Retires active watches before WatchPump drops, stopping the reader thread and closing the inotify descriptor.
impl Drop for Watch {
    fn drop(&mut self) {
        self.stop();
    }
}

// A watch answers once per burst, with departure taking precedence over row changes.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Said {
    Hidden,
    Changed,
    Vanished,
    Dropped,
    Unmounted,
}

#[derive(Default)]
pub(super) struct Burst {
    said: Vec<(i32, Said)>,
    at: HashMap<i32, usize>,
    overflow: bool,
}

pub(super) fn quiet_hidden(name: &[u8]) -> bool {
    name.starts_with(b".")
        && !matches!(
            name,
            b".hidden" | b".git" | b".gitattributes" | b".gitignore" | b".ignore" | b".rgignore"
        )
}

impl Burst {
    pub(super) fn add(&mut self, buf: &[u8]) {
        each_named(buf, |wd, mask, name| {
            if mask & IN_Q_OVERFLOW != 0 {
                self.overflow = true;
                return;
            }
            let said = if mask & IN_UNMOUNT != 0 {
                Said::Unmounted
            } else if mask & (IN_DELETE_SELF | IN_IGNORED) != 0 {
                Said::Dropped
            } else if mask & IN_MOVE_SELF != 0 {
                Said::Vanished
            } else if mask & MASK == 0 {
                return;
            } else if quiet_hidden(name) {
                Said::Hidden
            } else {
                Said::Changed
            };
            match self.at.entry(wd) {
                Entry::Occupied(at) => {
                    let held = &mut self.said[*at.get()].1;
                    *held = (*held).max(said);
                }
                Entry::Vacant(at) => {
                    at.insert(self.said.len());
                    self.said.push((wd, said));
                }
            }
        });
    }

    pub(super) fn send(self, tx: &Sender<Event>, peek: bool) -> bool {
        if peek && self.overflow {
            return tx.send(Event::PeekOverflow(self.said)).is_ok();
        }
        for (wd, said) in self.said {
            let event = match (peek, said) {
                (false, Said::Hidden) => Event::HiddenChanged(wd),
                (false, Said::Changed) => Event::Changed(wd),
                (false, Said::Unmounted) => Event::Unmounted(wd),
                (false, _) => Event::Vanished(wd),
                (true, Said::Hidden) => Event::PeekHiddenChanged(wd),
                (true, _) => Event::PeekChanged(wd),
            };
            if tx.send(event).is_err()
                || peek && said >= Said::Dropped && tx.send(Event::PeekGone(wd)).is_err()
            {
                return false;
            }
        }
        !self.overflow || tx.send(Event::WatchOverflow).is_ok()
    }
    #[cfg(test)]
    fn settled(self) -> (Vec<i32>, Vec<i32>, Vec<i32>) {
        let (mut changed, mut unmounted, mut vanished) = (Vec::new(), Vec::new(), Vec::new());
        for (wd, said) in self.said {
            match said {
                Said::Hidden | Said::Changed => changed.push(wd),
                Said::Unmounted => unmounted.push(wd),
                Said::Vanished | Said::Dropped => vanished.push(wd),
            }
        }
        (changed, unmounted, vanished)
    }
}

#[cfg(test)]
fn classify_burst(buf: &[u8]) -> (Vec<i32>, Vec<i32>, Vec<i32>) {
    let mut burst = Burst::default();
    burst.add(buf);
    burst.settled()
}

#[cfg(test)]
fn descriptors(buf: &[u8]) -> Vec<i32> {
    classify_burst(buf).0
}

// The one unsolicited line: the listed directory is no longer what the listing answered with.
pub fn changed_line(path: &Path) -> String {
    format!(
        r#"{{"t":"changed","path":"{}"}}"#,
        escape(&path.exact_text())
    )
}

// Sample output: {"t":"unmounted","path":"/media/stick","parent":"/media"}; parent is nearest existing.
pub fn unmounted_line(path: &Path, parent: &Path) -> String {
    format!(
        r#"{{"t":"unmounted","path":"{}","parent":"{}"}}"#,
        escape(&path.exact_text()),
        escape(&parent.exact_text())
    )
}

// Sample output: {"t":"gone","path":"/w/p/open-me","parent":"/w"}; the folder was deleted or moved away, parent is nearest existing.
pub fn gone_line(path: &Path, parent: &Path) -> String {
    format!(
        r#"{{"t":"gone","path":"{}","parent":"{}"}}"#,
        escape(&path.exact_text()),
        escape(&parent.exact_text())
    )
}

// Climbs until exists() holds, so an ejected stick lands on its mountpoint's parent, never /.
pub fn nearest_parent(path: &Path, exists: impl Fn(&Path) -> bool) -> std::path::PathBuf {
    let mut at = path.to_path_buf();
    loop {
        if exists(&at) {
            return at;
        }
        match at.parent() {
            Some(p) if p != at => at = p.to_path_buf(),
            _ => return std::path::PathBuf::from("/"),
        }
    }
}

#[cfg(test)]
#[path = "watch_burst_tests.rs"]
mod burst_tests;
#[cfg(test)]
#[path = "watch_drop_tests.rs"]
mod drop_tests;
#[cfg(test)]
#[path = "watch_tests.rs"]
mod tests;
