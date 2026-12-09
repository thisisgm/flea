use super::{rel_of, Class, Index, Mutex, Ordering, Path, Queued, WalkProbes};
#[cfg(test)]
use std::sync::Arc;

use crate::backend::searchread::Directory;
use std::path::PathBuf;

pub(super) struct Scanned {
    rel: PathBuf,
    read: Directory,
    subdirs: Vec<Queued>,
}

impl Scanned {
    pub(super) fn len(&self) -> usize {
        self.read.len()
    }

    pub(super) fn publish(
        &mut self,
        index: &mut Index,
        hidden: bool,
        subdirs: &mut Vec<Queued>,
    ) -> bool {
        if let Some(reason) = self.read.partial {
            index.mark_partial(reason);
        }
        if self.read.watch_failed {
            index.mark_partial("watch_failed");
        }
        // Publish the directory's rows before any worker can take its children.
        let pushed = index.push_entries(self.rel.as_os_str(), self.read.visible_entries(hidden));
        if pushed {
            subdirs.append(&mut self.subdirs);
        }
        pushed
    }
}

// Opens one directory, pushes its rows, and returns its subdirectories; None once the walk is cancelled.
#[allow(clippy::too_many_arguments)]
pub(super) fn open_directory(
    out: &Mutex<Index>,
    root: &Path,
    dir: &Path,
    parent: Option<&Class>,
    hidden: bool,
    local_walk: bool,
    reader: &crate::backend::searchwalkread::Reader<'_>,
    probes: &WalkProbes,
    before_push: impl FnOnce(),
) -> Option<Vec<Queued>> {
    let mut scanned = scan_directory(out, root, dir, parent, hidden, local_walk, reader, probes)?;
    before_push();
    let mut index = out.lock().unwrap();
    if probes.cancel.load(Ordering::Relaxed) {
        return None;
    }
    let mut subdirs = Vec::new();
    let pushed = scanned.publish(&mut index, hidden, &mut subdirs);
    probes.indexed.store(index.len(), Ordering::Relaxed);
    pushed.then_some(subdirs)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn scan_directory(
    out: &Mutex<Index>,
    root: &Path,
    dir: &Path,
    parent: Option<&Class>,
    hidden: bool,
    local_walk: bool,
    reader: &crate::backend::searchwalkread::Reader<'_>,
    probes: &WalkProbes,
) -> Option<Scanned> {
    // A close cancels the walk at once: no directory opens after close.
    if probes.cancel.load(Ordering::Relaxed) || (dir != root && reader.skip_mount(dir)) {
        return None;
    }
    scan_classed(
        out,
        root,
        dir,
        reader.class(dir, parent),
        hidden,
        local_walk,
        reader,
        probes,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn scan_classed(
    out: &Mutex<Index>,
    root: &Path,
    dir: &Path,
    class: Class,
    hidden: bool,
    local_walk: bool,
    reader: &crate::backend::searchwalkread::Reader<'_>,
    probes: &WalkProbes,
) -> Option<Scanned> {
    let rel = rel_of(root, dir);
    let remote = class.is_some();
    let watch = if local_walk && !remote {
        probes.watch.lock().unwrap().clone()
    } else {
        None
    };
    let watch_rel = rel.clone();
    let opened = probes.opened.fetch_add(1, Ordering::Relaxed) + 1;
    #[cfg(not(test))]
    let _ = opened;
    #[cfg(test)]
    let (hold, held_dir) = (Arc::clone(&probes.hold), dir.to_path_buf());
    let arm = move || {
        let failed = watch.is_some_and(|watch| !watch.arm(&watch_rel));
        #[cfg(test)]
        crate::backend::searchwalkhold::hold_walk_if_due(&hold, opened, &held_dir, false);
        failed
    };
    let options = crate::backend::searchread::ReadOptions {
        follow: dir == root,
        show_hidden: hidden,
    };
    let read = match reader.read_classed(dir, class.clone(), options, !local_walk, probes, arm) {
        Ok(read) if read.skipped => return None,
        Ok(read) => read,
        Err(error)
            if dir != root && !remote && matches!(error.raw_os_error(), Some(2 | 20 | 40)) =>
        {
            return None
        }
        Err(_) => {
            out.lock().unwrap().mark_partial("unreadable");
            return None;
        }
    };
    Some(finish_scan(dir, rel, read, hidden, class, probes))
}

pub(super) fn finish_scan(
    dir: &Path,
    rel: PathBuf,
    read: Directory,
    hidden: bool,
    class: Class,
    probes: &WalkProbes,
) -> Scanned {
    #[cfg(not(test))]
    let _ = probes;
    let mut subdirs = Vec::new();
    for (name, is_dir) in read.visible_entries(hidden) {
        // A symlink reports its own type, so a link to a directory is never descended.
        if is_dir {
            subdirs.push((dir.join(name), Some(class.clone())));
        }
    }
    #[cfg(test)]
    crate::backend::searchwalkhold::hold_walk_if_due(
        &probes.hold,
        probes.opened.load(Ordering::Relaxed),
        dir,
        true,
    );
    Scanned { rel, read, subdirs }
}
