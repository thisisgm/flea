//! List preview folder facts come from the row, cached recursive sizes and optional metadata.
use super::{facts, Frame, Kind, SelectionPreview, Subject};
use crate::list::Palette;
use flea::{i18n::I18n, ui_logic_preview_core::photo::permissions};
use gpui::{div, prelude::*, Context, Div, Window};

pub(crate) fn folder_facts(frame: &Frame, catalog: &I18n) -> Vec<(String, String)> {
    let row = &frame.subject.row;
    [
        (
            "preview.fact.size",
            row.inline.map(|size| facts::size(catalog, size)),
        ),
        (
            "preview.fact.modified",
            Some(facts::date(catalog, row.mtime)),
        ),
        (
            "preview.fact.mode",
            row.real_modes.then(|| permissions(row.mode)),
        ),
        (
            "preview.fact.owner",
            frame.facts.as_ref().map(|meta| meta.owner.clone()),
        ),
    ]
    .into_iter()
    .filter_map(|(key, value)| Some((catalog.tr(key), value.filter(|s| !s.is_empty())?)))
    .collect()
}

impl SelectionPreview {
    pub(super) fn follow_folder(
        &mut self,
        subject: Option<Subject>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(folder) = subject.as_ref() {
            let active = self.pending.as_mut().or(self.drawn.as_mut());
            if let Some(frame) = active.filter(|frame| {
                frame.kind == Kind::Folder
                    && frame.subject.listing == folder.listing
                    && frame.subject.directory == folder.directory
                    && frame.subject.index == folder.index
                    && frame.subject.row.name == folder.row.name
            }) {
                frame.subject.row.inline = folder.row.inline;
            }
        }
        self.follow(subject, false, false, window, cx);
    }

    pub(super) fn empty_list_preview(&self, palette: &Palette) -> Div {
        div()
            .debug_selector(|| "list-preview-empty".into())
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_color(palette.muted)
            .child(self.catalog.tr("preview.no_selection"))
    }
}
