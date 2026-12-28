// Source metadata for transfers and menu Trash, with bounded readers and pending work per mount.
use crate::backend::iomount::{self, Delivery, ReadLaunchError, ReadTask};
use crate::backend::menu_actions::Selected;
use crate::backend::mountinfo::{ByParent, MountTable};
use crate::error::{io_message, FleaError};
use std::collections::{HashMap, VecDeque};
use std::fs::Metadata;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard};
use std::time::Duration;

// The device beside the path, so a share mounted again over one that hangs never waits for the old one.
type Mount = (PathBuf, String);
type Request = (Arc<Delivery>, ReadTask);

const MAX_READERS: usize = 2;
const MAX_PENDING: usize = 32;
// Size passes hold their slot until the walk's last read returns.
const SIZE_PASSES: usize = 4;

#[derive(Default)]
struct Server {
    wake: Arc<Condvar>,
    pending: VecDeque<Request>,
    in_flight: usize,
    readers: usize,
    batches: usize,
    sizing: usize,
}

impl Server {
    fn idle(&self) -> bool {
        self.readers + self.batches + self.sizing == 0
    }

    fn enqueue(&mut self, mount: &Mount, request: Request) -> Result<(), ReadLaunchError> {
        if self.pending.len() >= MAX_PENDING {
            return Err(ReadLaunchError::Full);
        }
        self.start_reader(mount)?;
        self.pending.push_back(request);
        self.wake.notify_one();
        Ok(())
    }

    fn start_reader(&mut self, mount: &Mount) -> Result<(), ReadLaunchError> {
        if self.readers < MAX_READERS && self.in_flight + self.pending.len() >= self.readers {
            let key = mount.clone();
            let wake = Arc::clone(&self.wake);
            std::thread::Builder::new().spawn(move || serve(&key, &wake))
                .map_err(|_| ReadLaunchError::Unavailable)?;
            self.readers += 1;
        }
        Ok(())
    }
}

static SERVERS: LazyLock<Mutex<HashMap<Mount, Server>>> = LazyLock::new(Default::default);

fn servers() -> MutexGuard<'static, HashMap<Mount, Server>> {
    SERVERS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn settle(mount: &Mount, change: impl FnOnce(&mut Server)) {
    let mut all = servers();
    if let Some(server) = all.get_mut(mount) {
        change(server);
        if server.idle() {
            all.remove(mount);
        } else {
            server.wake.notify_all();
        }
    }
}

fn next_read(mount: &Mount, wake: &Condvar) -> Option<ReadTask> {
    let mut all = servers();
    loop {
        let server = all.get_mut(mount).expect("a reader owns its server entry");
        if server.batches == 0 && server.pending.is_empty() {
            server.readers -= 1;
            if server.idle() {
                all.remove(mount);
            }
            return None;
        }
        if let Some((_, task)) = server.pending.pop_front() {
            server.in_flight += 1;
            return Some(task);
        }
        all = wake.wait(all).unwrap_or_else(|poisoned| poisoned.into_inner());
    }
}

fn serve(mount: &Mount, wake: &Condvar) {
    while let Some(task) = next_read(mount, wake) {
        let _ = catch_unwind(AssertUnwindSafe(task));
        settle(mount, |server| server.in_flight -= 1);
    }
}

struct ReadTicket<'a> {
    mount: &'a Mount,
    call: Arc<Delivery>,
}

impl Drop for ReadTicket<'_> {
    fn drop(&mut self) {
        if !self.call.loop_abandon() && !self.call.is_abandoned() {
            return;
        }
        settle(self.mount, |server| {
            server.pending.retain(|(call, _)| !Arc::ptr_eq(call, &self.call));
        });
    }
}

pub(crate) struct SourceReads {
    table: Arc<MountTable>,
    mounts: ByParent,
    used: Vec<Mount>,
}

impl SourceReads {
    pub(crate) fn new(table: Arc<MountTable>) -> Self {
        Self { mounts: ByParent::new(Arc::clone(&table)), table, used: Vec::new() }
    }

    fn named(&self, mount: PathBuf) -> Mount {
        let device = self.table.enclosing_raw(&mount).map(|entry| entry.majmin().to_string());
        (mount, device.unwrap_or_default())
    }

    // Leave for the size pass to read this batch, or None while too many already wait on one of its servers.
    pub(crate) fn size_pass(&mut self, paths: &[String]) -> Option<SizePass> {
        let mut mounts = Vec::new();
        for raw in paths {
            self.mounts.collect_remote_mounts(&flea::bytename::view(raw), false, &mut mounts);
        }
        let mounts: Vec<Mount> = mounts.into_iter().map(|mount| self.named(mount)).collect();
        let mut servers = servers();
        if mounts.iter().any(|mount| servers.get(mount).is_some_and(|server| server.sizing >= SIZE_PASSES)) {
            return None;
        }
        for mount in &mounts {
            servers.entry(mount.clone()).or_default().sizing += 1;
        }
        Some(SizePass(mounts))
    }

    // Waits until the server answers or Cancel, or without a Cancel for the mount's deadline. The look only reads, so one that returns later changes nothing.
    pub(crate) fn metadata(
        &mut self, path: &Path, shown: Option<&Selected>, where_: &str, stop: Option<&dyn Fn() -> bool>,
    ) -> Result<Metadata, String> {
        let read = |path: &Path, shown: Option<&Selected>| match shown {
            Some(item) => item.current(),
            None => path.symlink_metadata().map_err(|error| io_message(&error)),
        };
        // Nearly every item sits in a folder with no server near it, which this asks without a walk of the mount table.
        let mut near = Vec::new();
        self.mounts.collect_remote_mounts(path, false, &mut near);
        let (mount, remote) = if near.is_empty() { Default::default() } else { self.mounts.classify_nofollow(path) };
        if !remote {
            return read(path, shown);
        }
        let (owned, shown) = (path.to_path_buf(), shown.cloned());
        let limit = if stop.is_some() { Duration::MAX } else { iomount::CALL_DEADLINE };
        let result = self.queued(path, mount, where_, (stop, limit), move || read(&owned, shown.as_ref()));
        if stop.is_some_and(|stop| stop()) {
            return Err(crate::backend::collide::CANCELLED.into());
        }
        result.map_err(|error| error.msg)?
    }

    // One read behind its server's readers. A caller that stops takes its request back, and a read already running ends alone.
    pub(crate) fn queued<T: Send + 'static>(
        &mut self, path: &Path, mount: PathBuf, where_: &str, until: (Option<&dyn Fn() -> bool>, Duration), read: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, FleaError> {
        let known = self.used.iter().find(|used| used.0 == mount).cloned();
        let server = known.unwrap_or_else(|| self.named(mount));
        let mut ticket = None;
        let mut launch = |call: Arc<Delivery>, task| {
            self.hand_over(&server, Arc::clone(&call), task)?;
            ticket = Some(ReadTicket { mount: &server, call });
            Ok(())
        };
        let result = iomount::read_remote_until(path, &server.0, where_, until, Some(&mut launch), read);
        drop(ticket);
        result
    }

    fn hand_over(&mut self, mount: &Mount, call: Arc<Delivery>, task: ReadTask) -> Result<(), ReadLaunchError> {
        let mut servers = servers();
        let server = servers.entry(mount.clone()).or_default();
        if !self.used.contains(mount) {
            self.used.push(mount.clone());
            server.batches += 1;
        }
        server.enqueue(mount, (call, task))
    }
}

impl Drop for SourceReads {
    fn drop(&mut self) {
        for mount in &self.used {
            settle(mount, |server| server.batches -= 1);
        }
    }
}

#[derive(Default)]
pub(crate) struct SizePass(Vec<Mount>);

impl Drop for SizePass {
    fn drop(&mut self) {
        for mount in &self.0 {
            settle(mount, |server| server.sizing -= 1);
        }
    }
}

#[cfg(test)]
#[path = "sourcereads_tests.rs"]
mod tests;
