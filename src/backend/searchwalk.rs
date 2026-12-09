// The session walk: bounded parallel threads over a shared queue locally, one bounded worker per directory remotely.
use super::searchindex::{Index, WALK_THREADS};
#[cfg(test)]
use super::searchsession::Session;
use super::searchwalkread::Class;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
#[cfg(test)]
use std::time::Instant;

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
use queue::next_dir;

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

// Local scopes walk with bounded worker threads over a shared directory queue.
fn walk_local(
    out: &Mutex<Index>,
    root: &Path,
    hidden: bool,
    reader: &super::searchwalkread::Reader<'_>,
    probes: &WalkProbes,
    pending: Vec<Queued>,
) -> usize {
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, WALK_THREADS);
    // The queue beside how many threads hold a popped directory; a thread ends only when both are empty.
    let work = Mutex::new((VecDeque::from(pending), 0));
    let ready = Condvar::new();
    let dirs = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while let Some((dir, parent)) = next_dir(&work, &ready, &probes.cancel) {
                    let subdirs = open_directory(
                        out,
                        root,
                        &dir,
                        parent.as_ref(),
                        hidden,
                        true,
                        reader,
                        probes,
                        || {},
                    );
                    if subdirs.is_some() {
                        dirs.fetch_add(1, Ordering::Relaxed);
                    }
                    let mut state = work.lock().unwrap();
                    state.0.extend(subdirs.unwrap_or_default());
                    state.1 -= 1;
                    drop(state);
                    ready.notify_all();
                }
            });
        }
    });
    // No reorder after the walk: a query may already hold row ids, and ranking is total on its own.
    dirs.load(Ordering::Relaxed)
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
