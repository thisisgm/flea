// The looks a transfer or Trash takes at sources on servers: one reader thread per mount over all jobs, so a silent server holds one thread however often a copy is tried.
use crate::backend::iomount;
use crate::backend::menu_actions::Selected;
use crate::backend::mountinfo::{ByParent, MountTable};
use crate::error::io_message;
use std::collections::HashMap;
use std::fs::Metadata;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

type ReadTask = Box<dyn FnOnce() + Send>;
// The device beside the path, so a share mounted again over one that hangs never waits for the old one.
type Mount = (PathBuf, String);

// How many size passes may walk one mount at a time, held until the walk's last read returned.
const SIZE_PASSES: usize = 4;

// The thread leaves with the last batch that uses it, once every look it was given has returned.
#[derive(Default)]
struct Server {
    reader: Option<Sender<ReadTask>>,
    batches: usize,
    owed: usize,
    sizing: usize,
}

static SERVERS: LazyLock<Mutex<HashMap<Mount, Server>>> = LazyLock::new(Default::default);

fn servers() -> MutexGuard<'static, HashMap<Mount, Server>> {
    SERVERS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn settle(mount: &Mount, change: impl FnOnce(&mut Server)) {
    let mut servers = servers();
    if let Some(server) = servers.get_mut(mount) {
        change(server);
        if server.batches + server.owed == 0 {
            server.reader = None;
            if server.sizing == 0 {
                servers.remove(mount);
            }
        }
    }
}

fn serve(mount: &Mount, tasks: Receiver<ReadTask>) {
    for task in tasks {
        let _ = catch_unwind(AssertUnwindSafe(task));
        settle(mount, |server| server.owed -= 1);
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
        let known = self.used.iter().find(|used| used.0 == mount).cloned();
        let server = known.unwrap_or_else(|| self.named(mount));
        let (owned, shown) = (path.to_path_buf(), shown.cloned());
        let result = iomount::read_remote_until(path, &server.0, where_, stop, |task| self.hand_over(&server, task),
            move |gone| if gone { Err(String::new()) } else { read(&owned, shown.as_ref()) });
        if stop.is_some_and(|stop| stop()) {
            return Err(crate::backend::collide::CANCELLED.into());
        }
        result.map_err(|error| error.msg)?
    }

    fn hand_over(&mut self, mount: &Mount, task: ReadTask) -> bool {
        let mut servers = servers();
        let server = servers.entry(mount.clone()).or_default();
        if !self.used.contains(mount) {
            self.used.push(mount.clone());
            server.batches += 1;
        }
        if server.reader.is_none() {
            let (reader, tasks) = channel();
            let own = mount.clone();
            if std::thread::Builder::new().spawn(move || serve(&own, tasks)).is_err() {
                return false;
            }
            server.reader = Some(reader);
        }
        let sent = server.reader.as_ref().is_some_and(|reader| reader.send(task).is_ok());
        server.owed += usize::from(sent);
        sent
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
