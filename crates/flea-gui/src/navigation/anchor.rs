//! Re-reading the open listing without moving the user off it: cursor, marks and view by filename.
use super::folder_state::Order;
use super::history::{join, select_match};
use crate::pane::Pane;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

#[path = "anchor_mark_merge.rs"]
mod mark_merge;
#[path = "anchor_preference.rs"]
mod preference;
#[cfg(test)]
pub(crate) use mark_merge::merge_work;
pub use preference::Preference;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Viewport {
    pub columns: usize,
    pub row_height: f32,
    pub origin: f32,
    pub scroll: f32,
    pub shown: Option<Rc<[usize]>>,
}

impl Viewport {
    pub fn offset(&self, index: usize) -> f32 {
        let view = self.shown.as_ref().map_or(index, |shown| {
            shown.iter().position(|&row| row == index).unwrap_or(0)
        });
        self.origin + (view / self.columns.max(1)) as f32 * self.row_height - self.scroll
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub index: usize,
    pub name: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SizeSort {
    pub listing: usize,
    pub order: Order,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Anchor {
    pub path: String,
    pub name: String,
    pub index: usize,
    pub start: usize,
    pub offset: f32,
    pub(crate) grid_offset: Option<f32>,
    pub select: bool,
    pub want_changed: bool,
    pub marks: Vec<Mark>,
    pub(super) landed_marks: Vec<usize>,
    pub had_marks: bool,
    pub lone: bool,
    pub need_paths: Option<Vec<usize>>,
    pub locate: Option<u64>,
    pub locate_done: bool,
    pub landed: bool,
    pub(super) size_sort: Option<SizeSort>,
    pub(super) all_selected: bool,
    pub(super) locate_cursor: Option<usize>,
}

// The listing row holding a name in the window the pane holds now.
pub fn index_of(pane: &Pane, name: &str) -> Option<usize> {
    if name.is_empty() {
        return None;
    }
    pane.held
        .rows
        .iter()
        .position(|row| row.name == name)
        .map(|at| pane.held.index_at(at))
}

pub fn cursor_name(pane: &Pane) -> String {
    pane.held
        .row(pane.cursor)
        .map(|row| row.name.clone())
        .unwrap_or_default()
}

impl Anchor {
    // Marks carry by file identity: each marked row's name is recorded and looked up again on landing.
    pub fn capture(pane: &Pane, selected: &[usize], select: bool, want_changed: bool) -> Self {
        Self::capture_rows(pane, selected, select, want_changed, false)
    }

    pub(crate) fn capture_size_sort(pane: &Pane, selected: &[usize], sort: SizeSort) -> Self {
        let all_selected = pane.held.total > 0 && selected.len() == pane.held.total;
        let mut anchor = Self::capture_rows(pane, selected, false, false, all_selected);
        anchor.size_sort = Some(sort);
        anchor
    }

    fn capture_rows(
        pane: &Pane,
        selected: &[usize],
        select: bool,
        want_changed: bool,
        all_selected: bool,
    ) -> Self {
        let marks = if all_selected {
            Vec::new()
        } else {
            selected
                .iter()
                .map(|&index| Mark {
                    index,
                    name: pane.held.row(index).map(|row| row.name.clone()),
                })
                .collect()
        };
        Self {
            path: pane.path().into(),
            name: cursor_name(pane),
            index: pane.cursor,
            start: pane.held.start,
            offset: pane.cursor as f32 * pane.row_height() - pane.scroll_y,
            grid_offset: None,
            select,
            want_changed,
            had_marks: !selected.is_empty(),
            lone: selected.len() == 1,
            marks,
            landed_marks: Vec::new(),
            need_paths: None,
            locate: None,
            locate_done: false,
            landed: false,
            size_sort: None,
            all_selected,
            locate_cursor: None,
        }
    }

    pub fn unnamed(&self) -> Vec<usize> {
        self.marks
            .iter()
            .filter(|mark| mark.name.is_none())
            .map(|mark| mark.index)
            .collect()
    }

    pub(super) fn size_paths(&self) -> Vec<usize> {
        let mut need = self.unnamed();
        if self.name.is_empty() && !need.contains(&self.index) {
            need.push(self.index);
        }
        need
    }

    pub(super) fn refresh_size_targets(&mut self, pane: &Pane, selected: &[usize]) {
        let all_selected = pane.held.total > 0 && selected.len() == pane.held.total;
        if pane.cursor == self.index
            && all_selected == self.all_selected
            && (all_selected
                || selected
                    .iter()
                    .copied()
                    .eq(self.marks.iter().map(|mark| mark.index)))
        {
            return;
        }
        let mut known: HashMap<_, _> = self
            .marks
            .drain(..)
            .filter_map(|mark| mark.name.map(|name| (mark.index, name)))
            .collect();
        if !self.name.is_empty() {
            known.insert(self.index, std::mem::take(&mut self.name));
        }
        let mut live = Self::capture_rows(pane, selected, false, false, all_selected);
        if live.name.is_empty() {
            live.name = known.get(&live.index).cloned().unwrap_or_default();
        }
        for mark in &mut live.marks {
            if mark.name.is_none() {
                mark.name = known.remove(&mark.index);
            }
        }
        live.size_sort = self.size_sort;
        *self = live;
    }

    // The batched paths answer fills the names outside the held window before the re-list.
    pub fn fill_paths(&mut self, paths: &[String]) {
        let need = self.need_paths.take().unwrap_or_default();
        let prefix = self.path.trim_end_matches('/');
        let names: HashMap<_, _> = need
            .into_iter()
            .zip(paths)
            .filter_map(|(index, path)| {
                // The backend joins outline rows to this same listing base.
                let name = path
                    .strip_prefix(prefix)
                    .and_then(|rest| rest.strip_prefix('/'))
                    .unwrap_or_else(|| path.rsplit('/').next().unwrap_or(path));
                (!name.is_empty()).then_some((index, name))
            })
            .collect();
        if self.size_sort.is_some() {
            if let Some(&name) = names.get(&self.index) {
                self.name = name.to_owned();
            }
        }
        for mark in &mut self.marks {
            if mark.name.is_none() {
                mark.name = names.get(&mark.index).map(|name| (*name).to_owned());
            }
        }
    }

    pub fn target(&self) -> Option<String> {
        (!self.name.is_empty()).then(|| join(&self.path, &self.name))
    }

    fn sweep(&mut self, pane: &Pane, selected: &mut Vec<usize>) {
        if self.marks.is_empty() {
            return;
        }
        let indices: HashMap<_, _> = pane
            .held
            .rows
            .iter()
            .enumerate()
            .map(|(at, row)| (row.name.as_str(), pane.held.index_at(at)))
            .collect();
        let mut landed = HashSet::new();
        self.marks.retain(|mark| match mark.name.as_deref() {
            Some(name) => match indices.get(name) {
                Some(&index) => {
                    landed.insert(index);
                    false
                }
                None => true,
            },
            None => false,
        });
        let newly_landed = pane.held.rows.iter().enumerate().filter_map(|(at, _)| {
            let index = pane.held.index_at(at);
            landed.contains(&index).then_some(index)
        });
        if self.size_sort.is_some() && self.locate.is_some() {
            self.lone &= *selected == self.landed_marks;
            mark_merge::merge(selected, newly_landed.clone());
        }
        mark_merge::merge(&mut self.landed_marks, newly_landed);
    }

    pub fn land(&mut self, pane: &mut Pane, index: usize) {
        pane.cursor = index.min(pane.held.total.saturating_sub(1));
        let y = pane.cursor as f32 * pane.row_height() - self.offset;
        pane.scroll_to(y);
        pane.requests.initial_first = Some((pane.scroll_y / pane.row_height()).floor() as usize);
        self.landed = true;
    }

    // The one take: marks land once, on the same files; a gone file stays gone.
    pub fn finish(&mut self, selected: &mut Vec<usize>) {
        self.marks.clear();
        if !self.had_marks {
            return;
        }
        selected.clear();
        selected.append(&mut self.landed_marks);
        // Anchor.js finishAnchor: a lone mark comes back lone, so a plain move still carries it.
        self.lone = self.lone && selected.len() == 1;
    }

    // Runs on the landing; returns the locate batch still owed, or None when the anchor resolved.
    pub fn apply(&mut self, pane: &mut Pane, selected: &mut Vec<usize>) -> Option<Vec<String>> {
        let at = index_of(pane, &self.name);
        let total = pane.held.total;
        if total > 0 {
            self.land(pane, at.unwrap_or(self.index));
        }
        if self.all_selected {
            selected.clear();
            selected.extend(0..total);
            self.lone &= selected.len() == 1;
        } else {
            self.sweep(pane, selected);
        }
        if self.locate.is_some() {
            return None;
        }
        let mut paths: Vec<String> = self
            .marks
            .iter()
            .filter_map(|mark| mark.name.as_deref())
            .map(|name| join(&self.path, name))
            .collect();
        if self.size_sort.is_some() && at.is_none() && total > 0 {
            if let Some(target) = self.target() {
                if !paths.contains(&target) {
                    paths.push(target);
                }
                self.locate_cursor = Some(pane.cursor);
            }
        }
        if !paths.is_empty() {
            if self.size_sort.is_some() && !self.all_selected {
                selected.clone_from(&self.landed_marks);
            }
            return Some(paths);
        }
        if self.select && total > 0 {
            selected.clear();
            selected.push(pane.cursor);
        }
        if !self.all_selected {
            self.finish(selected);
        }
        None
    }

    // The batched locate answer: rows outside the held window join kept, the gone stay gone.
    pub fn located(
        &mut self,
        pane: &mut Pane,
        matches: &[(String, usize)],
        selected: &mut Vec<usize>,
        band_marks: Option<(&mut Vec<usize>, &mut bool, bool)>,
    ) {
        self.locate_done = true;
        let cursor = (self.locate_cursor == Some(pane.cursor))
            .then(|| self.target())
            .flatten();
        if let Some((_, at)) =
            cursor.and_then(|path| matches.iter().find(|(name, _)| *name == path))
        {
            self.land(pane, *at);
        }
        let pending: HashSet<_> = self
            .marks
            .drain(..)
            .filter_map(|mark| mark.name.map(|name| join(&self.path, &name)))
            .collect();
        let located = matches
            .iter()
            .filter(|(path, index)| *index < pane.held.total && pending.contains(path))
            .map(|(_, index)| *index);
        if self.size_sort.is_some() {
            if let Some((before, before_lone, replacing)) = band_marks {
                if *before == self.landed_marks {
                    *before_lone = self.lone;
                }
                mark_merge::merge(before, located.clone());
                *before_lone &= before.len() == 1;
                if replacing {
                    self.lone = false;
                    return;
                }
            }
            self.lone &= *selected == self.landed_marks;
            mark_merge::merge(selected, located);
            self.lone &= selected.len() == 1;
        } else {
            mark_merge::merge(&mut self.landed_marks, located);
            let Some((before, before_lone, replacing)) = band_marks else {
                self.finish(selected);
                return;
            };
            if before.is_empty() {
                *before_lone = self.lone;
            }
            mark_merge::merge(before, self.landed_marks.iter().copied());
            *before_lone &= before.len() == 1;
            if replacing {
                self.lone = false;
                return;
            }
            let was_empty = selected.is_empty();
            mark_merge::merge(selected, self.landed_marks.drain(..));
            self.lone &= was_empty && selected.len() == 1;
        }
    }
}

// The deep target a listing names: a match takes the cursor and a lone selection.
pub fn apply_select(pane: &mut Pane, target: &str, selected: &mut Vec<usize>) -> bool {
    let path = pane.path().to_owned();
    let names = pane.held.rows.iter().map(|row| row.name.as_str());
    let Some(at) = select_match(names, target, &path) else {
        return false;
    };
    pane.cursor = pane.held.index_at(at);
    // Nav.js applyPendingSelect lands through setCursor, which keeps ScrollOff's three rows of context (EY-363).
    pane.reveal_cursor_keeping(3);
    pane.requests.initial_first = Some((pane.scroll_y / pane.row_height()).floor() as usize);
    selected.clear();
    selected.push(pane.cursor);
    true
}
