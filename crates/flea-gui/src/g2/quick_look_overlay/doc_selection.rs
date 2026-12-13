use super::{Doc, View};
use crate::g2::doc_preview::selection::input::select_office_text;
use gpui::{App, Window};

impl Doc {
    pub(crate) fn select_all_text(&self, window: &mut Window, cx: &mut App) {
        match &self.view {
            View::Code(view) => view.update(cx, |view, cx| view.select_all_text(window, cx)),
            View::Markdown(view) => view.update(cx, |view, cx| view.select_all_text(window, cx)),
            View::Table(view) => view.update(cx, |view, cx| view.select_all_text(window, cx)),
            View::Archive(view) => view.update(cx, |view, cx| view.select_all_text(window, cx)),
            View::Font(view) => view.update(cx, |view, cx| view.select_all_text(window, cx)),
            View::Pdf(view) => view.update(cx, |view, cx| view.select_all_text(window, cx)),
            View::Office(view) => select_office_text(view, window, cx),
            View::Html(view) => {
                let view = view.read(cx);
                if let Some(source) = view.source.clone().filter(|_| view.doc.source_view()) {
                    source.update(cx, |view, cx| view.select_all_text(window, cx));
                }
            }
            _ => {}
        }
    }
}
