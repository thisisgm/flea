// Compare the rows actually sent to the last viewport after a recursive watch batch.
use super::super::{iomount, meta, mountinfo::MountTable, searchwatch::{LostTouch, RowTouch}, state::State, statx, windowreq};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(PartialEq, Eq)]
pub(super) enum WindowChange {
    Unchanged,
    Touched,
    Indirect,
}

#[derive(Default)]
pub(in crate::backend) struct ShownWindow {
    generation: u64,
    start: usize,
    rows: Vec<meta::Meta>,
}

impl ShownWindow {
    pub(in crate::backend) fn record(
        &mut self,
        generation: u64,
        start: usize,
        rows: &[meta::Meta],
    ) {
        self.generation = generation;
        self.start = start;
        self.rows.clear();
        self.rows.extend_from_slice(rows);
    }

    pub(super) fn changed(
        &self,
        st: &State,
        count: usize,
        touched: &BTreeSet<PathBuf>,
        row_touches: &BTreeMap<PathBuf, RowTouch>,
        all: bool,
        lost_touch: Option<&LostTouch>,
    ) -> WindowChange {
        let len = st.listing.len();
        if len == 0 {
            return WindowChange::Unchanged;
        }
        if self.generation != st.generation {
            return WindowChange::Indirect;
        }
        let window = self.start..self.start + self.rows.len();
        // The initial answer may include a touched row outside the latest snapshot.
        let head = count.min(len);
        let mut changed = WindowChange::Unchanged;
        let head_outside = (0..head.min(window.start)).chain(window.end.min(head)..head);
        let missing = st.window_meta.keys().copied().filter(|row| *row >= head && *row < len && !window.contains(row));
        if !touched.is_empty()
            && head_outside.chain(missing).any(|row| {
                touched.contains(flea::bytename::text_path(st.listing.name(row)).as_ref())
            })
        {
            changed = WindowChange::Touched;
        }
        let link = |m: &meta::Meta| m.mode & meta::S_IFMT == meta::S_IFLNK;
        let rows = window.zip(&self.rows).take_while(|(row, _)| *row < len);
        let rel_path = |row| flea::bytename::text_path(st.listing.name(row));
        let mut mounts = None;
        let direct_changed = |shown, rel: &Path, mounts: &mut _| {
            touch_requires_refresh(shown, row_touches.get(rel).copied())
                || entry_changed(shown, &st.base.join(rel), mounts)
        };
        // A direct hit settles a full check before any unrelated entry needs a stat.
        if all && (changed == WindowChange::Touched
            || lost_touch.is_some_and(|lost| rows.clone().any(|(row, shown)| {
                touch_requires_refresh(shown, Some(lost.kind))
                    && (matches!(lost.kind, RowTouch::Changed | RowTouch::OwnWrite)
                        || !st.listing.is_dir(row) && shown.watch.is_some_and(|watch| watch.links > 1)
                        || rel_path(row).starts_with(&lost.dir))
            }))
            || !touched.is_empty() && rows.clone().any(|(row, shown)| {
                let rel = rel_path(row);
                touched.contains(rel.as_ref()) && direct_changed(shown, &rel, &mut mounts)
            }))
        {
            return WindowChange::Touched;
        }
        for (row, shown) in rows {
            let rel = rel_path(row);
            if touched.contains(rel.as_ref()) {
                if !all && changed == WindowChange::Unchanged && direct_changed(shown, &rel, &mut mounts) {
                    changed = WindowChange::Touched;
                }
                continue;
            }
            let Some(watch) = shown.watch else {
                // Cached remote rows are compared against the refreshed index.
                if all && shown.mode == 0 {
                    return WindowChange::Indirect;
                }
                continue;
            };
            let hard_link = !st.listing.is_dir(row) && watch.links > 1;
            if (all || link(shown) || hard_link)
                && entry_changed(shown, &st.base.join(rel), &mut mounts)
            {
                return WindowChange::Indirect;
            }
        }
        if changed == WindowChange::Touched {
            return changed;
        }
        if self.rows.iter().any(link) {
            let mut current = self.rows.clone();
            // The bounded resolver only sets folder targets, so start each probe with a clean flag.
            for row in &mut current {
                row.target_is_dir = false;
                if let Some(watch) = &mut row.watch {
                    watch.target = None;
                }
            }
            windowreq::search_links::resolve(&st.base, &st.listing, self.start, &mut current);
            if self.rows.iter().zip(&current).any(|(old, new)| {
                old.target_is_dir != new.target_is_dir
                    || old.watch.and_then(|watch| watch.target) != new.watch.and_then(|watch| watch.target)
            }) {
                return WindowChange::Indirect;
            }
        }
        changed
    }
}

fn touch_requires_refresh(shown: &meta::Meta, touch: Option<RowTouch>) -> bool {
    let regular = shown.mode & meta::S_IFMT == libc::S_IFREG;
    // The same inode, size and timestamps can describe different bytes after a write or rename.
    match touch {
        Some(RowTouch::Changed | RowTouch::OwnWrite) => true,
        Some(RowTouch::Close) => !regular || shown.size != 0,
        Some(RowTouch::Destination) => regular && shown.size != 0,
        None => false,
    }
}

fn entry_changed(shown: &meta::Meta, path: &Path, mounts: &mut Option<Option<Arc<MountTable>>>) -> bool {
    let Some(watch) = shown.watch else { return true };
    // A local watch never covers nested remote rows. Leave their facts to bounded reads.
    let table = mounts.get_or_insert_with(|| iomount::mount_table().ok());
    if table.as_ref().is_none_or(|table| table.is_remote_raw(path)) {
        return true;
    }
    statx::entry(path).is_none_or(|fresh| {
        Some(fresh.ino) != shown.ino || fresh.dev != shown.dev || fresh.mode != shown.mode
            || fresh.size != shown.size || fresh.mtime.0 != shown.mtime
            || fresh.birth != shown.birth || fresh.ctime != watch.ctime
    })
}
