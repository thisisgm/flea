use super::{rel_of, Class, Index, Mutex, Ordering, Path, Queued, WalkProbes};
#[cfg(test)]
use std::sync::Arc;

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
    // A close cancels the walk at once: no directory opens after close.
    if probes.cancel.load(Ordering::Relaxed) || (dir != root && reader.skip_mount(dir)) {
        return None;
    }
    let rel = rel_of(root, dir);
    let class = reader.class(dir, parent);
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
    let mut rows = Vec::new();
    let mut subdirs = Vec::new();
    let partial = read.partial;
    let watch_failed = read.watch_failed;
    for (name, is_dir) in read.into_visible_entries(hidden) {
        // A symlink reports its own type, so a link to a directory is never descended.
        if is_dir {
            subdirs.push((dir.join(&name), Some(class.clone())));
        }
        rows.push((name, is_dir));
    }
    #[cfg(test)]
    crate::backend::searchwalkhold::hold_walk_if_due(
        &probes.hold,
        probes.opened.load(Ordering::Relaxed),
        dir,
        true,
    );
    before_push();
    // Rows land before their subdirectories queue, so a directory's rows always precede its children's.
    let mut index = out.lock().unwrap();
    // A cancel stored before this lock was taken is seen here, so a patch taken after the cancel is never pushed over; see src/backend/searchpatch.rs.
    if probes.cancel.load(Ordering::Relaxed) {
        return None;
    }
    if let Some(reason) = partial {
        index.mark_partial(reason);
    }
    if watch_failed {
        index.mark_partial("watch_failed");
    }
    let pushed = index.push_directory(rel.as_os_str(), &rows);
    probes.indexed.store(index.len(), Ordering::Relaxed);
    pushed.then_some(subdirs)
}
