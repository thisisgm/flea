//! Inline tag display-name editing and reset-to-default inside Settings > Places (#340).
use super::{geometry, Panel};
use flea::ui_logic_rail_places::{tagnames, tags};
use flea::ui_logic_settings_pages::rows::Kind;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagEdit {
    pub slot: &'static str,
    pub index: usize,
    pub draft: String,
    pub error: Option<String>,
}

impl Panel {
    pub fn editing_tag(&self) -> bool {
        self.tag_edit.is_some()
    }

    pub fn tag_draft(&self) -> Option<&str> {
        self.tag_edit.as_ref().map(|edit| edit.draft.as_str())
    }

    pub fn tag_error(&self, slot_index: usize) -> Option<&str> {
        if let Some(edit) = self.tag_edit.as_ref()
            && edit.index == slot_index
            && edit.error.is_some()
        {
            return edit.error.as_deref();
        }
        self.tag_notice
            .as_ref()
            .filter(|(index, _)| *index == slot_index)
            .map(|(_, message)| message.as_str())
    }

    pub fn take_tag_notice(&mut self) -> Option<String> {
        self.tag_notice.take().map(|(_, message)| message)
    }

    pub(super) fn adjust_tag_heights(&self, heights: &mut [f32]) {
        if self.tag_edit.as_ref().is_none_or(|e| e.error.is_none()) && self.tag_notice.is_none() {
            return;
        }
        let extra = self.scale.of(geometry::HINT_LINE) + self.scale.of(4.);
        for (row, height) in self.rows.iter().zip(heights.iter_mut()) {
            if row.kind == Kind::TagName && self.tag_error(row.index).is_some() {
                *height += extra;
            }
        }
    }

    pub fn begin_tag_edit(&mut self, row_index: usize) {
        if let Some(row) = self.rows.get(row_index)
            && row.kind == Kind::TagName
            && self
                .tag_edit
                .as_ref()
                .is_some_and(|edit| edit.index == row.index)
        {
            return;
        }
        self.tag_notice = None;
        self.commit_other_tag_edit(row_index);
        let Some(row) = self.rows.get(row_index) else {
            return;
        };
        if row.kind != Kind::TagName {
            return;
        }
        let Some(&slot) = tagnames::SLOTS.get(row.index) else {
            return;
        };
        let draft = row.value.resolve(&self.catalog);
        self.side = super::Side::Pane;
        self.cursor = row_index;
        self.tag_edit = Some(TagEdit {
            slot,
            index: row.index,
            draft,
            error: None,
        });
        self.bump_generation();
        self.reveal();
    }

    pub fn tag_draft_changed(&mut self, text: String) {
        if let Some(edit) = self.tag_edit.as_mut() {
            edit.draft = text;
            let cleared = edit.error.take().is_some() || self.tag_notice.take().is_some();
            if cleared {
                self.bump_generation();
                self.reveal();
            }
        }
    }

    pub fn cancel_tag_edit(&mut self) {
        let had_edit = self.tag_edit.take().is_some();
        let had_notice = self.tag_notice.take().is_some();
        if had_edit || had_notice {
            self.bump_generation();
            self.reveal();
        }
    }

    /// Commits the open tag edit on Enter; keeps the draft open with an inline error on name conflict.
    pub fn commit_tag_edit(&mut self) -> bool {
        let Some((slot, index, draft)) = self
            .tag_edit
            .as_ref()
            .map(|edit| (edit.slot, edit.index, edit.draft.clone()))
        else {
            return true;
        };
        let clean = tagnames::sanitize_name(&draft);
        let default_label = tags::NAMES
            .get(index)
            .map(|name| self.catalog.tr(tags::label_key(name)))
            .unwrap_or_default();
        let stored = if clean.is_empty() || clean == default_label {
            ""
        } else {
            &clean
        };
        let custom = tagnames::custom_names(self.store.document());
        if tagnames::name_conflicts(index, stored, &custom, &self.catalog) {
            let message = self.catalog.tr_args("jobs.rename.exists", &[&clean]);
            if let Some(edit) = self.tag_edit.as_mut() {
                edit.error = Some(message);
            }
            self.tag_notice = None;
            self.bump_generation();
            self.reveal();
            return false;
        }
        self.tag_edit = None;
        self.tag_notice = None;
        let current = custom[index].clone().unwrap_or_default();
        if current != stored {
            let patch = tagnames::patch_slot(slot, stored);
            self.write(&patch);
        } else {
            self.bump_generation();
        }
        true
    }

    /// Settles an open tag edit when focus leaves the row: commits valid names, or cancels conflicts with a notice.
    pub fn leave_tag_edit(&mut self) {
        if self.tag_edit.is_none() {
            return;
        }
        if !self.commit_tag_edit()
            && let Some(edit) = self.tag_edit.take()
        {
            self.tag_notice = edit.error.map(|message| (edit.index, message));
            self.bump_generation();
            self.reveal();
        }
    }

    pub fn reset_tag_name(&mut self, slot_index: usize) {
        let Some(&slot) = tagnames::SLOTS.get(slot_index) else {
            return;
        };
        if self
            .tag_edit
            .as_ref()
            .is_some_and(|edit| edit.index == slot_index)
        {
            self.tag_edit = None;
        }
        self.tag_notice = None;
        let patch = tagnames::patch_slot(slot, "");
        self.write(&patch);
    }

    pub(in crate::g2::settings_pages) fn commit_other_tag_edit(&mut self, index: usize) {
        let same = self.tag_edit.as_ref().is_some_and(|edit| {
            self.rows
                .get(index)
                .is_some_and(|row| row.kind == Kind::TagName && edit.index == row.index)
        });
        if self.tag_edit.is_some() && !same {
            self.leave_tag_edit();
        }
    }
}
