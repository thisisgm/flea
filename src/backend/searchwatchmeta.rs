// Compare the rows actually sent to the last viewport after a recursive watch batch.
use super::super::{iomount, meta, mountinfo::MountTable, searchwatch::RowTouch, state::State, statx, windowreq};
use std::{path::Path, sync::Arc};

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

    pub(super) fn touched_row_changed(
        &self,
        st: &State,
        row: usize,
        rel: &Path,
        touch: Option<RowTouch>,
        mounts: &mut Option<Option<Arc<MountTable>>>,
    ) -> bool {
        if self.generation != st.generation {
            return true;
        }
        let Some(shown) = row.checked_sub(self.start).and_then(|offset| self.rows.get(offset)) else {
            return true;
        };
        match touch {
            Some(RowTouch::Changed) => true,
            // Even the finest timestamps can coincide on consecutive writes.
            Some(RowTouch::Close) if shown.size != 0 || shown.mode & meta::S_IFMT != libc::S_IFREG => true,
            _ => entry_changed(shown, &st.base.join(rel), mounts),
        }
    }

    pub(super) fn changed(&self, st: &State, all: bool) -> bool {
        if self.generation != st.generation {
            return st.listing.len() != 0;
        }
        let link = |m: &meta::Meta| m.mode & meta::S_IFMT == meta::S_IFLNK;
        let mut mounts = None;
        for (offset, shown) in self.rows.iter().enumerate() {
            let row = self.start + offset;
            let Some(watch) = shown.watch else {
                // Cached remote rows are compared against the refreshed index.
                if all && shown.mode == 0 {
                    return true;
                }
                continue;
            };
            let hard_link = !st.listing.is_dir(row) && watch.links > 1;
            if !all && !link(shown) && !hard_link {
                continue;
            }
            let path = st.listing.path(&st.base, row);
            if entry_changed(shown, &path, &mut mounts) {
                return true;
            }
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
            return self.rows.iter().zip(&current).any(|(old, new)| {
                old.target_is_dir != new.target_is_dir
                    || old.watch.and_then(|watch| watch.target) != new.watch.and_then(|watch| watch.target)
            });
        }
        false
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
