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

    pub(super) fn remove_row(&mut self, at: usize) {
        let last = self.rows.len() - 1;
        let row = &self.rows[at];
        self.retired_bytes = self
            .retired_bytes
            .saturating_add(self.names.get(row.name).len() + std::mem::size_of::<Row>());
        let (parent, previous, next) = (row.parent, row.previous, row.next);
        if previous == EMPTY {
            self.blocks.set_head(parent, next);
        } else {
            self.rows[previous as usize].next = next;
        }
        if next != EMPTY {
            self.rows[next as usize].previous = previous;
        }
        let kind = self.is_dir(last);
        self.rows.swap_remove(at);
        if at != last {
            let row = &self.rows[at];
            let (parent, previous, next) = (row.parent, row.previous, row.next);
            if previous == EMPTY {
                self.blocks.set_head(parent, at as u32);
            } else {
                self.rows[previous as usize].next = at as u32;
            }
            if next != EMPTY {
                self.rows[next as usize].previous = at as u32;
            }
            if kind {
                self.kinds[at / 8] |= 1 << (at % 8);
            } else {
                self.kinds[at / 8] &= !(1 << (at % 8));
            }
        }
        self.kinds[last / 8] &= !(1 << (last % 8));
        self.kinds.truncate(self.rows.len().div_ceil(8));
        self.moves.push((at, last));
    }

    pub(super) fn drop_block(&mut self, parent: u32) {
        let mut pending = vec![parent];
        while let Some(dir) = pending.pop() {
            pending.extend(self.blocks.children(dir));
            while self.blocks.head(dir) != EMPTY {
                #[cfg(test)]
                self.scanned
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                self.remove_row(self.blocks.head(dir) as usize);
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
            if !next.push(OsStr::from_bytes(&self.raw(row)), self.is_dir(row)) {
                self.mark_partial(next.partial.unwrap_or("allocation"));
                return;
            }
        }
        next.finish();
        next.partial = self.partial;
        next.epoch = self.epoch.wrapping_add(1);
        next.survivors = self.survivors;
        next.moves = std::mem::take(&mut self.moves);
        #[cfg(test)]
        {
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
        let mut row = self.blocks.head(parent);
        while row != EMPTY {
            let entry = &self.rows[row as usize];
            if entry.name == name {
                return self.is_dir(row as usize);
            }
            row = entry.next;
        }
        false
    }
}
