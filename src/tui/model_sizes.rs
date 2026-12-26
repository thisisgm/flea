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
        let mut request = vec![
            ("c", word("dirsize")),
            (
                "rows",
                Json::Arr(rows.iter().map(|row| number(*row)).collect()),
            ),
        ];
        if self.folder_items {
            request.push(("mode", word("items")));
            request.push(("hidden", Json::Bool(self.hidden)));
        }
        wire.send(request)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::{render::frame_tests::entry, wire::{echo_wire, finish, sort_tests::{drain, requests}, text}};

    #[test]
    fn item_mode_requests_visible_child_counts_and_displays_them() {
        let settings = crate::jsondoc::parse(r#"{"folderSize":"items","hidden":true}"#).unwrap();
        let mut model = Model::new("/fixture".into(), &settings);
        model.disk_path = model.path.clone();
        model.rows.insert(0, entry("folder", true, 4096));
        model.rows.insert(1, entry("file", false, 3000));
        model.total = 2;
        model.hidden = true;
        let (mut wire, reader) = echo_wire();
        let now = Instant::now();
        model.request_sizes(&mut wire, now).unwrap();
        model.request_sizes(&mut wire, now + FOLDER_SIZE_SETTLE).unwrap();
        let sent = drain(&mut wire);
        let probes = requests(&sent, "dirsize");
        assert_eq!(probes.len(), 1);
        assert_eq!(text(probes[0], "mode"), "items");
        assert_eq!(probes[0].get("hidden"), Some(&Json::Bool(true)));
        assert_eq!(probes[0].get("rows"), Some(&Json::Arr(vec![number(0)])));
        assert!(model.row_size(0, &model.rows[&0]).is_empty());
        for reply in [r#"{"t":"dirsized","row":0,"bytes":3000}"#, r#"{"t":"dirsized","row":0,"items":1}"#] {
            model.receive(crate::jsondoc::parse(reply).unwrap(), &mut wire).unwrap();
        }
        assert_eq!(model.row_size(0, &model.rows[&0]), "1 item");
        assert_eq!(model.row_size(1, &model.rows[&1]), "3.0 kB");
        finish(wire, reader);
    }
}
