// Contiguous primary span plus sparse extra-span row membership with fallible growth.
use super::{Blocks, Refusal, EMPTY};

impl Blocks {
    fn span(&self, dir: u32) -> (u32, u32) {
        if dir == EMPTY {
            self.root
        } else {
            let dir = &self.dirs[dir as usize];
            (dir.start, dir.end)
        }
    }

    fn set_span(&mut self, dir: u32, span: (u32, u32)) {
        if dir == EMPTY {
            self.root = span;
        } else {
            let dir = &mut self.dirs[dir as usize];
            (dir.start, dir.end) = span;
        }
    }

    fn take_extra(&mut self, dir: u32, prune_empty: bool) -> (u32, u32) {
        let Some(spans) = self.extra.get_mut(&dir) else {
            return (0, 0);
        };
        let next = spans.pop().unwrap_or((0, 0));
        if prune_empty && spans.is_empty() {
            self.extra.remove(&dir);
        }
        next
    }

    fn reserve_extra_vec(
        &mut self,
        dir: u32,
        cap: usize,
    ) -> Result<Option<Vec<(u32, u32)>>, Refusal> {
        if let Some(spans) = self.extra.get_mut(&dir) {
            spans.try_reserve(cap).map_err(|_| "allocation")?;
            return Ok(None);
        }
        let mut spans = Vec::new();
        spans.try_reserve(cap).map_err(|_| "allocation")?;
        Ok(Some(spans))
    }

    fn push_extra_reserved(
        &mut self,
        dir: u32,
        span: (u32, u32),
        spare: &mut Option<Vec<(u32, u32)>>,
    ) {
        if let Some(spans) = self.extra.get_mut(&dir) {
            spans.push(span);
        } else if let Some(mut spans) = spare.take() {
            spans.push(span);
            self.extra.insert(dir, spans);
        } else {
            debug_assert!(false, "extra span dropped without reservation");
        }
    }

    fn add_row_in_place(&mut self, dir: u32, row: u32) -> bool {
        let (start, end) = self.span(dir);
        if start == end {
            self.set_span(dir, (row, row + 1));
            return true;
        }
        if row == end {
            self.set_span(dir, (start, end + 1));
            return true;
        }
        if row + 1 == start {
            self.set_span(dir, (row, end));
            return true;
        }
        if let Some(spans) = self.extra.get_mut(&dir) {
            if let Some((ls, le)) = spans.last_mut() {
                if row == *le {
                    *le += 1;
                    return true;
                }
                if row + 1 == *ls {
                    *ls = row;
                    return true;
                }
            }
        }
        false
    }

    fn add_row_reserved(&mut self, dir: u32, row: u32, spare: &mut Option<Vec<(u32, u32)>>) {
        if self.add_row_in_place(dir, row) {
            return;
        }
        self.push_extra_reserved(dir, (row, row + 1), spare);
    }

    pub(crate) fn add_row(&mut self, dir: u32, row: u32) -> Result<(), Refusal> {
        if self.add_row_in_place(dir, row) {
            return Ok(());
        }
        if !self.extra.contains_key(&dir) {
            self.extra.try_reserve(1).map_err(|_| "allocation")?;
        }
        let mut spare = self.reserve_extra_vec(dir, 1)?;
        self.push_extra_reserved(dir, (row, row + 1), &mut spare);
        Ok(())
    }

    #[allow(dead_code)] // The review-fb1-allocation target includes this module directly.
    pub(crate) fn add_row_range(&mut self, dir: u32, start: u32, end: u32) -> Result<(), Refusal> {
        if start >= end {
            return Ok(());
        }
        let (cur_start, cur_end) = self.span(dir);
        if cur_start == cur_end {
            self.set_span(dir, (start, end));
            return Ok(());
        }
        if start == cur_end {
            self.set_span(dir, (cur_start, end));
            return Ok(());
        }
        if end == cur_start {
            self.set_span(dir, (start, cur_end));
            return Ok(());
        }
        if let Some(spans) = self.extra.get_mut(&dir) {
            if let Some((ls, le)) = spans.last_mut() {
                if start == *le {
                    *le = end;
                    return Ok(());
                }
                if end == *ls {
                    *ls = start;
                    return Ok(());
                }
            }
        }
        if !self.extra.contains_key(&dir) {
            self.extra.try_reserve(1).map_err(|_| "allocation")?;
        }
        let mut spare = self.reserve_extra_vec(dir, 1)?;
        self.push_extra_reserved(dir, (start, end), &mut spare);
        Ok(())
    }

    fn span_splits(&self, dir: u32, row: u32) -> bool {
        let (start, end) = self.span(dir);
        if start <= row && row < end {
            return start < row && row + 1 < end;
        }
        self.extra
            .get(&dir)
            .is_some_and(|spans| spans.iter().any(|&(s, e)| s < row && row + 1 < e))
    }

    fn move_needs_extra(&self, dir: u32, from: u32, to: u32) -> bool {
        let (start, end) = self.span(dir);
        if start == from && from + 1 == end {
            false
        } else if from + 1 == end {
            to + 1 != start
        } else if from == start {
            to != end
        } else {
            true
        }
    }

    fn remove_row_inner(
        &mut self,
        dir: u32,
        row: u32,
        prune_empty: bool,
        spare: &mut Option<Vec<(u32, u32)>>,
    ) {
        let (start, end) = self.span(dir);
        if start <= row && row < end {
            if row + 1 == end {
                let next = if start == row {
                    self.take_extra(dir, prune_empty)
                } else {
                    (start, row)
                };
                self.set_span(dir, next);
            } else if row == start {
                self.set_span(dir, (start + 1, end));
            } else {
                self.set_span(dir, (start, row));
                self.push_extra_reserved(dir, (row + 1, end), spare);
            }
            return;
        }
        let Some(spans) = self.extra.get_mut(&dir) else {
            debug_assert!(false, "removed row missing from directory spans");
            return;
        };
        let Some(at) = spans.iter().position(|&(s, e)| s <= row && row < e) else {
            debug_assert!(false, "removed row missing from directory extra spans");
            return;
        };
        let (s, e) = spans[at];
        if s == row && row + 1 == e {
            spans.swap_remove(at);
            if prune_empty && spans.is_empty() {
                self.extra.remove(&dir);
            }
        } else if row + 1 == e {
            spans[at] = (s, row);
        } else if row == s {
            spans[at] = (row + 1, e);
        } else {
            spans[at] = (s, row);
            spans.push((row + 1, e));
        }
    }

    pub(crate) fn remove_row(&mut self, dir: u32, row: u32) -> Result<(), Refusal> {
        let mut spare = if self.span_splits(dir, row) {
            if !self.extra.contains_key(&dir) {
                self.extra.try_reserve(1).map_err(|_| "allocation")?;
            }
            self.reserve_extra_vec(dir, 1)?
        } else {
            None
        };
        self.remove_row_inner(dir, row, true, &mut spare);
        Ok(())
    }

    // Reserve every possible map/vec slot up front so cross-directory swap-remove never partially mutates on OOM.
    pub(crate) fn swap_remove_row(
        &mut self,
        parent: u32,
        at: u32,
        last_parent: u32,
        last: u32,
    ) -> Result<(), Refusal> {
        debug_assert_ne!(parent, last_parent);
        let parent_splits = self.span_splits(parent, at);
        let last_extra =
            self.extra.contains_key(&last_parent) || self.move_needs_extra(last_parent, last, at);
        let new_keys = usize::from(parent_splits && !self.extra.contains_key(&parent))
            + usize::from(last_extra && !self.extra.contains_key(&last_parent));
        if new_keys > 0 {
            self.extra.try_reserve(new_keys).map_err(|_| "allocation")?;
        }
        let mut spare_parent = if parent_splits {
            self.reserve_extra_vec(parent, 1)?
        } else {
            None
        };
        let mut spare_last = if last_extra {
            self.reserve_extra_vec(last_parent, 2)?
        } else {
            None
        };
        self.remove_row_inner(parent, at, true, &mut spare_parent);
        self.remove_row_inner(last_parent, last, false, &mut spare_last);
        self.add_row_reserved(last_parent, at, &mut spare_last);
        if self.extra.get(&last_parent).is_some_and(Vec::is_empty) {
            self.extra.remove(&last_parent);
        }
        Ok(())
    }

    pub(crate) fn first_row(&self, dir: u32) -> Option<u32> {
        let (start, end) = self.span(dir);
        (start < end).then_some(start)
    }

    pub(crate) fn dir_rows(&self, dir: u32) -> impl Iterator<Item = u32> + '_ {
        let (start, end) = self.span(dir);
        let extra = self.extra.get(&dir).map_or(&[][..], Vec::as_slice);
        (start..end).chain(extra.iter().flat_map(|&(s, e)| s..e))
    }

    pub(crate) fn dir_spans_desc(&self, dir: u32) -> Result<Vec<(u32, u32)>, Refusal> {
        let (start, end) = self.span(dir);
        if start == end {
            return Ok(Vec::new());
        }
        let extra = self.extra.get(&dir).map_or(&[][..], Vec::as_slice);
        let mut spans = Vec::new();
        spans
            .try_reserve(1 + extra.len())
            .map_err(|_| "allocation")?;
        spans.push((start, end));
        spans.extend_from_slice(extra);
        spans.sort_unstable_by_key(|a| std::cmp::Reverse(a.0));
        Ok(spans)
    }
}
