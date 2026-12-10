use super::*;

impl Index {
    // Sparse swap-removals let tag state follow row ids without walking unrelated entries.
    pub(crate) fn last_patch(&self) -> (&[(usize, usize)], usize) {
        (&self.moves, self.survivors)
    }

    // The tag pass has consumed the remap; a large deletion must not retain its temporary move log.
    pub(crate) fn release_patch(&mut self) {
        self.moves.clear();
        if self.moves.capacity() > 4096 {
            self.moves.shrink_to(32);
        }
    }

    pub(super) fn begin_patch(&mut self) {
        self.moves.clear();
        self.survivors = self.rows.len();
        self.epoch = self.epoch.wrapping_add(1);
    }

    pub(in super::super) fn remove_row(&mut self, at: usize) {
        self.postings = None;
        let last = self.rows.len() - 1;
        let row = self.rows[at];
        self.retired_bytes = self
            .retired_bytes
            .saturating_add(self.names.get(row.name).len() + std::mem::size_of::<Row>());
        let parent = row.parent();
        let last_parent = self.rows[last].parent();
        self.rows.swap_remove(at);
        if at == last {
            self.blocks.remove_row(parent, at as u32);
        } else if parent == last_parent {
            self.blocks.remove_row(parent, last as u32);
        } else {
            self.blocks.remove_row(parent, at as u32);
            self.blocks.remove_row(last_parent, last as u32);
            self.blocks.add_row(last_parent, at as u32);
        }
        self.moves.push((at, last));
    }

    pub(in super::super) fn drop_block(&mut self, parent: u32) {
        let mut pending = vec![parent];
        while let Some(dir) = pending.pop() {
            pending.extend(self.blocks.children(dir));
            while let Some(row) = self.blocks.first_row(dir) {
                #[cfg(test)]
                self.scanned
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                self.remove_row(row as usize);
            }
        }
    }

    // Dense rows leave no tombstones; reclaim retained names only beyond both residency thresholds.
    pub(super) fn reclaim(&mut self) {
        if self.retired_bytes < (1024 * 1024).max(self.bytes(false) / 100) {
            return;
        }
        let mut next = Index::new();
        for row in 0..self.rows.len() {
            if !next.push_path(&self.raw(row), self.row_flags(row)) {
                self.mark_partial(next.partial.unwrap_or("allocation"));
                return;
            }
        }
        next.finish();
        next.partial = self.partial;
        next.epoch = self.epoch.wrapping_add(1);
        next.survivors = self.survivors;
        next.moves = std::mem::take(&mut self.moves);
        next.close_trim = std::mem::take(&mut self.close_trim);
        #[cfg(test)]
        {
            next.drop_probe = self.drop_probe.take();
            next.compactions = self.compactions + 1;
            next.scanned.store(
                self.scanned.load(std::sync::atomic::Ordering::Relaxed) + self.len(),
                std::sync::atomic::Ordering::Relaxed,
            );
        }
        *self = next;
    }

    pub(super) fn has_directory(&self, dir: u32) -> bool {
        let Some((parent, name)) = self.blocks.identity(dir) else {
            return true;
        };
        self.blocks.dir_rows(parent).any(|row| {
            let entry = self.rows[row as usize];
            entry.name == name && entry.flags().is_dir()
        })
    }
}
