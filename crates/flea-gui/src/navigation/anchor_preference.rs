use super::{cursor_name, index_of};
use crate::pane::Pane;

// A preference re-list keeps cursor and marks by name; a mark outside the window clears them whole.
#[derive(Clone, Debug, PartialEq)]
pub struct Preference {
    pub path: String,
    pub name: String,
    pub index: usize,
    pub start: usize,
    pub selected: Vec<String>,
}

impl Preference {
    pub fn capture(pane: &Pane, selected: &[usize]) -> Self {
        let names: Option<Vec<String>> = selected
            .iter()
            .map(|&index| pane.held.row(index).map(|row| row.name.clone()))
            .collect();
        Self {
            path: pane.path().into(),
            name: cursor_name(pane),
            index: pane.cursor,
            start: pane.held.start,
            selected: names.unwrap_or_default(),
        }
    }

    pub fn apply(&self, pane: &mut Pane, selected: &mut Vec<usize>) {
        let total = pane.held.total;
        let cursor =
            index_of(pane, &self.name).or_else(|| (total > 0).then(|| self.index.min(total - 1)));
        let marks: Vec<usize> = self
            .selected
            .iter()
            .filter_map(|name| index_of(pane, name))
            .collect();
        if let Some(cursor) = cursor {
            pane.cursor = cursor;
            pane.reveal_cursor();
        }
        selected.clear();
        selected.extend(marks);
        selected.sort_unstable();
        selected.dedup();
    }
}
