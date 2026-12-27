//! Listing-bound identities for marks whose metadata is outside the viewport.
use super::{Model, Row};
use crate::jsondoc::Json;
use std::borrow::Cow;

pub(in crate::tui) struct Mark {
    pub path: String,
    pub directory: bool,
    pub(super) operable: bool,
}

impl Mark {
    pub(super) fn parse(value: &Json) -> Option<Self> {
        let path = value.get("path")?.as_str()?;
        let exact = flea::bytename::text_path(path);
        let bytes = exact.as_os_str().as_encoded_bytes();
        if bytes.contains(&0)
            || bytes.split(|&b| b == b'/').any(|part| matches!(part, b"" | b"." | b".."))
        {
            return None;
        }
        Some(Self {
            path: path.into(),
            directory: value.get("directory")?.as_bool()?,
            operable: value.get("operable")?.as_bool()?,
        })
    }
}

impl Model {
    pub(in crate::tui) fn target_row(&self, index: usize) -> Option<Cow<'_, Row>> {
        if let Some(row) = self.selected_rows.get(&index).or_else(|| self.rows.get(&index)) {
            return Some(Cow::Borrowed(row));
        }
        let mark = self.find.marks.get(&index).filter(|_| self.selected.contains(&index))?;
        Some(Cow::Owned(Row { name: mark.path.clone(), directory: mark.directory, ..Row::default() }))
    }

    pub(in crate::tui) fn remember_visible_selection(&mut self) {
        for (&index, row) in self.rows.iter().filter(|(i, _)| self.selected.contains(*i)) {
            self.selected_rows.insert(index, row.clone());
            if let Some(hit) = self.find.matches.get(&index).filter(|hit| hit.path == row.name) {
                self.find.marks.insert(index, Mark {
                    path: hit.path.clone(),
                    directory: row.directory,
                    operable: hit.operable,
                });
            }
        }
    }
}
