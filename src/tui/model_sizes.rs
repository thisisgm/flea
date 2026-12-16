use super::{Json, Model};
use crate::tui::wire::{number, word, Wire};
use std::{
    io,
    time::{Duration, Instant},
};

const FOLDER_SIZE_SETTLE: Duration = Duration::from_millis(120);

impl Model {
    pub fn request_sizes(&mut self, wire: &mut Wire, now: Instant) -> io::Result<()> {
        if self.pending.is_none()
            && self.search.is_empty()
            && self.fs_requested.as_ref() != Some(&self.path)
        {
            wire.send(vec![("c", word("fsinfo"))])?;
            self.fs_requested = Some(self.path.clone());
        }
        let view = (
            self.path.clone(),
            self.top,
            self.height,
            self.filter.clone(),
        );
        if self.pending.is_some() || self.searching || view != self.size_view {
            if !self.size_pending.is_empty() {
                wire.send(vec![("c", word("dirsizecancel"))])?;
            }
            self.size_pending.clear();
            self.size_view = view;
            self.size_at = now;
            let visible = self.visible();
            self.folder_sizes.retain(|index, _| visible.contains(index));
        }
        if !self.can_request_sizes() || now < self.size_at + FOLDER_SIZE_SETTLE {
            return Ok(());
        }
        let rows: Vec<_> = self.size_candidates().collect();
        if rows.is_empty() {
            return Ok(());
        }
        wire.send(vec![
            ("c", word("dirsize")),
            (
                "rows",
                Json::Arr(rows.iter().map(|row| number(*row)).collect()),
            ),
        ])?;
        self.size_pending.extend(rows);
        Ok(())
    }
    fn can_request_sizes(&self) -> bool {
        self.pending.is_none()
            && !self.searching
            && self.prompts.trash.is_none()
            && self.disk_path == self.path
            && !crate::backend::extclass::refuses_folder_sizes(&self.disk_class)
    }
    fn size_candidates(&self) -> impl Iterator<Item = usize> + '_ {
        self.visible().into_iter().filter(|index| {
            self.rows.get(index).is_some_and(|row| row.directory)
                && !self.folder_sizes.contains_key(index)
                && !self.size_pending.contains(index)
        })
    }
    pub(in crate::tui) fn size_deadline(&self, prepared: Instant) -> Option<Instant> {
        let deadline = self.size_at + FOLDER_SIZE_SETTLE;
        (prepared < deadline && self.can_request_sizes() && self.size_candidates().next().is_some())
            .then_some(deadline)
    }
}
