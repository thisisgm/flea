// The session walk: bounded parallel threads locally, bounded gio workers on GVFS, one worker on other remotes.
use super::searchindex::{Index, WALK_THREADS};
#[cfg(test)]
use super::searchsession::Session;
use super::searchwalkread::Class;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
#[cfg(test)]
use std::time::Instant;

const GVFS_WALK_THREADS: usize = 4;

#[path = "searchwalk_probes.rs"]
mod probes;
#[path = "searchwalk_progress.rs"]
mod progress;
#[path = "searchwalk_queue.rs"]
mod queue;
pub(crate) use probes::WalkProbes;
#[path = "searchwalk_directory.rs"]
mod directory;
use directory::open_directory;
#[path = "searchwalk_local.rs"]
mod local;
#[path = "searchwalk_prep.rs"]
pub(super) mod prep;
use local::walk_local;
#[path = "searchwalk_scan_batch.rs"]
mod scan_batch;

#[cfg(test)]
pub(crate) fn walk(
    root: &Path,
    hidden: bool,
    remote: bool,
    body: &str,
    probes: &WalkProbes,
) -> (Index, usize) {
    let out = Mutex::new(Index::new());
    let dirs = fill(&out, root, hidden, remote, body, probes);
    (
        out.into_inner()
            .unwrap_or_else(|poisoned| poisoned.into_inner()),
        dirs,
    )
}

// Fills a shared index, so a background walk publishes while queries score the partial one.
pub(crate) fn fill(
    out: &Mutex<Index>,
    root: &Path,
    hidden: bool,
    mut remote: bool,
    body: &str,
    probes: &WalkProbes,
) -> usize {
    let reader = super::searchwalkread::Reader::new(body);
    let mut refreshed = None;
    let (mut pending, roots_opened) = if reader.is_autofs(root) {
        let children = open_directory(
            out,
            root,
            root,
            None,
            hidden,
            !remote,
            &reader,
            probes,
            || {
                // Publish the new mount before any answer can see rows from it.
                let body = probes.refresh_mountinfo();
                if !body.is_empty() {
                    *probes.refreshed_body.lock().unwrap() = Some(body.clone());
                    refreshed = Some(body);
                }
            },
        );
        let opened = usize::from(children.is_some());
        (children.unwrap_or_default(), opened)
    } else {
        (vec![(root.to_path_buf(), None)], 0)
    };
    let reader = if let Some(body) = refreshed.as_deref() {
        let reader = reader.with_refreshed_mounts(body);
        let class = reader.class(root, None);
        remote |= class.is_some();
        for (_, parent) in &mut pending {
            *parent = Some(class.clone());
        }
        reader
    } else {
        reader
    };
    let dirs = roots_opened
        + if pending.is_empty() {
            0
        } else if remote && reader.is_gvfs(root) {
            walk_gvfs(pending, out, root, hidden, &reader, probes)
        } else if remote {
            walk_remote(out, root, hidden, &reader, probes, pending)
        } else {
            walk_local(out, root, hidden, &reader, probes, pending)
        };
    let mut index = out.lock().unwrap();
    if probes.cancel.load(Ordering::Relaxed) {
        index.mark_partial("cancelled");
    }
    index.finish();
    dirs
}

// A queued directory and its parent's mount class; the scope has none, so it is classified in full.
type Queued = (PathBuf, Option<Class>);

// A remote scope keeps today's single bounded worker, so one dead server costs one deadline, never the walk.
fn walk_remote(
    out: &Mutex<Index>,
    root: &Path,
    hidden: bool,
    reader: &super::searchwalkread::Reader<'_>,
    probes: &WalkProbes,
    mut pending: Vec<Queued>,
) -> usize {
    let mut dirs = 0;
    while let Some((dir, parent)) = pending.pop() {
        // A close cancels the walk at once: no directory opens after close.
        if probes.cancel.load(Ordering::Relaxed) {
            break;
        }
        if let Some(subdirs) = open_directory(
            out,
            root,
            &dir,
            parent.as_ref(),
            hidden,
            false,
            reader,
            probes,
            || {},
        ) {
            pending.extend(subdirs);
            dirs += 1;
        }
    }
    dirs
}

// A GVFS scope walks a few gio listings at a time to overlap round trips without flooding the daemon.
fn walk_gvfs(
    mut pending: Vec<Queued>,
    out: &Mutex<Index>,
    root: &Path,
    hidden: bool,
    reader: &super::searchwalkread::Reader<'_>,
    probes: &WalkProbes,
) -> usize {
    let open = |dir: &Path, parent: Option<&Class>| {
        open_directory(out, root, dir, parent, hidden, false, reader, probes, || {})
    };
    let (mut dirs, mut initial) = (0, Vec::new());
    while let Some((dir, parent)) = pending.pop() {
        if probes.cancel.load(Ordering::Relaxed) {
            return dirs;
        }
        if let Some(subdirs) = open(&dir, parent.as_ref()) {
            initial.extend(subdirs);
            dirs += 1;
        }
    }
    if initial.is_empty() || probes.cancel.load(Ordering::Relaxed) {
        return dirs;
    }
    let queue = queue::Queue::new(initial);
    let opened = AtomicUsize::new(dirs);
    std::thread::scope(|scope| {
        for _ in 0..GVFS_WALK_THREADS {
            scope.spawn(|| {
                let (mut batch, mut next) = (Vec::with_capacity(1), Vec::new());
                while queue.take(&mut batch, 1, &probes.cancel) {
                    for (dir, parent) in batch.drain(..) {
                        if probes.cancel.load(Ordering::Relaxed) { break; }
                        if let Some(subdirs) = open(&dir, parent.as_ref()) {
                            next.extend(subdirs);
                            opened.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                    queue.complete(&mut next);
                }
            });
        }
    });
    opened.into_inner()
}

// The path relative to the scope; the empty path is the scope itself.
fn rel_of(root: &Path, dir: &Path) -> PathBuf {
    dir.strip_prefix(root)
        .map(Path::to_path_buf)
        .unwrap_or_default()
}

// The walk-thread lifecycle of a session: spawn, landing poll, stop and close; the query side is searchsession.rs.
#[path = "searchwalk_session.rs"]
mod session;

#[cfg(test)]
#[path = "searchwalk_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "searchmount_tests.rs"]
mod mount_tests;

#[cfg(test)]
#[path = "searchmountprobe_tests.rs"]
mod mount_probe;

#[cfg(test)]
#[path = "search510_walk_tests.rs"]
mod walk_regressions;

#[cfg(test)]
#[path = "searchwalk_gvfs_tests.rs"]
mod gvfs_tests;
