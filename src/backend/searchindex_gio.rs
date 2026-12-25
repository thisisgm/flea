// Side table for GVFS row metadata from gio list; stays empty and unallocated for local walks.
use super::super::searchread::{Directory, GioStat};
use super::{Index, Refusal};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;

pub(crate) type GioRow = (usize, GioStat, bool, String);

#[derive(Default)]
pub(crate) struct GioTable {
    stats: HashMap<(u32, u32), GioStat>,
    targets: HashMap<(u32, u32), String>,
}

impl GioTable {
    pub(crate) fn insert(&mut self, parent: u32, name: u32, stat: GioStat, target: &str) -> bool {
        if self.stats.try_reserve(1).is_err() {
            return false;
        }
        let stat_changed = self.stats.insert((parent, name), stat) != Some(stat);
        let target_changed = if target.is_empty() {
            self.targets.remove(&(parent, name)).is_some()
        } else if self.targets.try_reserve(1).is_ok() {
            self.targets
                .insert((parent, name), target.to_string())
                .as_deref()
                != Some(target)
        } else {
            false
        };
        stat_changed || target_changed
    }

    pub(crate) fn remove(&mut self, parent: u32, name: u32) {
        if !self.stats.is_empty() {
            self.stats.remove(&(parent, name));
            self.targets.remove(&(parent, name));
        }
    }
}

impl Index {
    pub(in crate::backend) fn push_directory_read(
        &mut self,
        path: &OsStr,
        read: &Directory,
        hidden: bool,
    ) -> bool {
        if !read.has_gio() {
            return self.push_entries(path, read.visible_entries(hidden));
        }
        let result = (|| {
            let parent = self.parent(path.as_bytes())?;
            for (name, flags, stat, target) in read.visible_entries_gio(hidden) {
                if self.includes(name.as_bytes(), flags) {
                    let before = self.rows.len();
                    self.push_name(parent, name.as_bytes(), flags)?;
                    if self.rows.len() > before
                        && let Some(stat) = stat
                    {
                        let e = self.rows[before];
                        self.gio.insert(e.parent(), e.name, stat, target);
                    }
                }
            }
            Ok::<(), Refusal>(())
        })();
        if let Err(reason) = result {
            self.mark_partial(reason);
            return false;
        }
        true
    }

    pub(super) fn carry_gio_row(&self, old_row: usize, next: &mut Index) {
        if let Some((stat, _, target)) = self.gio_for_row(old_row)
            && let Some(new_entry) = next.rows.last()
        {
            next.gio
                .insert(new_entry.parent(), new_entry.name, stat, &target);
        }
    }

    pub(crate) fn gio_for_row(&self, row: usize) -> Option<(GioStat, bool, String)> {
        let entry = (!self.gio.stats.is_empty())
            .then(|| self.rows.get(row))
            .flatten()?;
        let key = (entry.parent(), entry.name);
        let stat = *self.gio.stats.get(&key)?;
        let target = self.gio.targets.get(&key).cloned().unwrap_or_default();
        Some((stat, entry.flags().is_symlink(), target))
    }

    pub(crate) fn gio_rows(&self, hits: &[(i32, u32)]) -> Vec<GioRow> {
        if self.gio.stats.is_empty() {
            return Vec::new();
        }
        hits.iter()
            .enumerate()
            .filter_map(|(i, &(_, row))| {
                self.gio_for_row(row as usize)
                    .map(|(s, link, t)| (i, s, link, t))
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "searchindex_gio_tests.rs"]
mod tests;
