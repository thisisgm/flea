// Split a wide directory once per branch. Helpers share the checked parent and each keeps
// the same bounded descriptor use as the serial walk.
use super::{folder_name, stat, walk_into, Folder, Folders, Stop, Tally, Walk};
use std::ffi::CStr;
use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::Path;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    mpsc, OnceLock,
};
use std::time::Instant;

static LIMIT: OnceLock<usize> = OnceLock::new();
static HELPERS: AtomicUsize = AtomicUsize::new(0);

struct Slot;

impl Slot {
    fn take(limit: usize) -> Option<Self> {
        HELPERS
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |live| {
                (live < limit).then_some(live + 1)
            })
            .ok()
            .map(|_| Self)
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        HELPERS.fetch_sub(1, Ordering::Relaxed);
    }
}

pub(super) fn walk_folders(parent: &File, folders: &Folders, walk: &mut Walk<'_, '_>) -> bool {
    if folders.entries.len() < 8
        || walk.arm.is_some()
        || walk.dev_of.is_some()
        || walk.progress.as_ref().is_some_and(|p| p.entering.is_some())
    {
        return false;
    }
    #[cfg(test)]
    if stat::fake::active() {
        return false;
    }
    let Stop::Shared(stop) = walk.stop else {
        return false;
    };
    let limit = *LIMIT
        .get_or_init(|| std::thread::available_parallelism().map_or(0, |n| n.get().min(8) - 1));
    let pin = walk.pin;
    let links = walk.links;
    let (start_dev, start_mount, sync) = (walk.start_dev, walk.start_mount, walk.sync);
    let every = walk.progress.as_ref().map(|p| p.every);
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        let (send, receive) = mpsc::channel::<Tally>();
        let mut spawned = false;
        for _ in 0..folders.entries.len().div_ceil(4).min(limit) {
            let Some(slot) = Slot::take(limit) else { break };
            let send = send.clone();
            let next = &next;
            if std::thread::Builder::new()
                .name("flea-dirsize-tree".into())
                .spawn_scoped(scope, move || {
                    let _slot = slot;
                    let mut last = empty();
                    let mut publish = |tally: &Tally| {
                        let _ = send.send(Tally {
                            bytes: tally.bytes - last.bytes,
                            items: tally.items - last.items,
                            partial: tally.partial,
                            linked: false,
                        });
                        last = *tally;
                    };
                    let tally = {
                        let progress = every.map(|every| super::Progress {
                            every,
                            report: &mut publish,
                            entering: None,
                        });
                        let mut child = Walk {
                            tally: empty(),
                            stop: Stop::Shared(stop),
                            start_dev,
                            start_mount,
                            dev_of: None,
                            progress,
                            arm: None,
                            pin,
                            sync,
                            reported: Instant::now(),
                            links,
                        };
                        while let Some(folder) =
                            folders.entries.get(next.fetch_add(1, Ordering::Relaxed))
                        {
                            if stop() {
                                child.tally.partial = true;
                                break;
                            }
                            if !walk_folder(
                                parent,
                                folder,
                                folder_name(&folders.names, folder),
                                &mut child,
                            ) {
                                child.tally.partial = true;
                            }
                            child.report();
                        }
                        child.tally
                    };
                    publish(&tally);
                })
                .is_err()
            {
                break;
            }
            spawned = true;
        }
        drop(send);
        for delta in receive {
            walk.tally.bytes += delta.bytes;
            walk.tally.items += delta.items;
            walk.tally.partial |= delta.partial;
            walk.report();
        }
        spawned
    })
}

fn walk_folder(parent: &File, folder: &Folder, name: &CStr, child: &mut Walk<'_, '_>) -> bool {
    let Some(dir) = stat::open_same_at(parent.as_raw_fd(), name, folder.identity) else {
        return false;
    };
    walk_into(dir, folder.identity, folder.size, Path::new(""), child, false).is_some()
        && stat::child(parent, name, false)
            .as_ref()
            .map(stat::Entry::identity)
            == Some(folder.identity)
}

fn empty() -> Tally {
    Tally {
        bytes: 0,
        items: 0,
        partial: false,
        linked: false,
    }
}
