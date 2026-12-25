// The row table a held remainder was ranked against; names and directories only grow, so it alone keeps old row ids readable.
use super::*;

#[derive(Default)]
pub(super) enum Frozen {
    #[default]
    Idle,
    // No patch ran since the freeze, so the live table still holds every frozen id.
    Live,
    Kept(Vec<Row>),
}

impl Index {
    pub(crate) fn freeze_rows(&mut self) {
        self.frozen = Frozen::Live;
    }

    pub(crate) fn release_frozen(&mut self) {
        self.frozen = Frozen::Idle;
    }

    // Every patch starts here, before its first row moves; a refused copy loses the off-window rows and never misnames one.
    pub(super) fn keep_frozen(&mut self) {
        if !matches!(self.frozen, Frozen::Live) {
            return;
        }
        let mut rows = Vec::new();
        self.frozen = match rows.try_reserve_exact(self.rows.len()) {
            Ok(()) => {
                rows.extend_from_slice(&self.rows);
                Frozen::Kept(rows)
            }
            Err(_) => Frozen::Idle,
        };
    }

    // Reads the index as it stood at the freeze; None when nothing is frozen in this index.
    pub(crate) fn with_frozen<R>(&mut self, read: impl FnOnce(&Index) -> R) -> Option<R> {
        match std::mem::take(&mut self.frozen) {
            Frozen::Idle => None,
            Frozen::Live => {
                self.frozen = Frozen::Live;
                Some(read(self))
            }
            Frozen::Kept(mut rows) => {
                std::mem::swap(&mut self.rows, &mut rows);
                let postings = self.postings.take();
                let answer = read(self);
                self.postings = postings;
                std::mem::swap(&mut self.rows, &mut rows);
                self.frozen = Frozen::Kept(rows);
                Some(answer)
            }
        }
    }

    // A compaction renumbers names and directories, so the frozen rows are written again against the new arenas.
    pub(super) fn carry_frozen(&self, next: &mut Index) -> Result<(), Refusal> {
        let Frozen::Kept(rows) = &self.frozen else {
            return Ok(());
        };
        let mut used = vec![false; self.blocks.len()];
        for row in rows.iter().filter(|row| row.parent() != EMPTY) {
            used[row.parent() as usize] = true;
        }
        // A directory is always numbered after its parent.
        for dir in (0..used.len())
            .rev()
            .filter(|&dir| self.blocks.record(dir as u32).1 != EMPTY)
        {
            let parent = self.blocks.record(dir as u32).1 as usize;
            used[parent] |= used[dir];
        }
        let mut dirs = vec![EMPTY; used.len()];
        for dir in (0..used.len()).filter(|&dir| used[dir]) {
            let (name, parent) = self.blocks.record(dir as u32);
            let parent = if parent == EMPTY {
                EMPTY
            } else {
                dirs[parent as usize]
            };
            let name = next.names.intern(self.names.get(name))?;
            dirs[dir] = next.blocks.directory(&next.names, parent, name)?;
        }
        let mut kept = Vec::new();
        kept.try_reserve_exact(rows.len())
            .map_err(|_| "allocation")?;
        for row in rows {
            let parent = row.parent();
            let parent = if parent == EMPTY {
                EMPTY
            } else {
                dirs[parent as usize]
            };
            let name = next.names.intern(self.names.get(row.name))?;
            kept.push(Row::new(name, parent, row.flags())?);
        }
        next.frozen = Frozen::Kept(kept);
        Ok(())
    }

    pub(super) fn frozen_bytes(&self, allocated: bool) -> usize {
        match &self.frozen {
            Frozen::Kept(rows) => {
                (if allocated {
                    rows.capacity()
                } else {
                    rows.len()
                }) * std::mem::size_of::<Row>()
            }
            _ => 0,
        }
    }

    // False only when the index holds no such entry; reads one folder's rows and its ancestors' children.
    pub(crate) fn has_path(&self, path: &Path) -> bool {
        let raw = path.as_os_str().as_bytes();
        let (folder, name) = match raw.iter().rposition(|&byte| byte == b'/') {
            Some(at) => (Some(&raw[..at]), &raw[at + 1..]),
            None => (None, raw),
        };
        let mut parent = EMPTY;
        let mut children = Vec::new();
        for part in folder
            .into_iter()
            .flat_map(|folder| folder.split(|&byte| byte == b'/'))
        {
            children.clear();
            if self
                .blocks
                .try_extend_children(parent, &mut children)
                .is_err()
            {
                return true;
            }
            let named = |&dir: &u32| self.names.get(self.blocks.record(dir).0) == part;
            match children.iter().copied().find(named) {
                Some(dir) => parent = dir,
                None => return false,
            }
        }
        self.blocks
            .dir_rows(parent)
            .any(|row| self.names.get(self.rows[row as usize].name) == name)
    }
}

#[cfg(test)]
#[path = "searchindexfrozen_tests.rs"]
mod tests;
