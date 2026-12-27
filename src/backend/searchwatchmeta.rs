// Compare the rows actually sent to the last viewport after a recursive watch batch.
use super::super::{meta, state::State, statx, windowreq};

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
            let table = mounts.get_or_insert_with(|| super::super::iomount::mount_table().ok());
            // A local watch never covers nested remote rows. Leave their facts to bounded reads.
            if table.as_ref().is_none_or(|table| table.is_remote_raw(&path)) {
                return true;
            }
            if statx::entry(&path).is_none_or(|fresh| {
                Some(fresh.ino) != shown.ino || fresh.dev != shown.dev || fresh.mode != shown.mode
                    || fresh.size != shown.size || fresh.mtime.0 != shown.mtime
                    || fresh.birth != shown.birth || fresh.ctime != watch.ctime
            }) {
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
