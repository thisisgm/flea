// Compare the rows actually sent to the last viewport after a recursive watch batch.
use super::super::{
    iomount, meta, metarow::WatchFacts, mountinfo::MountTable, searchrowcache::ROW_CAP,
    searchwatch::{Delta, RowTouch}, state::State, statx, thumbreq::identity::any_pending_row, windowreq,
};
use foldhash::HashMap;
use std::path::Path;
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
    history: HashMap<usize, Observed>,
    any_changed: bool,
    any_alias: bool,
}

#[derive(Clone, Copy)]
enum Observed {
    Stable(RowWatchFacts),
    Changed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct RowWatchFacts {
    dev: u64,
    ino: Option<u64>,
    birth: Option<i64>,
    size: u64,
    mtime: i64,
    mode: u32,
    watch: Option<WatchFacts>,
}

impl From<&meta::Meta> for RowWatchFacts {
    fn from(shown: &meta::Meta) -> Self {
        Self {
            dev: shown.dev,
            ino: shown.ino,
            birth: shown.birth,
            size: shown.size,
            mtime: shown.mtime,
            mode: shown.mode,
            watch: shown.watch,
        }
    }
}

impl RowWatchFacts {
    fn nonempty_file(self) -> bool {
        self.mode & meta::S_IFMT == libc::S_IFREG && self.size != 0
    }

    fn may_have_alias(self) -> bool {
        self.mode & meta::S_IFMT != libc::S_IFDIR && self.watch.is_none_or(|watch| watch.links > 1)
    }
}

impl ShownWindow {
    pub(in crate::backend) fn record(
        &mut self,
        generation: u64,
        start: usize,
        rows: &[meta::Meta],
    ) {
        let previous = if self.generation == generation {
            self.rows.as_slice()
        } else {
            self.history.clear();
            self.any_changed = false;
            self.any_alias = false;
            &[]
        };
        self.generation = generation;
        for (offset, shown) in rows.iter().enumerate() {
            let row = start + offset;
            let facts = RowWatchFacts::from(shown);
            self.any_alias |= facts.may_have_alias();
            if let Some(prior) = self.history.get_mut(&row) {
                if matches!(prior, Observed::Stable(first) if *first != facts) {
                    *prior = Observed::Changed;
                    self.any_changed = true;
                }
            } else if self.history.len() < ROW_CAP {
                self.history.insert(row, Observed::Stable(facts));
            } else if let Some(prior) = row.checked_sub(self.start).and_then(|offset| previous.get(offset)) {
                self.any_changed |= RowWatchFacts::from(prior) != facts;
            }
        }
        self.start = start;
        self.rows.clear();
        self.rows.extend_from_slice(rows);
    }

    fn stable(&self, row: usize) -> bool {
        // Rows beyond the cap have no proof of stability for the whole generation.
        matches!(self.history.get(&row), Some(Observed::Stable(_)))
    }

    fn facts(&self, row: usize) -> Option<RowWatchFacts> {
        row.checked_sub(self.start).and_then(|offset| self.rows.get(offset))
            .map(RowWatchFacts::from)
            .or_else(|| match self.history.get(&row) {
                Some(Observed::Stable(facts)) => Some(*facts),
                _ => None,
            })
    }

    fn possible_alias(&self, st: &State, row: usize, shown: &meta::Meta) -> bool {
        !st.listing.is_dir(row) && (!self.stable(row) || shown.watch.is_some_and(|watch| watch.links > 1))
    }

    fn outside<'a>(&self, st: &'a State, count: usize) -> impl Iterator<Item = usize> + 'a {
        let len = st.listing.len();
        let head = count.min(len);
        let window = self.start..self.start + self.rows.len();
        let head_outside = (0..head.min(window.start)).chain(window.end.min(head)..head);
        let missing = st.window_meta.keys().copied()
            .filter(move |row| *row >= head && *row < len && !window.contains(row));
        head_outside.chain(missing)
    }

    pub(super) fn overflow_unchanged(st: &mut State) -> bool {
        let window = &st.search_remap.window;
        let rows = (window.start..st.listing.len()).zip(&window.rows);
        if window.any_changed || rows.clone().any(|(row, _)| !window.stable(row))
            || any_pending_row(&st.asked, &st.thumb_replies, st.generation, |_, _| true)
            || st.search_session.as_ref().is_some_and(|session| session.row_cache.dirty_inode(st.generation))
        {
            return false;
        }
        let mut files = rows
            .filter(|(_, shown)| shown.mode & meta::S_IFMT == libc::S_IFREG && shown.size != 0)
            .peekable();
        if files.peek().is_none() {
            return true;
        }
        let Some(session) = &mut st.search_session else { return false };
        let cache = &mut session.row_cache;
        cache.check_window_inodes();
        !cache.dirty_inode(st.generation)
            && files.all(|(row, shown)| cache.has_unchanged_inode(st.generation, &st.listing.path(&st.base, row), shown))
    }

    pub(super) fn changed(st: &mut State, count: usize, delta: &Delta, all: bool) -> WindowChange {
        let window = &st.search_remap.window;
        let len = st.listing.len();
        if len == 0 {
            return WindowChange::Unchanged;
        }
        if window.generation != st.generation {
            return WindowChange::Indirect;
        }
        let range = window.start..window.start + window.rows.len();
        // Earlier published rows have no current snapshot after scrolling.
        let mut changed = WindowChange::Unchanged;
        let rel_path = |row| flea::bytename::text_path(st.listing.name(row));
        let touched = &delta.touched;
        let keys_lost = delta.touched_all || delta.kernel_overflow;
        let write_activity = keys_lost || !touched.is_empty() || delta.lost_touch.is_some();
        if window.any_changed && write_activity {
            return if all { WindowChange::Touched } else { WindowChange::Indirect };
        }
        if (keys_lost || !touched.is_empty())
            && window.outside(st, count).any(|row| keys_lost || touched.contains(rel_path(row).as_ref()))
        {
            changed = WindowChange::Touched;
        }
        let pending = |matches_row: &mut dyn FnMut(&Path, usize) -> bool| {
            any_pending_row(&st.asked, &st.thumb_replies, st.generation, matches_row)
        };
        if write_activity && pending(&mut |path, _| {
            keys_lost || path.strip_prefix(&st.base).is_ok_and(|rel| {
                touched.contains(rel) || delta.lost_touch.as_ref().is_some_and(|lost| rel.starts_with(&lost.dir))
            })
        }) {
            changed = WindowChange::Touched;
        }
        let rows = range.clone().zip(&window.rows).take_while(|(row, _)| *row < len);
        let empty_file = |shown: &meta::Meta| shown.size == 0 && shown.mode & meta::S_IFMT == libc::S_IFREG;
        let check_empty = write_activity && rows.clone().any(|(_, shown)| empty_file(shown) && shown.watch.is_some());
        let check_inodes = !delta.kernel_overflow && (delta.file_arrivals.seen() || check_empty);
        if check_inodes && let Some(session) = &mut st.search_session {
            session.row_cache.check_window_inodes();
        }
        if write_activity
            && st.search_session.as_ref().is_some_and(|session| session.row_cache.dirty_inode(st.generation))
        {
            return WindowChange::Indirect;
        }
        let empty_evicted = check_empty && st.search_session.as_mut()
            .is_some_and(|session| session.row_cache.take_empty_inode_evictions(st.generation));
        let ambiguous_arrival = !delta.kernel_overflow && delta.file_arrivals.may_link();
        let link = |m: &meta::Meta| m.mode & meta::S_IFMT == meta::S_IFLNK;
        let mut mounts = None;
        let direct_changed = |row, shown, rel: &Path, mounts: &mut _| {
            window.touch_requires_refresh(row, shown, delta.row_touches.get(rel).copied())
                || entry_changed(shown, &st.base.join(rel), mounts)
        };
        // A direct hit settles a full check before any unrelated entry needs a stat.
        if all && (changed == WindowChange::Touched
            || delta.lost_touch.as_ref().is_some_and(|lost| rows.clone().any(|(row, shown)| {
                window.touch_requires_refresh(row, shown, Some(lost.kind))
                    && (lost.kind == RowTouch::OwnWrite
                        || window.possible_alias(st, row, shown)
                        || rel_path(row).starts_with(&lost.dir))
            }))
            || !touched.is_empty() && rows.clone().any(|(row, shown)| {
                let rel = rel_path(row);
                touched.contains(rel.as_ref()) && direct_changed(row, shown, &rel, &mut mounts)
            }))
        {
            return WindowChange::Touched;
        }
        let mut checked_inodes = check_inodes;
        let mut inode_proven = |path: &Path, facts: RowWatchFacts| {
            let Some(session) = &mut st.search_session else { return false };
            let cache = &mut session.row_cache;
            if !checked_inodes {
                cache.check_window_inodes();
                checked_inodes = true;
            }
            !cache.dirty_inode(st.generation) && facts.watch.is_some()
                && cache.has_unchanged_inode_identity(st.generation, path, facts.dev, facts.ino)
        };
        // A temporary hard link can leave every observed link count at one.
        if ambiguous_arrival {
            let mut unproven = |row, facts: RowWatchFacts| {
                facts.nonempty_file() && !inode_proven(&st.listing.path(&st.base, row), facts)
            };
            if rows.clone().any(|(row, shown)| unproven(row, RowWatchFacts::from(shown)))
                || window.history.iter().any(|(&row, observed)| {
                    row < len && !range.contains(&row)
                        && matches!(observed, Observed::Stable(facts) if unproven(row, *facts))
                })
                || pending(&mut |path, row| window.facts(row).is_none_or(|facts| !inode_proven(path, facts)))
            {
                return WindowChange::Indirect;
            }
        }
        // Off-window aliases need the same continuous proof as visible hard links.
        if write_activity && !delta.kernel_overflow && window.any_alias
            && (window.history.iter().any(|(&row, observed)| {
                row < len && !range.contains(&row)
                    && matches!(observed, Observed::Stable(facts) if facts.may_have_alias()
                        && !inode_proven(&st.listing.path(&st.base, row), *facts))
            }) || pending(&mut |path, row| {
                row < len && !st.listing.is_dir(row) && match window.facts(row) {
                    Some(facts) => facts.may_have_alias() && !inode_proven(path, facts),
                    None => true,
                }
            }))
        {
            return WindowChange::Indirect;
        }
        for (row, shown) in rows {
            let rel = rel_path(row);
            if touched.contains(rel.as_ref()) {
                if !all && changed == WindowChange::Unchanged && direct_changed(row, shown, &rel, &mut mounts) {
                    changed = WindowChange::Touched;
                }
                continue;
            }
            let aliasable = !st.listing.is_dir(row);
            // An untracked row may have lost an earlier link count.
            if aliasable && !window.stable(row) && (keys_lost || delta.lost_touch.is_some()
                || window.any_alias || shown.watch.is_none_or(|watch| watch.links > 1))
            {
                return WindowChange::Indirect;
            }
            let Some(watch) = shown.watch else {
                // Cached remote rows are compared against the refreshed index.
                if all && shown.mode == 0 {
                    return WindowChange::Indirect;
                }
                continue;
            };
            let hard_link = aliasable && watch.links > 1;
            let compare_facts = all || link(shown) || hard_link;
            let check_empty_proof = empty_file(shown) && (empty_evicted || ambiguous_arrival);
            if compare_facts || check_empty_proof {
                let path = st.base.join(rel);
                if (compare_facts || !inode_proven(&path, RowWatchFacts::from(shown)))
                    && entry_changed(shown, &path, &mut mounts)
                {
                    return WindowChange::Indirect;
                }
                // Kernel overflow checks inode coverage for every nonempty file.
                if hard_link && write_activity && !delta.kernel_overflow
                    && shown.mode & meta::S_IFMT == libc::S_IFREG && shown.size != 0
                    && !inode_proven(&path, RowWatchFacts::from(shown))
                {
                    return WindowChange::Indirect;
                }
            }
        }
        if changed == WindowChange::Touched {
            return changed;
        }
        if window.rows.iter().any(link) {
            let mut current = window.rows.clone();
            // The bounded resolver only sets folder targets, so start each probe with a clean flag.
            for row in &mut current {
                row.target_is_dir = false;
                if let Some(watch) = &mut row.watch {
                    watch.target = None;
                }
            }
            windowreq::search_links::resolve(&st.base, &st.listing, window.start, &mut current);
            if window.rows.iter().zip(&current).any(|(old, new)| {
                old.target_is_dir != new.target_is_dir
                    || old.watch.and_then(|watch| watch.target) != new.watch.and_then(|watch| watch.target)
            }) {
                return WindowChange::Indirect;
            }
        }
        changed
    }

    fn touch_requires_refresh(&self, row: usize, shown: &meta::Meta, touch: Option<RowTouch>) -> bool {
        if !self.stable(row) {
            return true;
        }
        // The same inode, size and timestamps can describe different bytes after a write or rename.
        match touch {
            Some(RowTouch::Changed | RowTouch::OwnWrite) => true,
            Some(RowTouch::Close | RowTouch::Destination) => {
                shown.mode & meta::S_IFMT != libc::S_IFREG || shown.size != 0
            }
            None => false,
        }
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
